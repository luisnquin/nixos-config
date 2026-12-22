use crate::Res;
use serde::{Deserialize, Serialize};
use std::os::unix::process::CommandExt;
use std::{
    collections::HashSet,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::signal::unix::{SignalKind, signal};

#[derive(Serialize, Deserialize)]
pub struct Meta {
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    pub created: u64,
    pub pid: u32,
    pub kept: bool,
}

pub struct Entry {
    pub id: String,
    pub dir: PathBuf,
    pub meta: Meta,
}

pub fn root(home: &Path) -> PathBuf {
    home.join(".cache/kennel/boxes")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

impl Entry {
    pub fn create(root: &Path, argv: Vec<String>, cwd: PathBuf) -> Res<Self> {
        fs::create_dir_all(root)?;
        let mut b = [0u8; 3];
        getrandom::fill(&mut b).map_err(|e| e.to_string())?;
        let id: String = b.iter().map(|x| format!("{x:02x}")).collect();
        let dir = root.join(&id);
        fs::create_dir(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        let e = Entry {
            id,
            dir,
            meta: Meta {
                argv,
                cwd,
                created: now(),
                pid: std::process::id(),
                kept: false,
            },
        };
        e.save()?;
        Ok(e)
    }

    pub fn open(root: &Path, id: &str) -> Res<Self> {
        let dir = root.join(id);
        let bytes = fs::read(dir.join("box.json")).map_err(|_| format!("no box {id}"))?;
        let mut e = Entry {
            id: id.to_string(),
            dir,
            meta: serde_json::from_slice(&bytes)?,
        };
        if alive(e.meta.pid) {
            return Err(format!("box {id} is running (pid {})", e.meta.pid).into());
        }
        e.meta.pid = std::process::id();
        e.save()?;
        Ok(e)
    }

    fn save(&self) -> Res<()> {
        Ok(fs::write(
            self.dir.join("box.json"),
            serde_json::to_vec(&self.meta)?,
        )?)
    }

    fn agent(&self) -> &str {
        self.meta
            .argv
            .first()
            .map_or("?", |a| a.rsplit('/').next().unwrap_or(a))
    }

    pub async fn finish(mut self, ask: bool) {
        let keep = ask && self.keep().await;
        if keep {
            self.meta.kept = true;
            self.meta.pid = 0;
            let _ = self.save();
            eprintln!(
                "kennel: kept {}; resume with: kennel resume {}",
                self.dir.display(),
                self.id
            );
        } else {
            let _ = purge(&self.dir);
        }
    }

    pub fn record(&self, before: &HashSet<String>) {
        let new: String = store()
            .difference(before)
            .map(|p| format!("/nix/store/{p}\n"))
            .collect();
        let _ = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("store"))
            .and_then(|mut f| f.write_all(new.as_bytes()));
    }

    async fn keep(&self) -> bool {
        let Ok(mut tty) = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
        else {
            return self.meta.kept;
        };
        let Ok(mut int) = signal(SignalKind::interrupt()) else {
            return true;
        };
        let _ = write!(
            tty,
            "kennel: box {} ({}, {}) at {}\nDelete it? [Y/n] ",
            self.id,
            self.agent(),
            human(size(&self.dir)),
            self.dir.display()
        );
        let Ok(reader) = tty.try_clone() else {
            return true;
        };
        let line = tokio::task::spawn_blocking(move || {
            let mut s = String::new();
            BufReader::new(reader).read_line(&mut s).map(|n| (n, s))
        });
        tokio::select! {
            r = line => match r {
                Ok(Ok((n, s))) if n > 0 => s.trim().to_ascii_lowercase().starts_with('n'),
                Ok(Ok(_) | Err(_)) | Err(_) => true,
            },
            _ = int.recv() => {
                let _ = writeln!(tty);
                self.meta.kept
            }
        }
    }
}

pub fn list(root: &Path) -> Vec<Entry> {
    let Ok(dir) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<Entry> = dir
        .flatten()
        .filter_map(|d| {
            let meta = serde_json::from_slice(&fs::read(d.path().join("box.json")).ok()?).ok()?;
            Some(Entry {
                id: d.file_name().to_string_lossy().into_owned(),
                dir: d.path(),
                meta,
            })
        })
        .collect();
    out.sort_by_key(|e| e.meta.created);
    out
}

pub fn reap(root: &Path) {
    for e in list(root) {
        if !e.meta.kept && !alive(e.meta.pid) {
            let _ = purge(&e.dir);
        }
    }
}

pub fn print(root: &Path) {
    println!(
        "{:<8}{:<10}{:<10}{:<10}{:<9}CWD",
        "ID", "AGENT", "SIZE", "AGE", "STATE"
    );
    for e in list(root) {
        let state = if e.meta.pid != 0 && alive(e.meta.pid) {
            "running"
        } else if e.meta.kept {
            "kept"
        } else {
            "stale"
        };
        let age = now().saturating_sub(e.meta.created);
        println!(
            "{:<8}{:<10}{:<10}{:<10}{:<9}{}",
            e.id,
            e.agent(),
            human(size(&e.dir)),
            ago(age),
            state,
            e.meta.cwd.display()
        );
    }
}

pub fn remove(root: &Path, ids: &[String]) -> Res<()> {
    let all = ids.iter().any(|i| i == "--all");
    for e in list(root) {
        if !all && !ids.contains(&e.id) {
            continue;
        }
        if e.meta.pid != 0 && alive(e.meta.pid) {
            eprintln!("kennel: {} is running, skipped", e.id);
            continue;
        }
        purge(&e.dir)?;
        println!("removed {}", e.id);
    }
    Ok(())
}

pub fn store() -> HashSet<String> {
    fs::read_dir("/nix/store").map_or_else(
        |_| HashSet::new(),
        |d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| !n.starts_with('.') && !n.ends_with(".lock"))
                .collect()
        },
    )
}

fn purge(dir: &Path) -> Res<()> {
    let paths = fs::read_to_string(dir.join("store")).unwrap_or_default();
    fs::remove_dir_all(dir)?;
    if !paths.trim().is_empty() {
        let _ = std::process::Command::new("nix")
            .args(["store", "delete", "--skip-alive"])
            .args(paths.lines())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .process_group(0)
            .spawn();
    }
    Ok(())
}

fn size(p: &Path) -> u64 {
    let Ok(m) = fs::symlink_metadata(p) else {
        return 0;
    };
    if !m.is_dir() {
        return m.len();
    }
    fs::read_dir(p).map_or(0, |d| d.flatten().map(|e| size(&e.path())).sum())
}

fn human(n: u64) -> String {
    let mut v = n as f64;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if v < 1024.0 {
            return format!("{v:.1} {unit}");
        }
        v /= 1024.0;
    }
    format!("{v:.1} TiB")
}

fn ago(s: u64) -> String {
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle() {
        let root = std::env::temp_dir().join(format!("kennel-boxes-{}", std::process::id()));
        let e = Entry::create(&root, vec!["/bin/claude".into()], "/x".into()).unwrap();
        assert_eq!(e.agent(), "claude");
        assert!(
            Entry::open(&root, &e.id).is_err(),
            "own pid counts as running"
        );
        let mut m = e.meta;
        m.pid = 0;
        m.kept = true;
        fs::write(e.dir.join("box.json"), serde_json::to_vec(&m).unwrap()).unwrap();
        reap(&root);
        assert!(Entry::open(&root, &e.id).is_ok(), "kept box survives reap");
        let gone = Entry::create(&root, vec!["x".into()], "/x".into()).unwrap();
        let mut g = gone.meta;
        g.pid = u32::MAX;
        fs::write(gone.dir.join("box.json"), serde_json::to_vec(&g).unwrap()).unwrap();
        reap(&root);
        assert!(!gone.dir.exists(), "dead unkept box is reaped");
        assert_eq!(human(1536), "1.5 KiB");
        fs::remove_dir_all(&root).unwrap();
    }
}
