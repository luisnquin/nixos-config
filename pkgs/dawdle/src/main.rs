mod group;

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

const USAGE: &str = "usage: dawdle [days] | dawdle record
  [days]   rank tool calls of the last days (default 7) by total time
  record   store one Claude Code PostToolUse or PostToolUseFailure event from stdin";
const DAY_MS: u64 = 86_400_000;
const KEEP_MS: u64 = 180 * DAY_MS;
const ROTATE_AT: u64 = 32 << 20;
const ROWS: usize = 25;
const SLOWEST: usize = 5;
const WAITING: &[&str] = &["REPL", "Poll", "AskUserQuestion"];

#[derive(Deserialize)]
struct Event {
    hook_event_name: String,
    tool_name: String,
    #[serde(default)]
    tool_input: Input,
    duration_ms: Option<u64>,
    #[serde(default)]
    tool_use_id: String,
    #[serde(default)]
    session_id: String,
    #[serde(default)]
    cwd: String,
}

#[derive(Default, Deserialize)]
struct Input {
    #[serde(default)]
    command: serde_json::Value,
}

#[derive(Serialize, Deserialize)]
struct Call {
    at: u64,
    name: String,
    ms: u64,
    ok: bool,
    cwd: String,
    session: String,
    id: String,
}

fn now() -> u64 {
    UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() as u64
}

fn state_dir() -> Result<PathBuf> {
    let state = match std::env::var_os("XDG_STATE_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => {
            PathBuf::from(std::env::var_os("HOME").context("HOME is unset")?).join(".local/state")
        }
    };
    Ok(state.join("dawdle"))
}

fn record(dir: &Path) -> Result<()> {
    let event: Event = serde_json::from_reader(io::stdin().lock())?;
    let Some(ms) = event.duration_ms else {
        return Ok(());
    };
    let call = Call {
        at: now(),
        name: group::of(&event.tool_name, event.tool_input.command.as_str()),
        ms,
        ok: event.hook_event_name == "PostToolUse",
        cwd: event.cwd,
        session: event.session_id,
        id: event.tool_use_id,
    };
    let mut line = serde_json::to_vec(&call)?;
    line.push(b'\n');

    fs::create_dir_all(dir)?;
    let path = dir.join("calls.jsonl");
    if fs::metadata(&path).is_ok_and(|m| m.len() > ROTATE_AT) {
        rotate(dir, &path)?;
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(&line)?;
    Ok(())
}

fn rotate(dir: &Path, path: &Path) -> Result<()> {
    let _ = fs::rename(
        path,
        dir.join(format!("calls.{}-{}.jsonl", now(), std::process::id())),
    );
    for old in logs(dir)? {
        let modified = fs::metadata(&old)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::now());
        if modified
            .elapsed()
            .is_ok_and(|age| age.as_millis() as u64 > KEEP_MS)
        {
            let _ = fs::remove_file(old);
        }
    }
    Ok(())
}

fn logs(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut logs = Vec::new();
    for entry in
        fs::read_dir(dir).with_context(|| format!("no calls recorded in {}", dir.display()))?
    {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "jsonl") {
            logs.push(path);
        }
    }
    Ok(logs)
}

fn load(dir: &Path, since: u64) -> Result<Vec<Call>> {
    let mut calls = Vec::new();
    for log in logs(dir)? {
        for line in BufReader::new(fs::File::open(log)?).lines() {
            if let Ok(call) = serde_json::from_str::<Call>(&line?) {
                if call.at >= since && !WAITING.contains(&call.name.as_str()) {
                    calls.push(call);
                }
            }
        }
    }
    Ok(calls)
}

fn percentile(sorted: &[u64], p: usize) -> u64 {
    sorted[(sorted.len() * p).div_ceil(100).max(1) - 1]
}

fn human(ms: u64) -> String {
    match ms {
        0..=999 => format!("{ms}ms"),
        1_000..=59_999 => format!("{:.1}s", ms as f64 / 1e3),
        60_000..=3_599_999 => format!("{:.1}m", ms as f64 / 6e4),
        _ => format!("{:.1}h", ms as f64 / 3.6e6),
    }
}

fn durations(calls: &[Call]) -> HashMap<&str, Vec<u64>> {
    let mut by: HashMap<&str, Vec<u64>> = HashMap::new();
    for call in calls {
        by.entry(&call.name).or_default().push(call.ms);
    }
    by.values_mut().for_each(|ms| ms.sort_unstable());
    by
}

fn report(dir: &Path, days: u64) -> Result<String> {
    let start = now().saturating_sub(days.saturating_mul(DAY_MS));
    let before = start.saturating_sub(days.saturating_mul(DAY_MS));
    let (mut calls, earlier): (Vec<Call>, Vec<Call>) =
        load(dir, before)?.into_iter().partition(|c| c.at >= start);

    let was = durations(&earlier);
    let mut failed: HashMap<&str, usize> = HashMap::new();
    for call in calls.iter().filter(|c| !c.ok) {
        *failed.entry(&call.name).or_default() += 1;
    }
    let mut rows: Vec<_> = durations(&calls).into_iter().collect();
    rows.sort_by_key(|(name, ms)| (std::cmp::Reverse(ms.iter().sum::<u64>()), *name));

    let mut out = format!(
        "{:>8} {:>6} {:>7} {:>7} {:>7} {:>7} {:>6}  call\n",
        "total", "calls", "p50", "was", "p95", "max", "failed"
    );
    for (name, ms) in rows.iter().take(ROWS) {
        out += &format!(
            "{:>8} {:>6} {:>7} {:>7} {:>7} {:>7} {:>6}  {name}\n",
            human(ms.iter().sum()),
            ms.len(),
            human(percentile(ms, 50)),
            was.get(name)
                .map_or("-".to_owned(), |ms| human(percentile(ms, 50))),
            human(percentile(ms, 95)),
            human(ms[ms.len() - 1]),
            failed.get(name).copied().unwrap_or(0),
        );
    }
    if rows.len() > ROWS {
        out += &format!("{} more\n", rows.len() - ROWS);
    }

    calls.sort_by_key(|c| std::cmp::Reverse(c.ms));
    out += "\nslowest calls (session, tool_use_id)\n";
    for c in calls.iter().take(SLOWEST) {
        out += &format!(
            "{:>8}  {}  {}  {}  {}\n",
            human(c.ms),
            c.name,
            c.cwd,
            c.session,
            c.id
        );
    }
    Ok(out)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let days = match args.as_slice() {
        ["record"] => return record(&state_dir()?),
        ["-h" | "--help"] => {
            println!("{USAGE}");
            return Ok(());
        }
        [] => 7,
        [days] => match days.parse() {
            Ok(days) if days > 0 => days,
            _ => bail!("{USAGE}"),
        },
        _ => bail!("{USAGE}"),
    };
    print!("{}", report(&state_dir()?, days)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::percentile;

    #[test]
    fn percentiles_use_the_nearest_rank() {
        let ms: Vec<u64> = (1..=100).collect();
        assert_eq!((percentile(&ms, 50), percentile(&ms, 95)), (50, 95));
        assert_eq!((percentile(&[7], 50), percentile(&[7], 95)), (7, 7));
    }
}
