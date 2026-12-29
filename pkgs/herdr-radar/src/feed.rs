use std::collections::HashMap;
use std::io::{self, Write};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::frame::{Agent, Spaces};
use crate::herdr::{self, Herdr};
use crate::now_ms;

const TICK: Duration = Duration::from_secs(1);
const KEEPALIVE: Duration = Duration::from_secs(5);
const SCREEN_LINES: usize = 80;

const TYPING_MS: u64 = 20_000;
const FINISHED_MS: u64 = 60_000;
const ROTATE_MS: u64 = 12_000;
const DWELL_MS: u64 = 4_000;
const IDLE_MS: u64 = 10 * 60_000;

pub fn run(herdr: &Herdr) -> io::Result<()> {
    let home = herdr::home().to_string_lossy().into_owned();
    let mut spotlight = Spotlight::default();
    let mut sent = String::new();
    let mut sent_at = Instant::now();
    loop {
        // A stopped herdr is an empty picture: exiting would make the viewer reconnect forever.
        let picture = picture(herdr, &home, &mut spotlight).unwrap_or_default();
        if picture != sent || sent.is_empty() || sent_at.elapsed() >= KEEPALIVE {
            let mut out = io::stdout().lock();
            write!(out, "!\n{picture}.\n")?;
            out.flush()?;
            sent = picture;
            sent_at = Instant::now();
        }
        thread::sleep(TICK);
    }
}

fn picture(herdr: &Herdr, home: &str, spotlight: &mut Spotlight) -> Option<String> {
    let agents = herdr.list("agent.list", "agents")?;
    let spaces = Spaces::parse(&herdr.list("workspace.list", "workspaces")?);
    let now = now_ms();
    let mut rows: Vec<Row> = agents
        .iter()
        .filter_map(|agent| Row::parse(agent, &spaces, home))
        .collect();
    let Some(focus) = spotlight.follow(&mut rows, now) else {
        return Some(String::new());
    };
    let screen = herdr.call(
        "pane.read",
        json!({"pane_id": focus, "source": "visible", "lines": SCREEN_LINES, "format": "text"}),
    )?;
    let text = screen["result"]["read"]["text"]
        .as_str()
        .unwrap_or_default();
    Some(compose(&rows, &focus, text, now))
}

fn compose(rows: &[Row], focus: &str, screen: &str, now: u64) -> String {
    let mut out = String::new();
    for row in rows {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            if row.pane == focus { 'A' } else { 'a' },
            row.status,
            now.saturating_sub(row.active_at) / 60_000,
            clean(&row.space),
            clean(&row.title),
        ));
    }
    let mut blank = true;
    for line in screen.trim_end().lines() {
        let line = clean(line);
        let line = line.trim_end();
        if !(blank && line.is_empty()) {
            out.push_str(&format!("|{line}\n"));
        }
        blank = line.is_empty();
    }
    out
}

fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect()
}

#[derive(Clone, Default)]
struct Row {
    pane: String,
    status: String,
    space: String,
    title: String,
    focused: bool,
    revision: u64,
    active_at: u64,
}

impl Row {
    fn parse(value: &Value, spaces: &Spaces, home: &str) -> Option<Self> {
        let agent = Agent::parse(value, home)?;
        let shown = agent.showing.as_deref().unwrap_or(&agent.status);
        let minutes = value["tokens"]["sort_key"]
            .as_str()
            .and_then(|key| key.parse::<u64>().ok());
        Some(Self {
            status: shown.split('_').next().unwrap_or_default().to_owned(),
            space: spaces.label(&agent.workspace).to_owned(),
            title: agent.title,
            focused: agent.focused,
            revision: value["revision"].as_u64().unwrap_or_default(),
            active_at: minutes.unwrap_or_default() * 60_000,
            pane: agent.pane,
        })
    }
}

struct Seen {
    row: Row,
    typed_at: Option<u64>,
    finished_at: Option<u64>,
}

#[derive(Default)]
struct Spotlight {
    seen: HashMap<String, Seen>,
    current: Option<String>,
    since: u64,
}

impl Spotlight {
    fn follow(&mut self, rows: &mut [Row], now: u64) -> Option<String> {
        let mut before = std::mem::take(&mut self.seen);
        for row in rows.iter_mut() {
            let mut seen = before.remove(&row.pane).unwrap_or_else(|| Seen {
                row: row.clone(),
                typed_at: None,
                finished_at: None,
            });
            let was = &seen.row;
            // Herdr reports no keystrokes, but an agent at rest only redraws when typed to.
            let resting = |status: &str| status != "working";
            let typed =
                row.focused && was.focused && resting(&was.status) && row.revision != was.revision;
            if typed {
                seen.typed_at = Some(now);
            }
            if was.status == "working" && matches!(row.status.as_str(), "idle" | "done") {
                seen.finished_at = Some(now);
            }
            row.active_at = row.active_at.max(was.active_at);
            if typed || !resting(&row.status) || row.status != was.status {
                row.active_at = now;
            }
            seen.row = row.clone();
            self.seen.insert(row.pane.clone(), seen);
        }
        rows.sort_by(|a, b| (b.active_at, &a.pane).cmp(&(a.active_at, &b.pane)));
        self.choose(rows, now)
    }

    fn choose(&mut self, rows: &[Row], now: u64) -> Option<String> {
        let within = |at: Option<u64>, span: u64| at.is_some_and(|at| now - at < span);
        let typing = self
            .seen
            .values()
            .filter(|seen| within(seen.typed_at, TYPING_MS))
            .max_by_key(|seen| seen.typed_at)
            .map(|seen| seen.row.pane.clone());
        let held = now.saturating_sub(self.since);
        let present = |pane: &String| self.seen.contains_key(pane);
        let next = if typing.is_some() {
            typing
        } else if held < DWELL_MS && self.current.as_ref().is_some_and(present) {
            self.current.clone()
        } else {
            let mut panes: Vec<&String> = self.seen.keys().collect();
            panes.sort();
            let tier = |wanted: &dyn Fn(&Seen) -> bool| -> Vec<&String> {
                let wanted = |pane: &&String| wanted(&self.seen[*pane]);
                panes.iter().copied().filter(wanted).collect()
            };
            let tiers = [
                tier(&|seen| seen.row.status == "blocked"),
                tier(&|seen| within(seen.finished_at, FINISHED_MS)),
                tier(&|seen| seen.row.status == "working"),
            ];
            match tiers.iter().find(|tier| !tier.is_empty()) {
                Some(tier) => Some(self.rotate(tier, held)),
                None => rows
                    .first()
                    .filter(|row| now.saturating_sub(row.active_at) < IDLE_MS)
                    .map(|row| row.pane.clone()),
            }
        };
        if next != self.current {
            self.current.clone_from(&next);
            self.since = now;
        }
        next
    }

    fn rotate(&self, tier: &[&String], held: u64) -> String {
        let Some(current) = &self.current else {
            return tier[0].clone();
        };
        if held < ROTATE_MS && tier.contains(&current) {
            return current.clone();
        }
        tier.iter()
            .find(|pane| **pane > current)
            .unwrap_or(&tier[0])
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 1_000 * 60_000;

    fn row(pane: &str, status: &str) -> Row {
        Row {
            pane: pane.to_owned(),
            status: status.to_owned(),
            ..Row::default()
        }
    }

    fn typed(pane: &str, revision: u64) -> Row {
        Row {
            focused: true,
            revision,
            ..row(pane, "idle")
        }
    }

    #[test]
    fn typing_beats_a_question_which_beats_work() {
        let mut spotlight = Spotlight::default();
        let mut at = |rows: &[Row], s: u64| spotlight.follow(&mut rows.to_vec(), START + s * 1000);
        let work = row("b", "working");
        assert_eq!(at(&[typed("a", 1), work.clone()], 0).unwrap(), "b");
        assert_eq!(at(&[typed("a", 2), work.clone()], 1).unwrap(), "a");
        let asks = row("c", "blocked");
        let rows = [typed("a", 2), work.clone(), asks];
        assert_eq!(at(&rows, 10).unwrap(), "a");
        assert_eq!(at(&rows, 22).unwrap(), "c");
        assert_eq!(at(&[typed("a", 2), work], 40).unwrap(), "b");
    }

    #[test]
    fn working_agents_take_turns() {
        let mut spotlight = Spotlight::default();
        let mut at = |s: u64| {
            let mut rows = [row("a", "working"), row("b", "working")];
            spotlight.follow(&mut rows, START + s * 1000).unwrap()
        };
        assert_eq!([0, 5, 13, 20, 26].map(&mut at), ["a", "a", "b", "b", "a"]);
    }

    #[test]
    fn finished_agent_is_shown_then_everything_rests() {
        let mut spotlight = Spotlight::default();
        let mut at = |a: &str, b: &str, s: u64| {
            spotlight.follow(&mut [row("a", a), row("b", b)], START + s * 1000)
        };
        assert_eq!(at("working", "working", 0).unwrap(), "a");
        assert_eq!(at("working", "done", 5).unwrap(), "b");
        assert_eq!(at("working", "done", 70).unwrap(), "a");
        assert_eq!(at("idle", "idle", 80).unwrap(), "a");
        assert_eq!(at("idle", "idle", 300).unwrap(), "a");
        assert_eq!(at("idle", "idle", 700), None);
        assert_eq!(at("idle", "working", 701).unwrap(), "b");
        assert_eq!(at("blocked", "idle", 720).unwrap(), "a");
        assert_eq!(at("blocked", "idle", 9000).unwrap(), "a");
    }

    #[test]
    fn screen_text_cannot_forge_records() {
        let out = compose(&[row("a", "idle")], "a", "x\n.\n!\u{1b}[2J\ty\n\n", START);
        assert!(out.ends_with("|x\n|.\n|![2J y\n"));
        assert_eq!(clean("a\tb\nc"), "a bc");
    }

    #[test]
    fn blank_rows_collapse() {
        let out = compose(&[row("a", "idle")], "a", "\n \nx\n\n  \n\ny\n", START);
        assert!(out.ends_with("\n|x\n|\n|y\n"));
    }
}
