use crate::Res;
use std::{
    collections::VecDeque,
    fs,
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream, unix::pipe},
    sync::watch,
};

pub const FIFO: &str = "/run/kennel/mic";
const FRAME: usize = 640;
const STARVED: u32 = 5;
const BURST: usize = FRAME * 6;
const BACKLOG: usize = 16_000 * 2 * 10;

#[derive(Default)]
struct Feed {
    pcm: Mutex<VecDeque<u8>>,
    feeders: AtomicUsize,
}

impl Feed {
    fn pcm(&self) -> std::sync::MutexGuard<'_, VecDeque<u8>> {
        self.pcm.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn start(dir: &Path, run_home: &Path, plugin: &str) -> Res<(PathBuf, PathBuf)> {
    let fifo = dir.join("run/mic");
    nix::unistd::mkfifo(
        &fifo,
        nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
    )?;
    fs::write(
        run_home.join(".asoundrc"),
        format!(
            "pcm_type.kennel {{ lib \"{plugin}\" }}\npcm.!default {{ type plug slave.pcm {{ type kennel path \"{FIFO}\" }} }}\n"
        ),
    )?;
    let sockets = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or("XDG_RUNTIME_DIR is unset")?
        .join("kennel");
    fs::create_dir_all(&sockets)?;
    fs::set_permissions(&sockets, fs::Permissions::from_mode(0o700))?;
    let id = dir
        .file_name()
        .ok_or("box dir has no name")?
        .to_string_lossy();
    let sock = sockets.join(format!("{id}.mic"));
    let _ = fs::remove_file(&sock);
    serve(fifo.clone(), UnixListener::bind(&sock)?);
    Ok((fifo, sock))
}

fn serve(fifo: PathBuf, listener: UnixListener) {
    let feed = Arc::new(Feed::default());
    let (on, listening) = watch::channel(false);
    let accepted = feed.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            tokio::spawn(client(s, accepted.clone(), listening.clone()));
        }
    });
    tokio::spawn(pump(fifo, feed, on));
}

async fn client(s: UnixStream, feed: Arc<Feed>, listening: watch::Receiver<bool>) {
    let (mut r, mut w) = s.into_split();
    let mut changes = listening.clone();
    feed.feeders.fetch_add(1, Ordering::SeqCst);
    let notify = async {
        loop {
            let on = *changes.borrow_and_update();
            if w.write_all(if on { b"1" } else { b"0" }).await.is_err()
                || changes.changed().await.is_err()
            {
                return;
            }
        }
    };
    let read = async {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = r.read(&mut buf).await {
            if !*listening.borrow() {
                continue;
            }
            let mut pcm = feed.pcm();
            pcm.extend(&buf[..n]);
            let len = pcm.len();
            pcm.drain(..((len.saturating_sub(BACKLOG) + 1) & !1).min(len));
        }
    };
    tokio::select! {
        () = notify => {}
        () = read => {}
    }
    if feed.feeders.fetch_sub(1, Ordering::SeqCst) == 1 {
        feed.pcm().clear();
    }
}

async fn pump(fifo: PathBuf, feed: Arc<Feed>, on: watch::Sender<bool>) {
    let mut idle = tokio::time::interval(Duration::from_millis(100));
    idle.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        idle.tick().await;
        let Ok(tx) = pipe::OpenOptions::new().open_sender(&fifo) else {
            continue;
        };
        let _ = nix::fcntl::fcntl(&tx, nix::fcntl::FcntlArg::F_SETPIPE_SZ(4096));
        on.send_replace(true);
        stream(&tx, &feed).await;
        on.send_replace(false);
    }
}

async fn stream(tx: &pipe::Sender, feed: &Feed) {
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    let mut starved = 0u32;
    loop {
        tick.tick().await;
        let pcm: Vec<u8> = {
            let pcm = feed.pcm();
            let take = (pcm.len() / FRAME * FRAME).min(BURST);
            pcm.range(..take).copied().collect()
        };
        let fed = !pcm.is_empty();
        starved = if fed { 0 } else { starved.saturating_add(1) };
        if !fed && starved < STARVED {
            continue;
        }
        let frame = if fed { pcm } else { vec![0; FRAME] };
        match tx.try_write(&frame) {
            Ok(n) if fed => {
                let mut pcm = feed.pcm();
                let n = n.min(pcm.len());
                pcm.drain(..n);
            }
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[tokio::test]
    async fn the_box_hears_silence_then_the_feeder() {
        let dir = std::env::temp_dir().join(format!("kennel-mic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let fifo = dir.join("mic");
        nix::unistd::mkfifo(&fifo, nix::sys::stat::Mode::S_IRWXU).expect("fifo");
        let sock = dir.join("mic.sock");
        serve(fifo.clone(), UnixListener::bind(&sock).expect("bind"));

        let mut feeder = UnixStream::connect(&sock).await.expect("connect");
        let mut state = [0u8; 1];
        feeder.read_exact(&mut state).await.expect("state");
        assert_eq!(&state, b"0");

        let reader = tokio::task::spawn_blocking(move || {
            let mut f = fs::File::open(&fifo).expect("open fifo");
            let mut got = Vec::new();
            let mut frame = [0u8; FRAME];
            while got.len() < FRAME * 2 {
                f.read_exact(&mut frame).expect("read");
                if frame.iter().any(|b| *b != 0) {
                    got.extend(frame);
                }
            }
            got
        });
        feeder.read_exact(&mut state).await.expect("state");
        assert_eq!(&state, b"1");
        feeder.write_all(&[7u8; FRAME * 2]).await.expect("feed");
        let got = reader.await.expect("reader");
        assert!(got.iter().all(|b| *b == 7), "pcm reached the box unchanged");
        let _ = fs::remove_dir_all(&dir);
    }
}
