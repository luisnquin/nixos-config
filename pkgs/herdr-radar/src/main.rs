mod feed;
mod frame;
mod herdr;
mod tabline;

use std::collections::{BTreeMap, HashMap};
use std::env;
use std::fs::{self, File, TryLockError};
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::Value;

use frame::{Agent, Drawing, Frame, Picture, Spaces, Tokens};
use herdr::{Herdr, Signal, Target};

const PLUGIN_ID: &str = "hhdebb.herdr-radar";
const MAX_TOKENS_PER_REPORT: usize = 16;

const FRAME_FLOOR: Duration = Duration::from_millis(120);
const WAKE_DEBOUNCE: Duration = Duration::from_millis(50);
const HEARTBEAT: Duration = Duration::from_secs(1);
const TABLINE_EVERY: Duration = Duration::from_secs(2);
const LABELS_EVERY: Duration = Duration::from_secs(5);
const SAVE_EVERY: Duration = Duration::from_secs(5);
const ORDER_EVERY: Duration = Duration::from_secs(15);

fn main() -> ExitCode {
    let result = match env::args().nth(1).as_deref() {
        None => launch(),
        Some("daemon") => daemon(),
        Some("feed") => feed::run(&Herdr::new(herdr::socket_path(), PLUGIN_ID)),
        Some(_) => {
            eprintln!("usage: herdr-radar [daemon|feed]");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("herdr-radar: {error}");
            ExitCode::FAILURE
        }
    }
}

fn now_ms() -> u64 {
    UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() as u64
}

fn launch() -> io::Result<()> {
    let paths = Paths::new()?;
    if paths.lock()?.is_none() {
        return Ok(());
    }
    Command::new(env::current_exe()?)
        .arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(&paths.log)?)
        .process_group(0)
        .spawn()?;
    Ok(())
}

struct Paths {
    activity: PathBuf,
    tabline: PathBuf,
    lock: PathBuf,
    log: PathBuf,
}

impl Paths {
    fn new() -> io::Result<Self> {
        let state = env::var_os("HERDR_PLUGIN_STATE_DIR").map_or_else(
            || {
                let state = env::var_os("XDG_STATE_HOME")
                    .map_or_else(|| herdr::home().join(".local/state"), PathBuf::from);
                state.join("herdr/plugins").join(PLUGIN_ID)
            },
            PathBuf::from,
        );
        fs::create_dir_all(&state)?;
        let session = env::var("HERDR_SESSION")
            .ok()
            .filter(|name| !name.is_empty() && name != "default" && !name.contains('/'))
            .map_or_else(String::new, |name| format!("-{name}"));
        Ok(Self {
            activity: state.join("activity.json"),
            tabline: state.join(format!("tabbar{session}.txt")),
            lock: state.join(format!("daemon{session}.lock")),
            log: state.join(format!("daemon{session}.log")),
        })
    }

    fn lock(&self) -> io::Result<Option<File>> {
        let file = File::create(&self.lock)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

fn daemon() -> io::Result<()> {
    let paths = Paths::new()?;
    let Some(_lock) = paths.lock()? else {
        return Ok(());
    };
    let plugin_id = env::var("HERDR_PLUGIN_ID").unwrap_or_else(|_| PLUGIN_ID.to_owned());
    let (sender, signals) = mpsc::channel();
    let herdr = Herdr::new(herdr::socket_path(), &plugin_id);
    herdr.subscribe(sender);

    let mut radar = Radar::new(herdr, paths);
    let mut next_frame = Instant::now();
    let mut last_frame: Option<Instant> = None;
    let mut next_order = Instant::now();
    let mut next_tabline = Instant::now();
    loop {
        let wait = next_frame
            .min(next_order)
            .min(next_tabline)
            .saturating_duration_since(Instant::now());
        match signals.recv_timeout(wait) {
            Ok(Signal::Gone) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(signal) => {
                if matches!(signal, Signal::Reconnected) {
                    radar.repaint = true;
                    next_order = Instant::now();
                }
                next_frame = next_frame.min(Instant::now() + WAKE_DEBOUNCE);
            }
            Err(RecvTimeoutError::Timeout) => {}
        }

        let now = Instant::now();
        if now >= next_order {
            radar.herdr.order_by_activity();
            next_order = now + ORDER_EVERY;
        }
        if now >= next_tabline {
            radar.publish_tabline();
            next_tabline = now + TABLINE_EVERY;
        }
        if now >= next_frame {
            if let Some(floor) = last_frame.map(|at| at + FRAME_FLOOR).filter(|at| *at > now) {
                next_frame = floor;
                continue;
            }
            last_frame = Some(now);
            let pause = radar.render().unwrap_or(HEARTBEAT).min(HEARTBEAT);
            next_frame = Instant::now() + pause;
        }
    }
    radar.save_activity();
    Ok(())
}

struct Radar {
    herdr: Herdr,
    paths: Paths,
    home: String,
    frame: Frame,
    panes: Board,
    workspaces: Board,
    spaces: Spaces,
    spaces_at: Option<Instant>,
    saved_at: Instant,
    saved: Value,
    tabline: Option<String>,
    repaint: bool,
}

impl Radar {
    fn new(herdr: Herdr, paths: Paths) -> Self {
        let saved = fs::read_to_string(&paths.activity)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
        Self {
            frame: Frame::restore(&saved),
            home: herdr::home().to_string_lossy().into_owned(),
            panes: Board::new(Target::Pane),
            workspaces: Board::new(Target::Workspace),
            spaces: Spaces::default(),
            spaces_at: None,
            saved_at: Instant::now(),
            saved,
            tabline: None,
            repaint: true,
            herdr,
            paths,
        }
    }

    fn render(&mut self) -> Option<Duration> {
        let started = Instant::now();
        let now = now_ms();
        let agents: Vec<Agent> = self
            .herdr
            .list("agent.list", "agents")?
            .iter()
            .filter_map(|agent| Agent::parse(agent, &self.home))
            .collect();
        if self.spaces_at.is_none_or(|at| at.elapsed() >= LABELS_EVERY) {
            let list = self.herdr.list("workspace.list", "workspaces")?;
            let spaces = Spaces::parse(&list);
            if !spaces.labels.is_empty() {
                self.spaces = spaces;
            }
            self.spaces_at = Some(Instant::now());
        }

        for pane in self.frame.follow_moves(&agents) {
            self.panes.sent.remove(&pane);
        }
        let Drawing {
            panes,
            spaces,
            repaint_at,
        } = self.frame.draw(&agents, &self.spaces, now);

        if self.repaint {
            self.adopt(&panes)?;
            self.repaint = false;
        }
        for pane in self.panes.sync(&self.herdr, &panes) {
            self.frame.forget(&pane);
        }
        self.workspaces.sync(&self.herdr, &spaces);
        if self.saved_at.elapsed() >= SAVE_EVERY {
            self.save_activity();
        }
        Some(repaint_at.map_or(HEARTBEAT, |at| {
            Duration::from_millis(at - now).saturating_sub(started.elapsed())
        }))
    }

    fn adopt(&mut self, live: &Picture) -> Option<()> {
        self.panes.reset();
        self.workspaces.reset();
        let Some(names) = live.values().next() else {
            return Some(());
        };
        for pane in self.herdr.list("pane.list", "panes")? {
            let Some(id) = pane["pane_id"]
                .as_str()
                .filter(|id| !live.contains_key(*id))
            else {
                continue;
            };
            if names.keys().any(|name| !pane["tokens"][name].is_null()) {
                let marks = names.keys().map(|name| (name.clone(), None)).collect();
                self.panes.sent.insert(id.to_owned(), marks);
            }
        }
        Some(())
    }

    fn save_activity(&mut self) {
        let activity = self.frame.activity();
        if activity != self.saved {
            match replace(&self.paths.activity, &activity.to_string()) {
                Ok(()) => self.saved = activity,
                Err(error) => eprintln!("cannot save activity: {error}"),
            }
        }
        self.saved_at = Instant::now();
    }

    fn publish_tabline(&mut self) {
        let Some(line) = tabline::current(&self.herdr, &self.home) else {
            return;
        };
        if self.tabline.as_ref() == Some(&line) {
            return;
        }
        match replace(&self.paths.tabline, &format!("{line}\n")) {
            Ok(()) => self.tabline = Some(line),
            Err(error) => eprintln!("cannot publish the tab line: {error}"),
        }
    }
}

struct Board {
    target: Target,
    sent: BTreeMap<String, Tokens>,
    failed: HashMap<String, (u32, Instant)>,
}

impl Board {
    fn new(target: Target) -> Self {
        Self {
            target,
            sent: BTreeMap::new(),
            failed: HashMap::new(),
        }
    }

    fn reset(&mut self) {
        self.sent.clear();
        self.failed.clear();
    }

    fn sync(&mut self, herdr: &Herdr, picture: &Picture) -> Vec<String> {
        let gone: Vec<(String, Tokens)> = self
            .sent
            .iter()
            .filter(|(id, _)| !picture.contains_key(*id))
            .map(|(id, tokens)| {
                let blank = tokens.keys().map(|name| (name.clone(), None)).collect();
                (id.clone(), blank)
            })
            .collect();
        let mut cleared = Vec::new();
        for (id, blank) in gone {
            if self.report(herdr, &id, &blank) {
                self.sent.remove(&id);
                cleared.push(id);
            }
        }

        for (id, tokens) in picture {
            let delta = match self.sent.get(id) {
                Some(sent) => changed(tokens, sent),
                None => tokens.clone(),
            };
            if !delta.is_empty() && self.report(herdr, id, &delta) {
                self.sent.insert(id.clone(), tokens.clone());
            }
        }
        cleared
    }

    fn report(&mut self, herdr: &Herdr, id: &str, tokens: &Tokens) -> bool {
        let count = match self.failed.get(id) {
            Some((_, retry_at)) if *retry_at > Instant::now() => return false,
            Some((count, _)) => *count,
            None => 0,
        };
        let names: Vec<_> = tokens.iter().collect();
        let landed = names.chunks(MAX_TOKENS_PER_REPORT).all(|chunk| {
            let patch: serde_json::Map<String, Value> = chunk
                .iter()
                .map(|(name, value)| ((*name).clone(), Value::from((*value).clone())))
                .collect();
            herdr.report(self.target, id, patch.into())
        });
        if landed {
            self.failed.remove(id);
        } else {
            let count = (count + 1).min(6);
            let retry_at = Instant::now() + Duration::from_secs(1 << count);
            self.failed.insert(id.to_owned(), (count, retry_at));
        }
        landed
    }
}

fn changed(tokens: &Tokens, sent: &Tokens) -> Tokens {
    tokens
        .iter()
        .filter(|(name, value)| sent.get(*name) != Some(*value))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

fn replace(path: &Path, text: &str) -> io::Result<()> {
    let staged = path.with_extension("tmp");
    fs::write(&staged, text)?;
    fs::rename(staged, path)
}
