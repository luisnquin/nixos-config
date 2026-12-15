use std::env;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

const CALL_TIMEOUT: Duration = Duration::from_secs(4);
const WAKE_EVENTS: [&str; 9] = [
    "pane.created",
    "pane.closed",
    "pane.exited",
    "pane.agent_detected",
    "pane.focused",
    "workspace.created",
    "workspace.closed",
    "workspace.renamed",
    "workspace.focused",
];

pub enum Signal {
    Wake,
    Reconnected,
    Gone,
}

#[derive(Clone)]
pub struct Herdr {
    socket: PathBuf,
    source: String,
}

impl Herdr {
    pub fn new(socket: PathBuf, plugin_id: &str) -> Self {
        Self {
            socket,
            source: format!("plugin:{plugin_id}"),
        }
    }

    pub fn call(&self, method: &str, params: Value) -> Option<Value> {
        let request = || -> io::Result<String> {
            let mut stream = UnixStream::connect(&self.socket)?;
            stream.set_read_timeout(Some(CALL_TIMEOUT))?;
            stream.set_write_timeout(Some(CALL_TIMEOUT))?;
            writeln!(
                stream,
                "{}",
                json!({"id": "radar", "method": method, "params": params})
            )?;
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line)?;
            Ok(line)
        };
        serde_json::from_str(&request().ok()?).ok()
    }

    pub fn list(&self, method: &str, key: &str) -> Option<Vec<Value>> {
        match self.call(method, json!({}))?["result"][key].take() {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn report(&self, target: Target, id: &str, tokens: Value) -> bool {
        let (method, key) = match target {
            Target::Pane => ("pane.report_metadata", "pane_id"),
            Target::Workspace => ("workspace.report_metadata", "workspace_id"),
        };
        let params = json!({key: id, "source": self.source, "tokens": tokens});
        self.call(method, params).is_some_and(|reply| {
            reply["error"].is_null()
                || matches!(
                    reply["error"]["code"].as_str(),
                    Some("pane_not_found" | "workspace_not_found")
                )
        })
    }

    pub fn order_by_activity(&self) {
        let sort: Vec<Value> = ["ws_key", "tab_key", "sort_key"]
            .iter()
            .map(|token| json!({"field": {"token": token}, "order": "desc"}))
            .collect();
        self.call(
            "agent.view.set",
            json!({"source": self.source, "label": "active", "sort": sort}),
        );
    }

    pub fn subscribe(&self, signals: Sender<Signal>) {
        let herdr = self.clone();
        thread::spawn(move || {
            let mut connected = false;
            let mut attempts = 0;
            loop {
                if herdr
                    .follow(&signals, &mut connected, &mut attempts)
                    .is_err()
                    && !herdr.socket.exists()
                {
                    let _ = signals.send(Signal::Gone);
                    return;
                }
                attempts = (attempts + 1).min(6);
                thread::sleep(Duration::from_millis(500 << attempts).min(Duration::from_secs(30)));
            }
        });
    }

    fn follow(
        &self,
        signals: &Sender<Signal>,
        connected: &mut bool,
        attempts: &mut u32,
    ) -> io::Result<()> {
        let mut stream = UnixStream::connect(&self.socket)?;
        let kinds: Vec<Value> = WAKE_EVENTS
            .iter()
            .map(|kind| json!({"type": kind}))
            .collect();
        writeln!(
            stream,
            "{}",
            json!({"id": "radar", "method": "events.subscribe", "params": {"subscriptions": kinds}})
        )?;
        let mut lines = BufReader::new(stream).lines();
        let reply = lines.next().ok_or(io::ErrorKind::UnexpectedEof)??;
        if !serde_json::from_str::<Value>(&reply).is_ok_and(|reply| reply["error"].is_null()) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        *attempts = 0;
        let hello = if *connected {
            Signal::Reconnected
        } else {
            Signal::Wake
        };
        *connected = true;
        let _ = signals.send(hello);
        for line in lines {
            line?;
            let _ = signals.send(Signal::Wake);
        }
        Err(io::ErrorKind::UnexpectedEof.into())
    }
}

#[derive(Clone, Copy)]
pub enum Target {
    Pane,
    Workspace,
}

pub fn socket_path() -> PathBuf {
    env::var_os("HERDR_SOCKET_PATH")
        .map_or_else(|| config_home().join("herdr/herdr.sock"), PathBuf::from)
}

fn config_home() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME").map_or_else(|| home().join(".config"), PathBuf::from)
}

pub fn home() -> PathBuf {
    let home = env::var("HOME").unwrap_or_default();
    PathBuf::from(home.trim_end_matches('/'))
}
