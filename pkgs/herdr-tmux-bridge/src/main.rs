use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use rustix::termios::{tcgetattr, tcgetwinsize, tcsetattr, OptionalActions, Termios};
use signal_hook::consts::{SIGHUP, SIGTERM};
use tinyjson::JsonValue;

const SOURCE: &str = "herdr-tmux-bridge";
const AGENTS: &[&str] = &["claude", "codex"];
const TOKEN: &str = "tmux_pane";
const FRAME: Duration = Duration::from_millis(16);
const TICK: Duration = Duration::from_millis(250);
/// How long the pane may run something other than the agent before the
/// mirror lets go, so a short-lived foreground child does not end it.
const AGENT_GRACE: Duration = Duration::from_secs(2);
/// herdr only runs screen detection on agents it found by process, so the
/// mirror runs herdr's own rules on the captured screen and reports the result.
const DETECT_EVERY: Duration = Duration::from_millis(500);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match argv.as_slice() {
        ["mirror", pane] => mirror(pane),
        ["adopt", pane] => adopt(pane),
        ["scan"] => scan(),
        _ => Err("usage: herdr-tmux-bridge mirror <%pane> | adopt <%pane> | scan".into()),
    };
    if let Err(err) = result {
        eprintln!("herdr-tmux-bridge: {err}");
        std::process::exit(1);
    }
}

fn tmux(args: &[&str]) -> Option<String> {
    let out = Command::new("tmux")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[derive(Debug, Clone)]
struct Pane {
    session: String,
    window: String,
    command: String,
    cwd: String,
    cursor_x: u16,
    cursor_y: u16,
    cursor_visible: bool,
    zoomed: bool,
    title: String,
}

const PANE_FORMAT: &str = "#{session_name}\t#{window_id}\t#{pane_current_command}\t#{pane_current_path}\t#{cursor_x}\t#{cursor_y}\t#{cursor_flag}\t#{window_zoomed_flag}\t#{pane_title}";

fn pane_info(pane: &str) -> Option<Pane> {
    let raw = tmux(&["display-message", "-p", "-t", pane, PANE_FORMAT])?;
    let f: Vec<&str> = raw.trim_end_matches('\n').splitn(9, '\t').collect();
    let num = |i: usize| f.get(i).and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
    Some(Pane {
        session: f.first()?.to_string(),
        window: f.get(1)?.to_string(),
        command: f.get(2)?.to_string(),
        cwd: f.get(3)?.to_string(),
        cursor_x: num(4),
        cursor_y: num(5),
        cursor_visible: f.get(6) == Some(&"1"),
        zoomed: f.get(7) == Some(&"1"),
        title: f.get(8).unwrap_or(&"").to_string(),
    })
}

fn is_agent(command: &str) -> bool {
    AGENTS.contains(&command)
}

fn human_activity() -> u64 {
    tmux(&["list-clients", "-F", "#{client_control_mode} #{client_activity}"])
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix("0 ")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0)
}

fn herdr(args: &[&str]) -> Option<JsonValue> {
    let out = Command::new("herdr")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).parse().unwrap_or(JsonValue::Null))
}

fn at<'a>(value: &'a JsonValue, path: &[&str]) -> Option<&'a JsonValue> {
    path.iter().try_fold(value, |node, key| match node {
        JsonValue::Object(map) => map.get(*key),
        _ => None,
    })
}

fn str_at<'a>(value: &'a JsonValue, path: &[&str]) -> Option<&'a str> {
    match at(value, path)? {
        JsonValue::String(s) => Some(s.as_str()),
        _ => None,
    }
}

fn detect(agent: &str, pane: &str, scratch: &std::path::Path) -> Option<String> {
    let screen = tmux(&["capture-pane", "-p", "-t", pane])?;
    std::fs::write(scratch, screen).ok()?;
    let path = scratch.to_string_lossy();
    let verdict = herdr(&["agent", "explain", "--file", &path, "--agent", agent, "--json"])?;
    if matches!(at(&verdict, &["skip_state_update"]), Some(JsonValue::Boolean(true))) {
        return None;
    }
    str_at(&verdict, &["state"]).map(str::to_string)
}

fn mirrored(pane: &str) -> bool {
    let Some(list) = herdr(&["pane", "list"]) else {
        return false;
    };
    let Some(JsonValue::Array(panes)) = at(&list, &["result", "panes"]) else {
        return false;
    };
    panes
        .iter()
        .any(|p| str_at(p, &["tokens", TOKEN]) == Some(pane))
}

fn adopt(pane: &str) -> Result<(), String> {
    let info = pane_info(pane).ok_or_else(|| format!("no tmux pane {pane}"))?;
    if !is_agent(&info.command) {
        return Err(format!("{pane} runs {}, not an agent", info.command));
    }
    if mirrored(pane) {
        return Ok(());
    }
    let created = herdr(&["workspace", "create", "--cwd", &info.cwd, "--no-focus"])
        .ok_or("herdr workspace create failed")?;
    let herdr_pane = str_at(&created, &["result", "root_pane", "pane_id"])
        .ok_or("herdr returned no pane")?
        .to_string();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let line = format!(" exec '{}' mirror {pane}", exe.display());
    herdr(&["pane", "run", &herdr_pane, &line]).ok_or("herdr pane run failed")?;
    Ok(())
}

fn scan() -> Result<(), String> {
    let panes = tmux(&["list-panes", "-a", "-F", "#{pane_id}\t#{pane_current_command}"])
        .ok_or("no tmux server")?;
    for (pane, command) in panes.lines().filter_map(|l| l.split_once('\t')) {
        if is_agent(command) {
            if let Err(err) = adopt(pane) {
                eprintln!("herdr-tmux-bridge: {err}");
            }
        }
    }
    Ok(())
}

struct RawMode(Termios);

impl RawMode {
    fn enter() -> Option<Self> {
        let original = tcgetattr(std::io::stdin()).ok()?;
        let mut raw = original.clone();
        raw.make_raw();
        tcsetattr(std::io::stdin(), OptionalActions::Now, &raw).ok()?;
        Some(Self(original))
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = tcsetattr(std::io::stdin(), OptionalActions::Now, &self.0);
    }
}

fn winsize() -> (u16, u16) {
    tcgetwinsize(std::io::stdout()).map_or((0, 0), |size| (size.ws_col, size.ws_row))
}

#[derive(Debug, PartialEq, Eq)]
enum Focus {
    In,
    Out,
}

fn split_focus(input: &[u8]) -> (Vec<u8>, Option<Focus>) {
    let mut keys = Vec::with_capacity(input.len());
    let mut focus = None;
    let mut i = 0;
    while i < input.len() {
        match input.get(i..i + 3) {
            Some(b"\x1b[I") => {
                focus = Some(Focus::In);
                i += 3;
            }
            Some(b"\x1b[O") => {
                focus = Some(Focus::Out);
                i += 3;
            }
            _ => {
                keys.push(input[i]);
                i += 1;
            }
        }
    }
    (keys, focus)
}

enum Event {
    Output,
    Input(Vec<u8>),
    Gone,
}

struct Hold {
    window: String,
    previous_active: String,
    was_zoomed: bool,
    activity: u64,
}

fn take(pane: &str, info: &Pane) -> Hold {
    let previous_active =
        tmux(&["display-message", "-p", "-t", &info.window, "#{pane_id}"]).unwrap_or_default();
    let hold = Hold {
        window: info.window.clone(),
        previous_active: previous_active.trim().to_string(),
        was_zoomed: info.zoomed,
        activity: human_activity(),
    };
    if info.zoomed {
        tmux(&["select-pane", "-Z", "-t", pane]);
    } else {
        tmux(&["resize-pane", "-Z", "-t", pane]);
    }
    fit(&hold.window);
    hold
}

fn fit(window: &str) {
    let (cols, rows) = winsize();
    if cols > 0 && rows > 0 {
        tmux(&[
            "resize-window",
            "-t",
            window,
            "-x",
            &cols.to_string(),
            "-y",
            &rows.to_string(),
        ]);
    }
}

fn give(pane: &str, hold: Hold) {
    let restore_active = !hold.previous_active.is_empty() && hold.previous_active != pane;
    if hold.was_zoomed {
        if restore_active {
            tmux(&["select-pane", "-Z", "-t", &hold.previous_active]);
        }
    } else {
        tmux(&["resize-pane", "-Z", "-t", pane]);
        if restore_active {
            tmux(&["select-pane", "-t", &hold.previous_active]);
        }
    }
    tmux(&["set-option", "-wu", "-t", &hold.window, "window-size"]);
}

fn paint(out: &mut impl Write, pane: &str, info: &Pane, title: &mut String) {
    let Some(screen) = tmux(&["capture-pane", "-e", "-p", "-t", pane]) else {
        return;
    };
    let (_, rows) = winsize();
    let mut frame = String::from("\x1b[?25l\x1b[?7l\x1b[H");
    for (i, line) in screen.lines().take(rows.max(1) as usize).enumerate() {
        if i > 0 {
            frame.push_str("\r\n");
        }
        frame.push_str(line);
        frame.push_str("\x1b[0m\x1b[K");
    }
    frame.push_str("\x1b[0m\x1b[J");
    if *title != info.title {
        let clean: String = info.title.chars().filter(|c| !c.is_control()).collect();
        frame.push_str(&format!("\x1b]2;{clean}\x07"));
        *title = info.title.clone();
    }
    frame.push_str(&format!("\x1b[{};{}H", info.cursor_y + 1, info.cursor_x + 1));
    if info.cursor_visible {
        frame.push_str("\x1b[?25h");
    }
    let _ = out.write_all(frame.as_bytes());
    let _ = out.flush();
}

fn send_keys(ctl: &mut ChildStdin, pane: &str, keys: &[u8]) {
    if keys.is_empty() {
        return;
    }
    let hex: Vec<String> = keys.iter().map(|b| format!("{b:02x}")).collect();
    let _ = writeln!(ctl, "send-keys -t {pane} -H {}", hex.join(" "));
    let _ = ctl.flush();
}

fn spawn_control(session: &str) -> Result<Child, String> {
    Command::new("tmux")
        .args(["-C", "attach-session", "-t", session, "-f", "ignore-size"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("tmux control client: {e}"))
}

fn forward_output(ctl_out: ChildStdout, pane: &str, tx: mpsc::Sender<Event>) {
    let prefix = format!("%output {pane} ");
    let mut reader = BufReader::new(ctl_out);
    let mut line = Vec::new();
    while matches!(reader.read_until(b'\n', &mut line), Ok(n) if n > 0) {
        if line.starts_with(b"%exit") {
            break;
        }
        let repaint = line.starts_with(prefix.as_bytes())
            || line.starts_with(b"%layout-change")
            || line.starts_with(b"%window-pane-changed");
        if repaint && tx.send(Event::Output).is_err() {
            return;
        }
        line.clear();
    }
    let _ = tx.send(Event::Gone);
}

fn forward_input(tx: mpsc::Sender<Event>) {
    let mut stdin = std::io::stdin();
    let mut buf = [0u8; 4096];
    while let Ok(n @ 1..) = stdin.read(&mut buf) {
        if tx.send(Event::Input(buf[..n].to_vec())).is_err() {
            return;
        }
    }
    let _ = tx.send(Event::Gone);
}

fn herdr_focused(herdr_pane: &str) -> bool {
    herdr(&["pane", "get", herdr_pane])
        .is_some_and(|v| matches!(at(&v, &["result", "pane", "focused"]), Some(JsonValue::Boolean(true))))
}

struct Mirror {
    pane: String,
    herdr_pane: String,
    agent: String,
    ctl_in: ChildStdin,
    out: std::io::Stdout,
    hold: Option<Hold>,
    title: String,
    dirty: bool,
    last_paint: Instant,
    last_size: (u16, u16),
    last_tick: Instant,
    not_agent_since: Option<Instant>,
    scratch: PathBuf,
    reported: String,
    detect_pending: bool,
    last_detect: Instant,
}

impl Mirror {
    fn new(pane: &str, herdr_pane: String, agent: String, ctl_in: ChildStdin) -> Self {
        let scratch = std::env::temp_dir().join(format!("herdr-tmux-bridge-{}.txt", herdr_pane.replace(':', "-")));
        Self {
            pane: pane.to_string(),
            herdr_pane,
            agent,
            ctl_in,
            out: std::io::stdout(),
            hold: None,
            title: String::new(),
            dirty: true,
            last_paint: Instant::now() - FRAME,
            last_size: winsize(),
            last_tick: Instant::now(),
            not_agent_since: None,
            scratch,
            reported: String::from("unknown"),
            detect_pending: true,
            last_detect: Instant::now() - DETECT_EVERY,
        }
    }

    fn announce(&mut self, location: &str) {
        self.report("unknown");
        herdr(&[
            "pane",
            "report-metadata",
            &self.herdr_pane,
            "--source",
            SOURCE,
            "--display-agent",
            &format!("{} · tmux {location}", self.agent),
            "--token",
            &format!("{TOKEN}={}", self.pane),
            "--token",
            "owner=tmux",
        ]);
        let _ = self.out.write_all(b"\x1b[?1004h\x1b[2J");
    }

    fn report(&self, state: &str) {
        herdr(&["pane", "report-agent", &self.herdr_pane, "--source", SOURCE, "--agent", &self.agent, "--state", state]);
    }

    fn wait(&self) -> Duration {
        if self.dirty {
            FRAME.saturating_sub(self.last_paint.elapsed())
        } else {
            TICK
        }
    }

    fn take(&mut self) {
        if self.hold.is_none() {
            self.hold = pane_info(&self.pane).map(|info| take(&self.pane, &info));
            self.dirty = true;
        }
    }

    fn give(&mut self) {
        if let Some(hold) = self.hold.take() {
            give(&self.pane, hold);
            self.dirty = true;
        }
    }

    fn on_input(&mut self, bytes: &[u8]) {
        let (keys, focus) = split_focus(bytes);
        send_keys(&mut self.ctl_in, &self.pane, &keys);
        match focus {
            Some(Focus::In) => self.take(),
            Some(Focus::Out) => self.give(),
            None => {}
        }
    }

    fn tick(&mut self) {
        if self.last_tick.elapsed() < TICK {
            return;
        }
        self.last_tick = Instant::now();
        self.refit();
        self.detect();
        if self.hold.as_ref().is_some_and(|h| human_activity() > h.activity) {
            self.give();
        }
    }

    fn refit(&mut self) {
        let size = winsize();
        if size == self.last_size {
            return;
        }
        self.last_size = size;
        if let Some(hold) = &self.hold {
            fit(&hold.window);
        }
        let _ = self.out.write_all(b"\x1b[2J");
        self.dirty = true;
    }

    fn detect(&mut self) {
        if !self.detect_pending || self.last_detect.elapsed() < DETECT_EVERY {
            return;
        }
        self.detect_pending = false;
        self.last_detect = Instant::now();
        if let Some(state) = detect(&self.agent, &self.pane, &self.scratch).filter(|s| *s != self.reported) {
            self.report(&state);
            self.reported = state;
        }
    }

    fn repaint(&mut self) -> bool {
        if !self.dirty || self.last_paint.elapsed() < FRAME {
            return true;
        }
        let Some(info) = pane_info(&self.pane) else {
            return false;
        };
        let running = is_agent(&info.command);
        if running {
            self.not_agent_since = None;
        } else if self.not_agent_since.get_or_insert_with(Instant::now).elapsed() > AGENT_GRACE {
            return false;
        }
        paint(&mut self.out, &self.pane, &info, &mut self.title);
        self.last_paint = Instant::now();
        self.detect_pending = true;
        self.dirty = !running;
        true
    }

    fn finish(mut self) {
        self.give();
        herdr(&["pane", "release-agent", &self.herdr_pane, "--source", SOURCE, "--agent", &self.agent]);
        let _ = self.out.write_all(b"\x1b[?1004l\x1b[?7h\x1b[?25h\x1b[0m\x1b[2J\x1b[H");
        let _ = self.out.flush();
        let _ = std::fs::remove_file(&self.scratch);
    }
}

fn mirror(pane: &str) -> Result<(), String> {
    let first = pane_info(pane).ok_or_else(|| format!("no tmux pane {pane}"))?;
    let herdr_pane = std::env::var("HERDR_PANE_ID").map_err(|_| "not inside a herdr pane")?;
    let location = tmux(&["display-message", "-p", "-t", pane, "#{session_name}:#{window_index}.#{pane_index}"])
        .unwrap_or_default();

    let hangup = Arc::new(AtomicBool::new(false));
    for signal in [SIGHUP, SIGTERM] {
        signal_hook::flag::register(signal, Arc::clone(&hangup)).map_err(|e| e.to_string())?;
    }
    let raw = RawMode::enter();

    let mut ctl = spawn_control(&first.session)?;
    let ctl_in = ctl.stdin.take().ok_or("tmux control stdin")?;
    let ctl_out = ctl.stdout.take().ok_or("tmux control stdout")?;
    let (tx, rx) = mpsc::channel();
    let output_tx = tx.clone();
    let output_pane = pane.to_string();
    std::thread::spawn(move || forward_output(ctl_out, &output_pane, output_tx));
    std::thread::spawn(move || forward_input(tx));

    let mut m = Mirror::new(pane, herdr_pane, first.command.clone(), ctl_in);
    m.announce(location.trim());
    if herdr_focused(&m.herdr_pane) {
        m.take();
    }

    while !hangup.load(Ordering::SeqCst) {
        match rx.recv_timeout(m.wait()) {
            Ok(Event::Output) => m.dirty = true,
            Ok(Event::Input(bytes)) => m.on_input(&bytes),
            Ok(Event::Gone) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        m.tick();
        if !m.repaint() {
            break;
        }
    }

    m.finish();
    let _ = ctl.kill();
    drop(raw);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_reports_are_split_from_keys() {
        assert_eq!(split_focus(b"ab"), (b"ab".to_vec(), None));
        assert_eq!(split_focus(b"\x1b[Ix"), (b"x".to_vec(), Some(Focus::In)));
        assert_eq!(split_focus(b"q\x1b[I\x1b[O"), (b"q".to_vec(), Some(Focus::Out)));
        assert_eq!(split_focus(b"\x1b[A"), (b"\x1b[A".to_vec(), None));
    }
}
