use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use std::os::unix::process::ExitStatusExt;
use tokio::{
    net::{TcpListener, UnixStream},
    process::Command,
    signal::unix::{SignalKind, signal},
};

pub fn run(sock: &str, argv: &[String]) -> i32 {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let v4 = match TcpListener::bind("127.0.0.1:3128").await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("kennel: proxy bridge: {e}");
                return 125;
            }
        };
        tokio::spawn(bridge(v4, sock.to_string()));
        if let Ok(v6) = TcpListener::bind("[::1]:3128").await {
            tokio::spawn(bridge(v6, sock.to_string()));
        }
        let mut child = match Command::new(&argv[0]).args(&argv[1..]).spawn() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("kennel: {}: {e}", argv[0]);
                return 127;
            }
        };
        let pid = Pid::from_raw(child.id().unwrap_or(0) as i32);
        let (Ok(mut int), Ok(mut term), Ok(mut hup)) = (
            signal(SignalKind::interrupt()),
            signal(SignalKind::terminate()),
            signal(SignalKind::hangup()),
        ) else {
            return 125;
        };
        loop {
            tokio::select! {
                s = child.wait() => return s.map(code).unwrap_or(125),
                _ = int.recv() => {}
                _ = term.recv() => { let _ = kill(pid, Signal::SIGTERM); }
                _ = hup.recv() => { let _ = kill(pid, Signal::SIGHUP); }
            }
        }
    })
}

pub fn code(s: std::process::ExitStatus) -> i32 {
    s.code().unwrap_or_else(|| 128 + s.signal().unwrap_or(0))
}

async fn bridge(listener: TcpListener, sock: String) {
    loop {
        let Ok((mut tcp, _)) = listener.accept().await else {
            continue;
        };
        let sock = sock.clone();
        tokio::spawn(async move {
            if let Ok(mut unix) = UnixStream::connect(&sock).await {
                let _ = tokio::io::copy_bidirectional(&mut tcp, &mut unix).await;
            }
        });
    }
}
