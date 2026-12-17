use crate::{
    Res,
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
    os::unix::fs::PermissionsExt,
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

pub async fn run(policy: Policy, extra: &[String]) -> Res<i32> {
    let home = clean(&std::env::var("HOME")?);
    let cwd = std::env::current_dir()?;
    let (project, git_dir) = project(&cwd);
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
    let root = home.join(".cache/kennel/run");
    fs::create_dir_all(&root)?;
    reap(&root);
    let run = root.join(std::process::id().to_string());
    let _ = fs::remove_dir_all(&run);
    fs::create_dir(&run)?;
    fs::set_permissions(&run, fs::Permissions::from_mode(0o700))?;
    let out = sandbox(
        &policy,
        extra,
        &home,
        &cwd,
        &project,
        git_dir.as_deref(),
        &run,
    )
    .await;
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

fn reap(root: &Path) {
    let Ok(dir) = fs::read_dir(root) else { return };
    for e in dir.flatten() {
        let alive = e
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
            .is_some_and(|pid| Path::new(&format!("/proc/{pid}")).exists());
        if !alive {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

async fn sandbox(
    p: &Policy,
    extra: &[String],
    home: &Path,
    cwd: &Path,
    project: &Path,
    git_dir: Option<&Path>,
    run: &Path,
) -> Res<i32> {
    let argv: Vec<String> = p.command.iter().chain(extra).cloned().collect();
    if argv.is_empty() {
        return Err("no command".into());
    }
    let run_home = run.join("home");
    fs::create_dir(&run_home)?;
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

    let env = box_env(p, home, &creds);
    let mut a = mounts(p, home, &run_home, project, git_dir, &bundle);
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
    add(&[&"--", &EXE, &"__inner", &SOCK]);
    a.extend(argv.iter().map(OsString::from));

    supervise(&p.bwrap, &a, &files, &creds).await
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
        if let Ok(data) = fs::read(&src) {
            let dst = inside(&src)?;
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
    add(&[
        &"--size",
        &p.tmp_size.to_string(),
        &"--tmpfs",
        &"/tmp",
        &"--bind",
        &run_home,
        &home,
    ]);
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
