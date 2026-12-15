use std::ffi::OsStr;
use std::ops::{Deref, DerefMut};

pub use tokio::process::Child;

/// Tokio leaves a child running when its awaiting future is dropped, so a
/// child meant to outlive its caller must use `detached`.
pub struct Command(tokio::process::Command);

impl Command {
    pub fn new(program: impl AsRef<OsStr>) -> Self {
        std::process::Command::new(program).into()
    }

    pub fn detached(program: impl AsRef<OsStr>) -> Self {
        Self(tokio::process::Command::new(program))
    }
}

impl From<std::process::Command> for Command {
    fn from(cmd: std::process::Command) -> Self {
        let mut cmd = tokio::process::Command::from(cmd);

        cmd.kill_on_drop(true);

        // a drop never runs when phone itself is killed or calls exit
        // SAFETY: runs in the forked child before exec; the closure captures nothing
        // and only issues prctl, which is async-signal-safe (no allocation, no locks)
        #[cfg(target_os = "linux")]
        #[allow(unsafe_code)]
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }

        Self(cmd)
    }
}

impl Deref for Command {
    type Target = tokio::process::Command;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Command {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();

            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                found.push(path);
            }
        }
    }

    fn reaches_tokio(text: &str) -> bool {
        let text: String = text.split_whitespace().collect();

        text.contains("tokio::process")
            || text
                .split("tokio::{")
                .skip(1)
                .any(|group| group.split(';').next().unwrap_or_default().contains("process"))
    }

    #[test]
    fn no_other_module_starts_a_child_through_tokio() {
        assert!(reaches_tokio("use tokio::{io, process::Command};"));
        assert!(!reaches_tokio("use tokio::{io, net}; use std::process::Stdio;"));

        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        sources(&src, &mut found);

        let strays: Vec<_> = found
            .into_iter()
            .filter(|path| *path != src.join("child.rs"))
            .filter(|path| reaches_tokio(&std::fs::read_to_string(path).unwrap()))
            .collect();

        assert!(strays.is_empty(), "use crate::child::Command instead: {strays:?}");
    }
}
