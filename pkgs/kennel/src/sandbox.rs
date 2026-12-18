use crate::{
    Res,
    boxes::Entry,
    creds::{Creds, FileSync, write_file},
    inner::code,
    mitm::Mitm,
    policy::{Policy, clean},
    proxy,
};
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};
use tokio::signal::unix::{SignalKind, signal};

const SOCK: &str = "/run/kennel/proxy.sock";
const BUNDLE: &str = "/run/kennel/ca.pem";
const EXE: &str = "/run/kennel/kennel";
const PROXY: &str = "http://127.0.0.1:3128";

pub async fn run(policy: &Policy, argv: &[String], home: &Path, e: &Entry) -> Res<i32> {
    let cwd = &e.meta.cwd;
    let (project, git_dir) = project(cwd);
    if project == Path::new("/") || home.starts_with(&project) {
        return Err(format!("refusing to expose {}", project.display()).into());
    }
    if let Some(f) = policy
        .credential_files
        .iter()
        .find(|f| clean(f).starts_with(&project))
    {
        return Err(format!("refusing to expose {f}: it is inside {}", project.display()).into());
    }
    let argv: Vec<String> = match policy.command.as_slice() {
        [] => argv.to_vec(),
        cmd => cmd.iter().chain(&argv[1..]).cloned().collect(),
    };
    let run = e.dir.join("run");
    let _ = fs::remove_dir_all(&run);
    fs::create_dir(&run)?;
    let before = crate::boxes::store();
    let out = sandbox(
        policy,
        &argv,
        home,
        cwd,
        &project,
        git_dir.as_deref(),
        &e.dir,
    )
    .await;
    e.record(&before);
    let _ = fs::remove_dir_all(&run);
    out
}

fn project(cwd: &Path) -> (PathBuf, Option<PathBuf>) {
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .output()
            .ok()?;
        let s = String::from_utf8(out.stdout).ok()?;
        (out.status.success() && !s.trim().is_empty()).then(|| PathBuf::from(s.trim()))
    };
    let top = git(&["rev-parse", "--show-toplevel"]).unwrap_or_else(|| cwd.to_path_buf());
    let git_dir = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]);
    (fs::canonicalize(&top).unwrap_or(top), git_dir)
}

async fn sandbox(
    p: &Policy,
    argv: &[String],
    home: &Path,
    cwd: &Path,
    project: &Path,
    git_dir: Option<&Path>,
    dir: &Path,
) -> Res<i32> {
    let run = &dir.join("run");
    let run_home = dir.join("home");
    let tmp = dir.join("tmp");
    fs::create_dir_all(&run_home)?;
    fs::create_dir_all(&tmp)?;
    let creds = Arc::new(Creds::new(&p.mask_keys));
    let files = stage(p, home, &run_home, &creds)?;

    let mitm = Arc::new(Mitm::new()?);
    let system = std::env::var("SSL_CERT_FILE")
        .unwrap_or_else(|_| "/etc/ssl/certs/ca-certificates.crt".into());
    let bundle = run.join("ca.pem");
    fs::write(
        &bundle,
        format!("{}\n{}", fs::read_to_string(&system)?, mitm.ca_pem),
    )?;
    let sock = run.join("proxy.sock");
    let listener = tokio::net::UnixListener::bind(&sock)?;
    tokio::spawn(proxy::serve(
        listener,
        Arc::new(proxy::Ctx::new(p, creds.clone(), mitm)?),
    ));

    let mic = p
        .mic
        .as_deref()
        .map(|plugin| crate::mic::start(dir, &run_home, plugin))
        .transpose()?;

    let env = box_env(p, home, &creds);
    let mut a = mounts(p, home, &run_home, &tmp, project, git_dir, &bundle);
    let mut add = |xs: &[&dyn AsRef<OsStr>]| a.extend(xs.iter().map(|x| x.as_ref().to_os_string()));
    let exe = std::env::current_exe()?;
    add(&[
        &"--bind",
        &sock,
        &SOCK,
        &"--ro-bind",
        &bundle,
        &BUNDLE,
        &"--ro-bind",
        &exe,
        &EXE,
        &"--chdir",
        &cwd,
        &"--clearenv",
    ]);
    for (k, v) in &env {
        add(&[&"--setenv", k, v]);
    }
    if let Some((fifo, _)) = &mic {
        add(&[&"--ro-bind", fifo, &crate::mic::FIFO]);
    }
    add(&[&"--", &EXE, &"__inner", &SOCK]);
    a.extend(argv.iter().map(OsString::from));

    let code = supervise(&p.bwrap, &a, &files, &creds).await;
    if let Some((_, sock)) = mic {
        let _ = fs::remove_file(sock);
    }
    code
}

fn stage(p: &Policy, home: &Path, run_home: &Path, creds: &Arc<Creds>) -> Res<Vec<FileSync>> {
    let inside = |p: &Path| -> Res<PathBuf> {
        let rel = p
            .strip_prefix(home)
            .map_err(|_| format!("{} is outside $HOME", p.display()))?;
        Ok(run_home.join(rel))
    };
    let mut files = Vec::new();
    for f in &p.credential_files {
        let host = clean(f);
        files.push(FileSync::new(creds, host.clone(), inside(&host)?)?);
    }
    for c in &p.copy {
        let src = clean(c);
        let dst = inside(&src)?;
        if dst.exists() {
            continue;
        }
        if let Ok(data) = fs::read(&src) {
            fs::create_dir_all(dst.parent().unwrap_or(run_home))?;
            write_file(&dst, &data, 0o600)?;
        }
    }
    Ok(files)
}

fn box_env(p: &Policy, home: &Path, creds: &Creds) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for k in &p.pass_env {
        if let Ok(v) = std::env::var(k) {
            env.insert(k.clone(), v);
        }
    }
    env.insert("HOME".into(), home.display().to_string());
    env.insert("TMPDIR".into(), "/tmp".into());
    env.extend(p.env.clone());
    for k in &p.secret_env {
        if let Ok(v) = std::env::var(k) {
            env.insert(k.clone(), creds.mask(&v));
        }
    }
    for k in [
        "http_proxy",
        "HTTP_PROXY",
        "https_proxy",
        "HTTPS_PROXY",
        "all_proxy",
        "ALL_PROXY",
    ] {
        env.insert(k.into(), PROXY.into());
    }
    for k in ["no_proxy", "NO_PROXY"] {
        env.insert(k.into(), "localhost,127.0.0.1,::1".into());
    }
    env.insert("NODE_USE_ENV_PROXY".into(), "1".into());
    for k in [
        "SSL_CERT_FILE",
        "NIX_SSL_CERT_FILE",
        "NODE_EXTRA_CA_CERTS",
        "REQUESTS_CA_BUNDLE",
        "CURL_CA_BUNDLE",
        "GIT_SSL_CAINFO",
        "CARGO_HTTP_CAINFO",
        "DENO_CERT",
        "CODEX_CA_CERTIFICATE",
    ] {
        env.insert(k.into(), BUNDLE.into());
    }
    env
}

fn mounts(
    p: &Policy,
    home: &Path,
    run_home: &Path,
    tmp: &Path,
    project: &Path,
    git_dir: Option<&Path>,
    bundle: &Path,
) -> Vec<OsString> {
    let mut a: Vec<OsString> = Vec::new();
    let mut add = |xs: &[&dyn AsRef<OsStr>]| a.extend(xs.iter().map(|x| x.as_ref().to_os_string()));
    add(&[
        &"--unshare-user",
        &"--unshare-ipc",
        &"--unshare-pid",
        &"--unshare-net",
        &"--unshare-uts",
        &"--unshare-cgroup-try",
        &"--disable-userns",
        &"--die-with-parent",
        &"--hostname",
        &"kennel",
        &"--proc",
        &"/proc",
        &"--dev",
        &"/dev",
    ]);
    let binds: Vec<(&str, PathBuf, PathBuf)> =
        p.ro.iter()
            .map(|b| ("--ro-bind-try", b))
            .chain(p.rw.iter().map(|b| ("--bind-try", b)))
            .map(|(flag, b)| {
                let (s, d) = b.paths();
                (flag, s, d)
            })
            .collect();
    for (flag, s, d) in binds.iter().filter(|b| !b.2.starts_with(home)) {
        add(&[flag, s, d]);
    }
    add(&[&"--bind", &tmp, &"/tmp", &"--bind", &run_home, &home]);
    for (flag, s, d) in binds.iter().filter(|b| b.2.starts_with(home)) {
        add(&[flag, s, d]);
    }
    add(&[&"--bind", &project, &project]);
    if let Some(g) = git_dir {
        if !g.starts_with(project) {
            add(&[&"--bind", &g, &g]);
        }
        add(&[
            &"--ro-bind-try",
            &g.join("hooks"),
            &g.join("hooks"),
            &"--ro-bind-try",
            &g.join("config"),
            &g.join("config"),
        ]);
    }
    let mut trust: Vec<PathBuf> = [
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/ssl/certs/ca-bundle.crt",
    ]
    .iter()
    .filter_map(|c| fs::canonicalize(c).ok())
    .collect();
    trust.dedup();
    for c in &trust {
        add(&[&"--ro-bind", &bundle, c]);
    }
    a
}

async fn supervise(bwrap: &str, a: &[OsString], files: &[FileSync], creds: &Creds) -> Res<i32> {
    let mut child = tokio::process::Command::new(bwrap).args(a).spawn()?;
    let pid = Pid::from_raw(child.id().unwrap_or(0) as i32);
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut int = signal(SignalKind::interrupt())?;
    let mut term = signal(SignalKind::terminate())?;
    let mut hup = signal(SignalKind::hangup())?;
    let status = loop {
        tokio::select! {
            s = child.wait() => break s?,
            _ = tick.tick() => files.iter().for_each(|f| f.sync(creds)),
            _ = int.recv() => {}
            _ = term.recv() => { let _ = kill(pid, Signal::SIGTERM); }
            _ = hup.recv() => { let _ = kill(pid, Signal::SIGTERM); }
        }
    };
    files.iter().for_each(|f| f.sync(creds));
    Ok(code(status))
}
