#![deny(unsafe_code)]

// Shadows std's printing macros crate-wide, so whatever a run says lands in its
// call log too; textual scope reaches every module declared below.
macro_rules! print {
    ($($arg:tt)*) => {{
        let text = format!($($arg)*);
        std::print!("{text}");
        crate::calls::out(&text);
    }};
}

macro_rules! println {
    () => { print!("\n") };
    ($($arg:tt)*) => { print!("{}\n", format_args!($($arg)*)) };
}

macro_rules! eprint {
    ($($arg:tt)*) => {{
        let text = format!($($arg)*);
        std::eprint!("{text}");
        crate::calls::err(&text);
    }};
}

macro_rules! eprintln {
    () => { eprint!("\n") };
    ($($arg:tt)*) => { eprint!("{}\n", format_args!($($arg)*)) };
}

mod a11y;
mod actions;
mod alloc;
mod adb;
mod agent;
mod answer;
mod apps;
mod avd;
mod calls;
mod child;
mod cli;
mod config;
mod connect;
mod consent;
mod daemon;
mod discover;
mod doctor;
mod grid;
mod help;
mod hook;
mod hosts;
mod ios;
mod lease;
mod memory;
mod model;
mod picker;
mod pids;
mod project;
mod recent;
mod record;
mod registry;
mod scroll;
mod simctl;
mod ssh;
mod stamps;
mod stream;
#[allow(dead_code)]
mod touch;
mod tui;
mod up;
mod usage;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::Duration;

use std::os::unix::process::CommandExt;
use std::process::ExitCode;

use anyhow::{bail, Result};
use clap::{CommandFactory, Parser};
use tokio::sync::mpsc::UnboundedReceiver;

use actions::Sink;
use adb::Server;
use cli::{AppAction, Cli, Command, DeviceAction, HostAction, DEFAULT_AMOUNT};
use connect::{Reporter, Step};
use discover::survey;
use model::{Platform, View};
use project::Project;
use registry::Registry;

fn is_housekeeping(command: &Command) -> bool {
    matches!(
        command,
        Command::Hook { .. }
            | Command::Completions { .. }
            | Command::Daemon { .. }
            | Command::Grant { json: true, .. }
            | Command::Grant { waybar: true, .. }
    )
}

fn main() -> ExitCode {
    // Rust ignores SIGPIPE, so a write to a closed pipe comes back as an error
    // that `println!` panics on. `phone snapshot | head` is how a long dump is
    // read, and it must end the run quietly rather than in a backtrace.
    // SAFETY: nothing else in the process installs a SIGPIPE handler to race this.
    #[allow(unsafe_code)]
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    calls::begin();

    let cli = help::parse();

    match &cli.command {
        Some(command) if is_housekeeping(command) => calls::skip(),
        None | Some(Command::Stream { .. } | Command::Mirror { .. } | Command::Record { .. }) => {
            calls::quiet()
        }
        Some(_) => {}
    }

    if let Some(Command::Hook { harness }) = cli.command {
        hook::run(harness);

        return ExitCode::SUCCESS;
    }

    let code = match runtime(&cli).and_then(|runtime| {
        runtime.block_on(async {
            logged_on_kill()?;
            configured(cli).await
        })
    }) {
        Ok(()) => 0,
        Err(e) if e.is::<Exited>() => e.downcast::<Exited>().map_or(1, |Exited(code)| code as u8),
        Err(e) => {
            // the alternate form walks the context chain; without it a failure
            // reads as "in phone.toml" with the reason it failed dropped
            eprintln!("phone: {e:#}");

            match e.downcast_ref::<Refused>() {
                Some(_) => 3,
                None => 1,
            }
        }
    };

    calls::finish(Some(i32::from(code)), None);

    ExitCode::from(code)
}

/// A harness interrupt or `timeout` ends the run by signal, which would
/// otherwise skip the calls.jsonl entry.
fn logged_on_kill() -> Result<()> {
    use tokio::signal::unix::{signal, SignalKind};

    let mut int = signal(SignalKind::interrupt())?;
    let mut term = signal(SignalKind::terminate())?;
    let mut hup = signal(SignalKind::hangup())?;

    tokio::spawn(async move {
        let code = tokio::select! {
            _ = int.recv() => 128 + libc::SIGINT,
            _ = term.recv() => 128 + libc::SIGTERM,
            _ = hup.recv() => 128 + libc::SIGHUP,
        };

        calls::finish(Some(code), None);
        std::process::exit(code);
    });

    Ok(())
}

fn runtime(cli: &Cli) -> Result<tokio::runtime::Runtime> {
    let mut builder = match &cli.command {
        Some(Command::Daemon { .. }) => tokio::runtime::Builder::new_current_thread(),
        _ => tokio::runtime::Builder::new_multi_thread(),
    };
    Ok(builder.enable_all().build()?)
}

#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

#[derive(Debug)]
pub struct Exited(pub i32);

impl std::fmt::Display for Exited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "exited {}", self.0)
    }
}

impl std::error::Error for Exited {}

fn exit_on_drift(report: &up::Report, ours: Option<&str>) {
    use std::io::Write;

    let code = report.exit(ours);

    if code == 0 {
        return;
    }

    if let Some(ours) = ours.filter(|_| code == 4) {
        eprintln!("phone: {ours} is in place; only other declared devices drifted (`status -t {ours}` checks it alone)");
    }

    std::io::stdout().flush().ok();
    calls::finish(Some(code), None);
    std::process::exit(code);
}

async fn configured(cli: Cli) -> Result<()> {
    config::load()?;
    lease::set_take(cli.take);
    lease::set_why(cli.why.as_deref().and_then(lease::line).or_else(|| lease::line(&std::env::var("PHONE_WHY").ok()?)));
    adb::set_screen(cli.screen);

    if let Some(hint) = cli.misplaced_path(std::env::var("PHONE_TARGET").ok().as_deref()) {
        bail!("{hint}");
    }

    if let Some(Command::Daemon { idle, interval, keep, adopt, timeout, ensure, scheduled, dry_run, .. }) = &cli.command {
        if *ensure {
            return daemon::start_due();
        }
        return daemon::run(*idle, *interval, keep, adopt, *timeout, *dry_run, *scheduled).await;
    }

    let result = dispatch(cli).await;
    daemon::ensure_used().await;
    result
}

async fn dispatch(cli: Cli) -> Result<()> {
    if let Some(Command::Completions { shell }) = cli.command {
        let mut cmd = Cli::command();
        let name = cmd.get_name().to_string();

        clap_complete::generate(
            clap_complete::Shell::from(shell),
            &mut cmd,
            name,
            &mut std::io::stdout(),
        );

        return Ok(());
    }

    let mut reg = Registry::load()?;

    let Cli {
        command,
        target: fallback,
        focus,
        ..
    } = cli;

    // the positional form wins: it was typed at this command, rather than
    // inherited from a `PHONE_TARGET` left in the environment
    let want = |positional: Option<String>| {
        positional
            .or_else(|| fallback.clone())
            .filter(|s| !s.is_empty())
    };

    // a verb that reads or presses a screen needs a device, and finding one costs
    // a survey of every enabled host. They are gathered here so that `do` can pay
    // for it once and hand the same device to each step.
    if let Some(positional) = command.as_ref().and_then(Command::on_screen) {
        let want = want(positional.map(str::to_string));
        let session = Session::open(&mut reg, want.as_deref(), focus, Hold::Respected).await?;
        let _beat = lease::heartbeat(&session.view);

        return answered(&session, command.expect("classified as a screen verb"), true).await;
    }

    match command {
        Some(command) if command.leases() => lease_cmd(&mut reg, command, want).await,
        None => {
            if let Some(mut cmd) = tui::run(reg).await? {
                calls::exec(&cmd);
                let err = cmd.exec();

                bail!("{err}");
            }

            Ok(())
        }

        Some(Command::Up {
            profile,
            rebuild,
            over_budget,
            timeout,
        }) => {
            let project = declared()?;

            let opts = up::Opts {
                profile,
                target: want(None),
                rebuild,
                over_budget,
                timeout,
            };

            up::up(&mut reg, &project, &opts).await
        }

        Some(Command::Down) => {
            let project = declared()?;

            up::down(&mut reg, &project).await
        }

        Some(Command::Status { profile, json }) => {
            status_cmd(&mut reg, profile, json, want(None)).await
        }

        Some(Command::Run { command }) => run_cmd(&mut reg, want(None), command).await,
        Some(Command::Display { size, density, font_scale, reset }) => {
            display_cmd(&mut reg, want(None), actions::Overrides { size, density, font_scale }, reset).await
        }

        // a bare `phone device` is the question the list answers
        Some(Command::Device { action }) => {
            match action.unwrap_or(DeviceAction::List { json: false }) {
                DeviceAction::List { json } => list(&mut reg, json).await,
                DeviceAction::Connect {
                    target,
                    no_sweep,
                    range,
                    concurrency,
                } => {
                    let view =
                        resolve(&mut reg, want(target).as_deref(), true, Aim::Running).await?;

                    let opts = connect::Opts {
                        sweep: !no_sweep,
                        range: range.unwrap_or(discover::sweep::EPHEMERAL),
                        concurrency,
                    };

                    let (rep, drain) = reporter();
                    let serial =
                        connect::connect(&mut reg, &view.server, &view.device, &opts, &rep).await;

                    drop(rep);
                    drain.await;

                    println!("{}", serial?);

                    Ok(())
                }
                DeviceAction::Disconnect { target, all } => {
                    disconnect(&mut reg, want(target), all).await
                }
                DeviceAction::Pair { code, addr } => {
                    let (rep, drain) = reporter();
                    let res = connect::pair(&Server::Local, addr.as_deref(), &code, &rep).await;

                    drop(rep);
                    drain.await;

                    res?;

                    eprintln!("phone: now run `phone device connect` to bring the transport up");

                    Ok(())
                }
                DeviceAction::Pin { target, port } => {
                    let view =
                        resolve(&mut reg, want(target).as_deref(), true, Aim::Running).await?;

                    let (rep, drain) = reporter();
                    let res = connect::pin(&mut reg, &view.server, &view.device, port, &rep).await;

                    drop(rep);
                    drain.await;

                    res
                }
                DeviceAction::Use { target } => {
                    let view = resolve(&mut reg, target.as_deref(), false, Aim::Running).await?;

                    reg.current = Some(view.device.id.clone());
                    reg.save()?;

                    eprintln!("phone: default target is {}", view.device.label);

                    Ok(())
                }
                DeviceAction::Forget { target } => forget(&mut reg, &target),
                DeviceAction::Boot {
                    target,
                    over_budget,
                    timeout,
                } => boot_device(&mut reg, want(target), over_budget, timeout).await,
                DeviceAction::Clone { target, new } => clone_device(&mut reg, &target, &new).await,
                DeviceAction::Delete { target, yes } => delete_device(&mut reg, &target, yes).await,
                DeviceAction::Shutdown { target } => {
                    let view =
                        resolve(&mut reg, want(target).as_deref(), true, Aim::Running).await?;

                    // turning off the device somebody else is holding ends their session
                    lease::guard(&view).await?;

                    eprintln!("phone: {}", actions::stop(&view.device, &view.reach).await?);
                    lease::release(&view).await?;

                    Ok(())
                }
                DeviceAction::Net { state, only } => net(&mut reg, want(None), state, only).await,
                DeviceAction::Reverse { ports, list, clear } => {
                    let view = driving(&mut reg, want(None).as_deref(), true).await?;

                    let what = match (ports, list, clear) {
                        (Some((device, host)), ..) => actions::Reverse::Open { device, host },
                        (None, _, true) => actions::Reverse::Clear,
                        // a bare `phone device reverse` is a question, not a broken command:
                        // nothing was named to forward, so say what is forwarded
                        (None, ..) => actions::Reverse::List,
                    };

                    let said = actions::reverse(&view.server, &view.device, what).await?;

                    // a listing is the one form worth piping into something; the rest
                    // is the same status line every other verb writes
                    match list || ports.is_none() && !clear {
                        true => println!("{said}"),
                        false => eprintln!("phone: {said}"),
                    }

                    Ok(())
                }
            }
        }

        Some(Command::App { action }) => apps_cmd(&mut reg, want(None), action).await,

        Some(Command::Host { action }) => hosts_cmd(&mut reg, action).await,

        Some(Command::Stream {
            target,
            size,
            base64,
            shm,
        }) => {
            stream_cmd(
                &mut reg,
                want(target),
                size,
                stream::Output::new(shm, base64),
            )
            .await
        }

        Some(Command::Mirror { target }) => {
            let view = reaching_unlocked(&mut reg, want(target).as_deref()).await?;

            eprintln!(
                "phone: {}",
                actions::mirror(&view.server, &view.device).await?
            );

            Ok(())
        }

        Some(Command::Record {
            target,
            seconds,
            frames,
            out,
            scale,
            jpeg,
        }) => {
            let view = driving(&mut reg, want(target).as_deref(), true).await?;
            let _beat = lease::heartbeat(&view);

            let take = record::Take {
                seconds,
                frames,
                out,
                shot: actions::Shot {
                    scale,
                    jpeg,
                    ..Default::default()
                },
            };

            let (rep, drain) = reporter();
            let res = record::record(&view.server, &view.device, &take, &rep).await;

            drop(rep);
            drain.await;

            for path in res? {
                println!("{}", path.display());
            }

            Ok(())
        }

        Some(Command::Doctor) => doctor::run(&mut reg).await,

        // every screen verb returned above, where it was given a device
        Some(_) => unreachable!("a screen verb, completions or hook reached dispatch"),
    }
}

/// Lists or toggles the ssh hosts a survey reaches into. The names come from
/// ssh, and how to reach one is already answered by the user's `ssh_config`.
async fn disconnect(reg: &mut Registry, want: Option<String>, all: bool) -> Result<()> {
    if all {
        adb::run(&Server::Local, &["disconnect"]).await?;
        eprintln!("phone: dropped every wireless transport");

        return Ok(());
    }

    let view = resolve(reg, want.as_deref(), true, Aim::Running).await?;

    let Some(serial) = view.reach.serial().filter(|s| s.contains(':')) else {
        bail!("{} has no wireless transport", view.device.label);
    };

    adb::disconnect(&view.server, serial).await?;
    eprintln!("phone: disconnected {serial}");

    Ok(())
}

fn forget(reg: &mut Registry, target: &str) -> Result<()> {
    let matches = reg.find(target);

    let Some(id) = matches.first().map(|d| d.id.clone()) else {
        bail!("nothing in the registry matches '{target}'");
    };

    if matches.len() > 1 {
        bail!(
            "'{target}' matches {} devices; be more specific",
            matches.len()
        );
    }

    reg.remove(&id);
    reg.save()?;

    eprintln!("phone: forgot {id}");

    Ok(())
}

async fn clone_device(reg: &mut Registry, target: &str, new: &str) -> Result<()> {
    let views = survey(reg).await;
    reg.save()?;

    let view = choose(&views, reg, Some(target), false, Aim::Bootable).await?;

    if views.iter().any(|v| {
        v.device.host == view.device.host
            && v.device.label.eq_ignore_ascii_case(new)
    }) {
        bail!(
            "{} already has a device named {new}",
            actions::where_of(&view.device).label()
        );
    }

    lease::hold(&view).await?;
    let _beat = lease::heartbeat(&view);
    eprintln!(
        "phone: {}",
        actions::clone(&view.device, &view.reach, new).await?
    );

    Ok(())
}

async fn status_cmd(
    reg: &mut Registry,
    profile: Option<String>,
    json: bool,
    want: Option<String>,
) -> Result<()> {
    let project = declared()?;
    let report = up::status(reg, &project, profile.as_deref(), want.as_deref()).await?;

    match json {
        true => println!("{}", serde_json::to_string_pretty(&report)?),
        false => up::print(&report),
    }

    let ours = want
        .or_else(|| std::env::var("PHONE_TARGET").ok())
        .filter(|s| !s.is_empty());

    exit_on_drift(&report, ours.as_deref());

    Ok(())
}

async fn lease_cmd(reg: &mut Registry, command: Command, want: impl Fn(Option<String>) -> Option<String>) -> Result<()> {
    match command {
        Command::Release { target } => release_cmd(reg, want(target)).await,
        Command::Ask { text } => ask_cmd(reg, want(None), &text).await,
        Command::Lock { target } => lock_cmd(reg, want(target), true).await,
        Command::Unlock { target } => lock_cmd(reg, want(target), false).await,
        Command::Grant { target, verdict, agent, window, json, waybar } => match verdict {
            Some(verdict) => grant_cmd(reg, want(target), verdict, agent.as_deref(), window).await,
            None if json || waybar => consent::report(reg, waybar).await,
            None => bail!("say allow, refuse, stop or ask, or pass --json"),
        },
        _ => unreachable!("dispatch routes only the lease verbs here"),
    }
}

async fn release_cmd(reg: &mut Registry, want: Option<String>) -> Result<()> {
    let views = survey(reg).await;
    reg.save()?;

    let Some(want) = want else {
        let freed = lease::release_all(&views).await?;

        match freed.is_empty() {
            true => eprintln!("phone: {} holds no device", agent::me().label),
            false => eprintln!("phone: released {}", freed.join(", ")),
        }

        return Ok(());
    };

    let view = choose(&views, reg, Some(&want), false, Aim::Bootable).await?;

    match lease::release(&view).await? {
        Some(_) => eprintln!("phone: released {}", view.device.label),
        None => eprintln!("phone: {} was not held", view.device.label),
    }

    Ok(())
}

async fn ask_cmd(reg: &mut Registry, want: Option<String>, text: &str) -> Result<()> {
    let Some(want) = want else {
        bail!("name the device to ask for: `phone ask -t NAME \"...\"`");
    };
    let Some(text) = lease::line(text) else {
        bail!("say what you need the device for: `phone ask -t {want} \"...\"`");
    };

    let views = survey(reg).await;
    reg.save()?;

    let view = choose(&views, reg, Some(&want), false, Aim::Bootable).await?;
    let holder = lease::ask(&view, &text).await?;
    let instead = alloc::instead(&view, &views, reg, Project::here().ok().flatten().as_ref())
        .await
        .map(|free| format!("; meanwhile: {free}"))
        .unwrap_or_default();

    eprintln!(
        "phone: asked {} for {}; it sees this on its next phone verb, retry once it lets go{instead}",
        holder.label, view.device.label
    );

    Ok(())
}

async fn lock_cmd(reg: &mut Registry, want: Option<String>, on: bool) -> Result<()> {
    let views = survey(reg).await;
    reg.save()?;

    let view = choose(&views, reg, want.as_deref(), false, Aim::Bootable).await?;
    let changed = lease::lock(&view, on).await?;

    match (on, changed) {
        (true, true) => eprintln!("phone: locked {}", view.device.label),
        (true, false) => eprintln!("phone: {} was already locked", view.device.label),
        (false, true) => eprintln!("phone: unlocked {}", view.device.label),
        (false, false) => eprintln!("phone: {} was not locked", view.device.label),
    }

    Ok(())
}

async fn grant_cmd(reg: &mut Registry, want: Option<String>, verdict: cli::Verdict, agent: Option<&str>, window: Option<std::time::Duration>) -> Result<()> {
    let Some(want) = want else {
        bail!("name the device: `phone grant NAME allow`");
    };

    let device = consent::named(reg, &want)?;

    eprintln!("phone: {}", consent::rule(&device, verdict, agent, window).await?);

    Ok(())
}

async fn display_cmd(reg: &mut Registry, want: Option<String>, overrides: actions::Overrides, reset: bool) -> Result<()> {
    let view = driving(reg, want.as_deref(), true).await?;

    println!("{}", actions::display(&view, overrides, reset).await?);

    Ok(())
}

async fn run_cmd(reg: &mut Registry, want: Option<String>, command: Vec<String>) -> Result<()> {
    use std::os::unix::process::ExitStatusExt;

    let line = command.join(" ");

    if hook::clears(&line) {
        bail!("refusing to clear logcat: it destroys every app's crash history; `phone app logs <pkg> --since 1m` reads from now on");
    }

    let pinned = hook::pinned_serial(&line);
    let (want, from) = match (want, &pinned, std::env::var("ANDROID_SERIAL").ok()) {
        (Some(t), _, _) => (Some(t), ""),
        (None, Some(s), _) => (Some(s.clone()), ", from adb -s"),
        (None, None, Some(s)) if !s.is_empty() => (Some(s), ", from ANDROID_SERIAL"),
        _ => (None, ""),
    };
    let view = driving(reg, want.as_deref(), true).await?;

    if let (Some(pinned), Some(serial)) = (&pinned, view.reach.serial()) {
        if pinned != serial {
            lease::release(&view).await?;
            bail!("the command pins adb -s {pinned} but phone holds {} ({serial}); use -t {pinned}", view.device.label);
        }
    }

    if view.device.platform.os() != "android" {
        lease::release(&view).await?;
        bail!("{} is not an android device; `run` hands plain adb a serial", view.device.label);
    }

    let Some(serial) = view.reach.serial() else {
        bail!("{} has no adb serial", view.device.label);
    };

    let host = view.server.host().unwrap_or("this machine");
    eprintln!("phone: running on {} ({serial} via {host}{from}); -t picks another", view.device.label);

    let _beat = lease::heartbeat(&view);
    let (program, args) = command.split_first().expect("clap requires a command");
    let status = crate::child::Command::new(program)
        .args(args)
        .envs(view.server.child_env(serial))
        .status()
        .await
        .map_err(|e| anyhow::anyhow!("cannot run {program}: {e}"))?;

    match status.code().or_else(|| status.signal().map(|s| 128 + s)) {
        Some(0) => Ok(()),
        code => Err(Exited(code.unwrap_or(1)).into()),
    }
}

async fn delete_device(reg: &mut Registry, target: &str, yes: bool) -> Result<()> {
    let views = survey(reg).await;
    reg.save()?;

    let view = choose(&views, reg, Some(target), false, Aim::Bootable).await?;
    lease::guard(&view).await?;

    let said = actions::delete(&view.device, &view.reach, yes).await?;

    reg.remove(&view.device.id);
    reg.save()?;

    eprintln!("phone: {said}");

    Ok(())
}

async fn boot_device(
    reg: &mut Registry,
    want: Option<String>,
    over_budget: bool,
    timeout: std::time::Duration,
) -> Result<()> {
    let views = survey(reg).await;
    reg.save()?;

    let view = choose(&views, reg, want.as_deref(), true, Aim::Bootable).await?;
    lease::hold(&view).await?;
    let _beat = lease::heartbeat(&view);

    if !actions::running(&view.reach) {
        memory::admit(reg, &views, &[&view.device], over_budget).await?;
    }

    boot(reg, view, timeout).await
}

async fn net(
    reg: &mut Registry,
    want: Option<String>,
    state: cli::Switch,
    only: Option<cli::Radio>,
) -> Result<()> {
    let view = driving(reg, want.as_deref(), true).await?;
    let on = matches!(state, cli::Switch::On);

    eprintln!(
        "phone: {}",
        actions::net(&view.server, &view.device, on, only).await?
    );

    Ok(())
}

async fn app_view(reg: &mut Registry, want: Option<&str>, action: &AppAction) -> Result<View> {
    match action {
        AppAction::Install { .. } | AppAction::Info { .. } | AppAction::Version { .. } => reaching_unlocked(reg, want).await,
        _ => driving(reg, want, true).await,
    }
}

async fn apps_cmd(reg: &mut Registry, want: Option<String>, action: AppAction) -> Result<()> {
    let view = app_view(reg, want.as_deref(), &action).await?;
    let (server, device) = (&view.server, &view.device);

    let said = match action {
        AppAction::Install { apk } => {
            let (rep, drain) = reporter();
            let res = actions::install(server, device, &apk, &rep).await;

            drop(rep);
            drain.await;

            res?
        }
        AppAction::Launch { app, extras } => {
            apps::launch(server, device, &app, &[], &extras).await?
        }
        AppAction::Stop { app } => apps::stop(server, device, &app).await?,
        AppAction::Push { file, app, dest } => {
            apps::push(server, device, &file, &app, dest.as_deref()).await?
        }
        AppAction::Open { url } => {
            eprintln!("phone: {}", apps::open(server, device, &url).await?);

            return Ok(());
        }
        AppAction::Info { app } => {
            print!("{}", apps::info(server, device, &app).await?);

            return Ok(());
        }
        AppAction::Version { app } => {
            println!("{}", apps::version(server, device, &app).await?);

            return Ok(());
        }
        AppAction::Notifications { app } => {
            println!(
                "{}",
                apps::notifications(server, device, app.as_deref()).await?
            );

            return Ok(());
        }
        AppAction::Logs { app, follow, since } => return logs_cmd(server, device, &app, follow, since).await,
    };

    eprintln!("phone: {said}");

    pids::forget(&device.id);

    Ok(())
}

async fn logs_cmd(
    server: &Server,
    device: &model::Device,
    app: &str,
    follow: bool,
    since: Option<Duration>,
) -> Result<()> {
    let mut cmd = match follow {
        true => actions::logs_command(server, device, app).await?,
        false => match actions::logs_dump(server, device, app, since).await? {
            actions::LogDump::Stream(cmd) => cmd,
            actions::LogDump::NotRunning(said) => {
                eprintln!("phone: {said}");

                return Ok(());
            }
            actions::LogDump::Lines(text, dropped) => {
                if dropped > 0 {
                    eprintln!("phone: {dropped} earlier lines dropped; --since narrows the window");
                }

                print!("{text}");

                return Ok(());
            }
        },
    };

    calls::exec(&cmd);

    bail!("{}", cmd.exec())
}

async fn stream_cmd(
    reg: &mut Registry,
    want: Option<String>,
    size: stream::Size,
    output: stream::Output,
) -> Result<()> {
    let view = reaching_unlocked(reg, want.as_deref()).await?;

    stream::stream(&view.server, &view.device, size, output).await
}

fn disable_host(reg: &mut Registry, name: &str) -> Result<()> {
    if config::get().declares(name) {
        bail!("{name} is enabled in {}; take it out there", config::path().display());
    }

    reg.host_mut(name).enabled = false;
    reg.save()?;

    eprintln!("phone: {name} disabled");

    Ok(())
}

async fn hosts_cmd(reg: &mut Registry, action: Option<HostAction>) -> Result<()> {
    let found = hosts::discover().await;
    let names: Vec<String> = found.iter().map(|h| h.name.clone()).collect();

    reg.sync_hosts(&names);

    match action {
        Some(HostAction::Enable { name }) => {
            // whether ssh has a stanza for the name is not this program's business:
            // MagicDNS, /etc/hosts and plain DNS all reach real machines. Probing on
            // enable, not per survey — an ssh round trip is not a per-refresh cost.
            let Some(caps) = hosts::probe(&name).await else {
                bail!("{name} did not answer; `ssh {name} true` says why");
            };

            let state = reg.host_mut(&name);

            state.enabled = true;
            hosts::stamp(state, caps);

            reg.save()?;

            eprintln!("phone: {name} enabled ({})", caps.label());

            if !caps.any() {
                eprintln!("phone: nothing to drive there; adb, xcrun and tunneld all answered no");
            }

            Ok(())
        }

        Some(HostAction::Budget {
            name,
            reserve,
            emulator_overhead,
            simulator,
        }) => {
            let state = reg.host_mut(&name);
            let mut budget = state.budget.unwrap_or_default();

            for (set, to) in [
                (&mut budget.reserve, reserve),
                (&mut budget.emulator_overhead, emulator_overhead),
                (&mut budget.simulator, simulator),
            ] {
                if let Some(to) = to {
                    if !(to >= 0.0 && to.is_finite()) {
                        bail!("{to} is not a size in GB");
                    }

                    *set = to;
                }
            }

            if reserve.or(emulator_overhead).or(simulator).is_some() {
                state.budget = Some(budget);
                reg.save()?;
            }

            println!("{name}: {}", budget.label());

            Ok(())
        }

        Some(HostAction::Disable { name }) => disable_host(reg, &name),

        None | Some(HostAction::List) => {
            if reg.hosts.is_empty() {
                eprintln!("phone: no Host stanzas in your ssh config");

                return Ok(());
            }

            for state in &reg.hosts {
                let detail = if state.enabled {
                    match state.tunnel_port {
                        Some(port) => format!("{} · adb on :{port}", state.caps.label()),
                        None => state.caps.label(),
                    }
                } else {
                    found
                        .iter()
                        .find(|h| h.name == state.name)
                        .map(|h| h.target.clone())
                        .unwrap_or_default()
                };

                println!(
                    "  {} {:<20} {detail}",
                    if state.enabled { "◉" } else { "○" },
                    state.name
                );
            }

            reg.save()?;

            Ok(())
        }
    }
}

async fn list(reg: &mut Registry, json: bool) -> Result<()> {
    let mut views = survey(reg).await;
    reg.save()?;

    let hosts = memory::hosts_of(&views);
    let (books, tree, rooms) = tokio::join!(lease::books(&views), lease::here_tree(), async {
        match json {
            true => Vec::new(),
            false => memory::rooms(reg, &views, &hosts).await,
        }
    });
    let holds = lease::holds(&views, &books);
    let driven = usage::driven(&views, &books, tree.as_deref());

    usage::rank(&mut views, |v| {
        driven.get(&v.device.id).copied().unwrap_or_default()
    });

    if json {
        return print_json(&views, &holds, &driven);
    }

    for (at, room) in &rooms {
        println!(
            "{}",
            usage::summary(at, &views, &driven, room.as_ref().ok())
        );
    }

    print_table(&views, &holds, &driven);

    for line in memory::lines(&rooms, memory::Room::advice) {
        println!("{line}");
    }

    Ok(())
}

/// The manifest the project verbs act on. Not finding one is the mistake that
/// actually gets made — the command was typed outside the checkout — so the
/// error says what was looked for and where, not that a file is missing.
fn declared() -> Result<Project> {
    let here = std::env::current_dir()?;

    Project::here()?.ok_or_else(|| {
        anyhow::anyhow!(
            "no {} in {} or any directory above it",
            project::FILE,
            here.display()
        )
    })
}

/// A reporter whose steps stream to stderr, so stdout stays reserved for the
/// one thing a caller might pipe (`shot -o -`, the serial from `connect`).
fn reporter() -> (Reporter, impl std::future::Future<Output = ()>) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();

    let printing = tokio::spawn(drain(rx));

    (Reporter::new(tx), async move {
        let _ = printing.await;
    })
}

async fn drain(mut rx: UnboundedReceiver<Step>) {
    let mut last_percent = 0;

    while let Some(step) = rx.recv().await {
        match step {
            Step::Try(t) => eprintln!("  · {t}"),
            Step::Done(t) => eprintln!("  ✓ {t}"),
            Step::Fail(t) => eprintln!("  ✗ {t}"),
            Step::Note(t) => eprintln!("  • {t}"),
            Step::Progress { done, total } => {
                let percent = done * 100 / total.max(1);

                if percent >= last_percent + 10 {
                    last_percent = percent;
                    eprintln!("    {percent}%");
                }
            }
        }
    }
}

/// One device, resolved once. Every screen verb needs the same two things — the
/// host and transport that reach it, and the accessibility target layered on top
/// — and finding them costs a survey of every enabled ssh host.
struct Session {
    view: View,
    target: Option<a11y::Target>,
    focus: Option<(i32, i32)>,
    before: RefCell<Option<Vec<u8>>>,
    read: RefCell<Option<a11y::Screen>>,
    said: RefCell<Option<String>>,
    acted: Cell<bool>,
}

impl Session {
    fn target(&self) -> Result<&a11y::Target> {
        self.target.as_ref().ok_or_else(|| {
            anyhow::anyhow!(
                "{} is a physical iPhone: `shot` works, reading or pressing its screen does not",
                self.view.device.label
            )
        })
    }

    fn say(&self, line: Result<String>) -> Result<()> {
        *self.said.borrow_mut() = Some(line?);

        Ok(())
    }

    async fn open(
        reg: &mut Registry,
        want: Option<&str>,
        focus: Option<(i32, i32)>,
        hold: Hold,
    ) -> Result<Self> {
        let view = reaching(reg, want, true, hold).await?;
        let target = match view.device.platform {
            Platform::Ios => None,
            _ => Some(target_of(&view, focus).await?),
        };

        Ok(Session {
            view,
            target,
            focus,
            before: RefCell::new(None),
            read: RefCell::new(None),
            said: RefCell::new(None),
            acted: Cell::new(false),
        })
    }

    fn pick<'a>(&self, screen: &'a a11y::Screen, what: &str) -> Result<&'a a11y::Node> {
        let shown = a11y::recall(&self.view.device.id);

        a11y::pick_in(&screen.nodes, what, shown.as_deref())
            .or_else(|e| {
                let node = shown
                    .as_deref()
                    .and_then(|shown| a11y::refound(&screen.nodes, what, shown))
                    .ok_or(e)?;

                eprintln!("phone: {what} moved; {} (re-found)", node.label());
                Ok(node)
            })
            .inspect_err(|e: &anyhow::Error| {
                if e.is::<a11y::Ambiguous>() {
                    self.remember(&screen.nodes);
                }
            })
    }

    fn remember(&self, nodes: &[a11y::Node]) {
        if let Err(e) = a11y::remember(&self.view.device.id, nodes) {
            eprintln!("phone: could not keep these rows for @index: {e:#}");
        }
    }
}

/// A screen verb against an already-resolved device.
async fn verb(s: &Session, command: Command) -> Result<()> {
    match command {
        Command::Shot {
            target,
            out,
            crop,
            expand,
            pad,
            scale,
            jpeg,
            settle,
            grid,
        } => {
            let _ = target;

            // a frame is the whole display whatever holds focus, so --focus only
            // reaches the dump that resolves --crop
            if s.focus.is_some() && crop.is_none() {
                bail!("--focus picks the window a dump reads; a frame has no window");
            }

            // reading the frame and reading the elements in it are two calls to
            // the same device, so the crop is worked out off this one view
            let crop = crop_of(s, crop.as_deref(), expand, pad).await?;

            let sink = Sink::from_opt(out.as_deref());
            let shot = actions::Shot {
                crop,
                scale,
                jpeg,
                settle,
                grid: grid_scale(s, grid).await?,
                display: None,
            };

            let before = s.before.take();

            let (rep, drain) = reporter();
            let res = actions::screenshot_after(
                &s.view.server,
                &s.view.device,
                &sink,
                &rep,
                &shot,
                before,
            )
            .await;

            drop(rep);
            drain.await;

            eprintln!("phone: {}{}", res?, legend(s, &shot).await);

            Ok(())
        }

        Command::Do { steps } => sequence(s, &steps).await,
        command => step(s, s.target()?, command).await,
    }
}

async fn step(s: &Session, t: &a11y::Target, command: Command) -> Result<()> {
    match command {
        Command::Size { target, json } => {
            let _ = target;
            let size = a11y::size(t).await?;

            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "width": size.width,
                        "height": size.height,
                        "scale": size.scale,
                        "pixels": [size.width * size.scale, size.height * size.scale],
                    }))?
                );

                return Ok(());
            }

            // the second half is worth printing only where the two spaces differ
            if size.scale == 1.0 {
                println!("{}x{} pixels", size.width, size.height);
            } else {
                println!(
                    "{}x{} points ({}x{} pixels, scale {})",
                    size.width,
                    size.height,
                    size.width * size.scale,
                    size.height * size.scale,
                    size.scale,
                );
            }

            Ok(())
        }

        Command::Snapshot { target, json } => {
            // uiautomator has no display flag; it reads whichever one holds focus
            let _ = target;
            let screen = a11y::dump(t).await?;

            s.remember(&screen.nodes);
            *s.read.borrow_mut() = Some(screen.clone());

            if json {
                print_elements_json(&screen)?;
            } else {
                print_elements(&screen);
            }

            Ok(())
        }

        Command::Tap {
            what,
            double,
            fingers,
            force,
        } => {
            s.say(tap(s, &what, double, fingers.into(), force).await)
        }

        Command::Press { what, hold, force } => {
            let ((x, y), name) = at(s, &what, force).await?;

            // a device tells a press from a tap by how long the touch lasts, not
            // by where it went, so a hold is a drag that stays where it started
            a11y::swipe(t, (x, y), (x, y), hold).await?;
            s.say(Ok(format!("held {} for {}ms", aim((x, y), name), hold.as_millis())))
        }

        Command::Swipe { edge: Some(edge), amount, duration, .. } => scroll::edge(t, edge, amount, duration).await,
        command @ Command::Swipe { until: Some(_), .. } => scroll::until(s, command).await,
        Command::Swipe {
            from: Some(from),
            to,
            duration,
            hold,
            amount,
            fingers,
            force,
            ..
        } => {
            let (from, to) = ends(s, &from, to.as_deref(), amount, force).await?;

            s.say(swipe(s, (from, to), duration, hold, fingers.into()).await)
        }

        Command::Pinch {
            what,
            factor,
            duration,
            angle,
            force,
        } => {
            s.say(pinch(s, &what, factor, duration, angle, force).await)
        }

        Command::Rotate {
            what,
            degrees,
            duration,
            force,
        } => {
            s.say(rotate(s, &what, degrees, duration, force).await)
        }

        Command::Wait {
            what,
            gone,
            timeout,
        } => {
            if what.starts_with('@') {
                bail!("@index numbers one dump and `wait` takes many; name the element");
            }


            let prior = s.read.take();

            wait(
                t,
                &what,
                gone,
                timeout,
                prior.as_ref().map(|p| p.nodes.as_slice()),
            )
            .await
        }

        Command::Type { text } => {

            calls::typed(&text);

            a11y::type_text(t, &text).await?;
            s.say(Ok(format!("typed {} characters", text.chars().count())))
        }

        Command::Fill {
            what,
            text,
            force,
            keep_keyboard,
        } => {
            s.say(fill(s, &what, &text, force, keep_keyboard).await)
        }

        Command::Key { name } => {
            s.say(a11y::key(t, &name).await)
        }

        // `on_screen` is what routed this here, so nothing else can arrive
        _ => unreachable!("not a screen verb"),
    }
}

/// Runs each step against the one device, stopping at the first that fails. The
/// steps are whole commands rather than bare arguments so that every flag keeps
/// the meaning it has on its own, and so that a caller can build one from the
/// same strings it would have typed.
async fn sequence(s: &Session, steps: &[String]) -> Result<()> {
    let mut commands = steps
        .iter()
        .enumerate()
        .map(|(n, raw)| parse_step(n, raw))
        .collect::<Result<Vec<_>>>()?;

    keep_keyboard_for_next_input(&mut commands);

    let settles: Vec<bool> = commands
        .iter()
        .map(|c| matches!(c, Command::Shot { settle: true, .. }))
        .collect();

    for (n, command) in commands.into_iter().enumerate() {
        let raw = &steps[n];

        // named before it runs, not after: a step that hangs is the one an agent
        // needs to see, and its own line only arrives once it is over
        eprintln!("  [{}/{}] {raw}", n + 1, steps.len());

        if command.acts() && settles.get(n + 1) == Some(&true) {
            let (rep, drain) = reporter();
            let frame = actions::capture(&s.view.server, &s.view.device, &rep).await;

            drop(rep);
            drain.await;

            *s.before.borrow_mut() = frame.ok();
        }

        let acts = command.acts();
        let last = n + 1 == steps.len();

        Box::pin(answered(s, command, last))
            .await
        .map_err(|e| anyhow::anyhow!("step {} ({raw}): {e}", n + 1))?;

        s.acted.set(s.acted.get() || acts);
    }

    Ok(())
}

/// Hiding only after the last fill would leave the keyboard over a later `tap`;
/// a `key enter` right after a fill is the field's IME action, and needs it up.
fn keep_keyboard_for_next_input(commands: &mut [Command]) {
    for n in 1..commands.len() {
        if !matches!(commands[n], Command::Fill { .. } | Command::Key { .. }) {
            continue;
        }

        if let Command::Fill { keep_keyboard, .. } = &mut commands[n - 1] {
            *keep_keyboard = true;
        }
    }
}

#[derive(Debug, PartialEq)]
enum After {
    Nothing,
    Settle,
    Report,
}

fn after_step(command: &Command, last: bool) -> After {
    match (command.acts(), last) {
        (false, _) => After::Nothing,
        (true, true) => After::Report,
        (true, false) => After::Settle,
    }
}

fn acted(line: Option<String>, change: Option<&answer::Change>) -> Option<String> {
    let settled = change.map(|c| match c.how {
        answer::How::Restless => {
            format!("settled: still changing after {}ms", c.waited.as_millis())
        }
        _ => format!("settled in {}ms", c.waited.as_millis()),
    });

    match (line, settled) {
        (Some(line), Some(settled)) => Some(format!("{line}, {settled}")),
        (line, settled) => line.or(settled),
    }
}

fn tell(s: &Session, change: Option<&answer::Change>) {
    if let Some(line) = acted(s.said.take(), change) {
        eprintln!("phone: {line}");
    }
}

async fn answered(s: &Session, command: Command, last: bool) -> Result<()> {
    let after = after_step(&command, last);

    if after == After::Nothing {
        return verb(s, command).await;
    }

    s.read.take();

    let report = after == After::Report;
    let first = reads_first(&command);
    let (early, frame) = tokio::join!(
        async {
            match first {
                true => None,
                false => Some(match s.target() {
                    Ok(t) => a11y::dump(t).await,
                    Err(e) => Err(e),
                }),
            }
        },
        async {
            match report {
                true => frame(s).await,
                false => None,
            }
        },
    );

    let early = match early {
        Some(Err(e)) if e.is::<a11y::Asleep>() && !matches!(command, Command::Key { .. }) => {
            return Err(e)
        }
        early => early.and_then(Result::ok),
    };

    s.read.replace(early.clone());
    verb(s, command).await?;

    let stepped = s.read.take();
    let Some(before) = early.or(stepped) else {
        tell(s, None);
        return Ok(());
    };

    let change = answer::after(s.target()?, &before).await;

    tell(s, change.as_ref().ok());

    match (change, report) {
        (Ok(change), true) if change.how == answer::How::Unmoved => {
            println!("{}", unmoved(s, frame, &change.screen).await)
        }
        (Ok(change), true) => print_change(s, &before, &change),
        (Ok(_), false) => *s.read.borrow_mut() = Some(before),
        (Err(e), _) if e.is::<a11y::Asleep>() => println!("the screen is off"),
        (Err(e), _) => eprintln!(
            "phone: the act went through, but the screen after it could not be read: {e:#}"
        ),
    }

    Ok(())
}

fn reads_first(command: &Command) -> bool {
    let named = |what: &str| cli::parse_point(what).is_err();

    match command {
        Command::Tap { what, .. }
        | Command::Press { what, .. }
        | Command::Pinch { what, .. }
        | Command::Rotate { what, .. } => named(what),
        Command::Swipe {
            from: Some(from),
            to: Some(to),
            ..
        } => named(from) || named(to),
        Command::Fill { .. } => true,
        _ => false,
    }
}

const APPEARED_SHOWN: usize = 15;
const GONE_SHOWN: usize = 3;

async fn frame(s: &Session) -> Option<Vec<u8>> {
    let (rep, drain) = reporter();
    let png = actions::capture(&s.view.server, &s.view.device, &rep).await;

    drop(rep);
    drain.await;

    png.ok()
}

fn decode(png: &[u8]) -> Option<image::RgbImage> {
    Some(image::load_from_memory(png).ok()?.to_rgb8())
}

async fn unmoved(s: &Session, before: Option<Vec<u8>>, screen: &a11y::Screen) -> String {
    let drawn = match before {
        Some(before) => match (decode(&before), frame(s).await.as_deref().and_then(decode)) {
            (Some(before), Some(after)) => Some(answer::drawn(&before, &after)),
            _ => None,
        },
        None => None,
    };

    let scale = match (&drawn, &s.target) {
        (Some(answer::Drawn::At(_)), Some(t @ a11y::Target::Simulator(_))) => {
            a11y::size(t).await.ok().map(|z| z.scale)
        }
        _ => Some(1.0),
    };

    match (drawn, scale) {
        (None, _) => format!(
            "unchanged  no row changed within {}s; a slow result still shows up with `wait`, and `shot --grid` shows what the act hit",
            actions::MOVE_LIMIT.as_secs()
        ),
        (Some(answer::Drawn::Still), _) => {
            "unchanged  tree and pixels both still; the act most likely hit nothing that reacts, `shot --grid` shows where it landed".to_string()
        }
        (Some(answer::Drawn::At(px)), Some(scale)) => {
            let at = answer::in_points(px, scale);
            let rows = a11y::rows(&screen.nodes);
            let inside = answer::holder(&rows, at)
                .map(|r| {
                    let index = a11y::recall(&s.view.device.id)
                        .and_then(|shown| shown.iter().position(|v| *v == r.node.signature()))
                        .map(|i| format!(" @{i}"))
                        .unwrap_or_default();

                    format!(" inside {}{index}", a11y::row_label(&r.label))
                })
                .unwrap_or_default();

            format!(
                "unchanged  tree still, but pixels changed at {},{}-{},{}{inside}; drawn content the tree cannot read: look with `shot --crop {},{},{},{}`",
                at.x1,
                at.y1,
                at.x2,
                at.y2,
                at.x1,
                at.y1,
                at.width(),
                at.height()
            )
        }
        (Some(_), _) => {
            "unchanged  tree still, but pixels changed; drawn content the tree cannot read: look with `shot`".to_string()
        }
    }
}

fn print_change(s: &Session, before: &a11y::Screen, change: &answer::Change) {
    let screen = &change.screen;

    println!(
        "changed    {} new, {} gone",
        change.appeared.len(),
        change.gone.len()
    );

    print_changing(change);

    if let Some(keyboard) = screen.keyboard.filter(|k| Some(*k) != before.keyboard) {
        println!("keyboard   {}", keyboard.describe());
    }

    let all = a11y::rows(&screen.nodes);
    let rows: Vec<&a11y::Row> = change
        .appeared
        .iter()
        .take(APPEARED_SHOWN)
        .map(|&i| &all[i])
        .collect();
    let nodes: Vec<&a11y::Node> = rows.iter().map(|r| r.node).collect();

    let mut shown = a11y::recall(&s.view.device.id).unwrap_or_default();

    for (row, index) in rows.iter().zip(answer::number(&mut shown, &nodes)) {
        print_row(screen, row, index);
    }

    if let Err(e) = a11y::remember_rows(&s.view.device.id, &shown) {
        eprintln!("phone: could not keep these rows for @index: {e:#}");
    }

    let more = change.appeared.len().saturating_sub(APPEARED_SHOWN);

    if more > 0 {
        println!("…          {more} more new; `phone snapshot` lists them");
    }

    let rest = beyond(change.gone.len(), GONE_SHOWN);

    if !change.gone.is_empty() {
        let names: Vec<String> = change
            .gone
            .iter()
            .take(GONE_SHOWN)
            .map(|l| a11y::row_label(l))
            .collect();

        println!("gone       {}{rest}", names.join(" | "));
    }
}

fn beyond(count: usize, shown: usize) -> String {
    match count.saturating_sub(shown) {
        0 => String::new(),
        n => format!(" (+{n} more)"),
    }
}

const CHANGING_SHOWN: usize = 3;

fn print_changing(change: &answer::Change) {
    if let Some(line) = changing_line(change) {
        println!("{line}");
    }
}

fn changing_line(change: &answer::Change) -> Option<String> {
    if change.changing.is_empty() || change.how != answer::How::Restless {
        return None;
    }

    let shown = &change.changing[..change.changing.len().min(CHANGING_SHOWN)];

    Some(format!(
        "changing   {}{}",
        shown.join(" | "),
        beyond(change.changing.len(), CHANGING_SHOWN)
    ))
}

fn parse_step(n: usize, raw: &str) -> Result<Command> {
    let words = shell_words::split(raw).map_err(|e| anyhow::anyhow!("step {}: {e}", n + 1))?;

    let parsed =
        Cli::try_parse_from(std::iter::once("phone".to_string()).chain(words)).map_err(|e| {
            anyhow::anyhow!(
                "step {} ({raw}): {}{}",
                n + 1,
                first_line(&e.to_string()),
                help::misplaced(&e)
                    .map(|t| format!("; {t}"))
                    .unwrap_or_default()
            )
        })?;

    // the device and the window were settled before the first step ran, and a
    // step that names either would be describing a different session
    if parsed.target.is_some() || parsed.focus.is_some() {
        bail!(
            "step {} ({raw}): --target and --focus belong on `do`, not on a step",
            n + 1
        );
    }

    let Some(command) = parsed.command else {
        bail!("step {} ({raw}): no verb", n + 1);
    };

    if command.on_screen().is_none() {
        bail!(
            "step {} ({raw}): only verbs that read or press a screen can be sequenced",
            n + 1
        );
    }

    if matches!(command, Command::Do { .. }) {
        bail!("step {} ({raw}): a sequence does not nest", n + 1);
    }

    Ok(command)
}

/// clap renders a usage block under its message, which reads as noise once the
/// message is already being quoted inside a step's own error.
fn first_line(text: &str) -> String {
    text.lines()
        .next()
        .unwrap_or(text)
        .trim_start_matches("error: ")
        .to_string()
}

/// A device to read and press. `uiautomator` and `input` ride the adb transport,
/// so a handset here and an emulator on a mac behave alike. A simulator has no
/// transport at all — CoreSimulator is macOS-local — so its verbs run on the
/// host, which needs a `phone` of its own. An iPhone has neither.
async fn target_of(view: &View, focus: Option<(i32, i32)>) -> Result<a11y::Target> {
    if view.device.platform == Platform::Simulator {
        if focus.is_some() {
            bail!("--focus picks between displays; a simulator has one");
        }

        return Ok(a11y::Target::Simulator(a11y::Simulator {
            at: actions::where_of(&view.device),
            udid: simctl::udid(&view.device)?.to_string(),
        }));
    }

    if view.device.platform.is_hosted() {
        bail!(
            "cannot read or press {} — {} has no adb transport",
            view.device.label,
            view.device.platform
        );
    }

    let serial = connect::serial_of(&view.server, &view.device).await?;

    Ok(a11y::Target::Adb(a11y::Adb {
        display: adb::active_display(&view.server, &serial).await,
        server: view.server.clone(),
        serial,
        focus,
        device: Box::new(view.device.clone()),
    }))
}

/// A point to aim at, and what it turned out to be. `X,Y` is taken literally —
/// a canvas, a map, an unfocused split half — and anything else names an
/// element. The name comes back so that a tap, a hold and a drag all report the
/// same way; a caller that resolved an element wants to see which one.
async fn at(s: &Session, what: &str, force: bool) -> Result<((i32, i32), Option<Named>)> {
    if let Ok(point) = cli::parse_point(what) {
        return Ok((point, None));
    }

    let (screen, node) = find(s, what).await?;

    if !force {
        refuse_covered(&screen, &node)?;
    }

    Ok((pressable(&screen, &node)?, Some(named(&screen, &node, what))))
}

fn pressable(screen: &a11y::Screen, node: &a11y::Node) -> Result<(i32, i32)> {
    screen.reach(node).point().ok_or_else(|| {
        let b = node.bounds;

        anyhow::anyhow!(
            "{} is off the panel at [{},{}][{},{}]; swipe it into view first",
            node.label(),
            b.x1,
            b.y1,
            b.x2,
            b.y2
        )
    })
}

async fn ends(
    s: &Session,
    from: &str,
    to: Option<&str>,
    amount: f64,
    force: bool,
) -> Result<((i32, i32), (i32, i32))> {
    let Some(to) = to else {
        let direction = from
            .parse()
            .map_err(|e| anyhow::anyhow!("{e}; a swipe from a point needs somewhere to go"))?;

        return Ok(a11y::along(a11y::size(s.target()?).await?, direction, amount));
    };

    if amount != DEFAULT_AMOUNT {
        bail!("--amount sizes a directional swipe; this one has both ends");
    }

    Ok((at(s, from, force).await?.0, at(s, to, force).await?.0))
}

const APPEAR_GRACE: Duration = Duration::from_secs(2);

/// Right after an act the next screen may still be drawing or sliding in, and a
/// touch mid-transition is dropped: a name is read until it is there and still.
async fn find(s: &Session, what: &str) -> Result<(a11y::Screen, a11y::Node)> {
    let began = std::time::Instant::now();
    let mut seen = None;

    loop {
        let screen = a11y::dump(s.target()?).await?;
        *s.read.borrow_mut() = Some(screen.clone());
        let late = began.elapsed() >= APPEAR_GRACE;

        let picked = match cli::parse_point(what) {
            Ok(at) => field_at(&screen, at)
                .ok_or_else(|| a11y::Missing(format!("nothing on screen at {what}")).into()),
            Err(_) => s.pick(&screen, what),
        };

        match picked.cloned() {
            Ok(node) if !s.acted.get() || seen == Some(node.bounds) || late => {
                return Ok((screen, node));
            }
            Ok(node) => seen = Some(node.bounds),
            Err(e) if e.is::<a11y::Missing>() && !late => {}
            Err(e) => return Err(e),
        }
    }
}

fn refuse_covered(screen: &a11y::Screen, node: &a11y::Node) -> Result<()> {
    if screen.covered(node) {
        let (x, y) = pressable(screen, node)?;

        bail!(
            "{} at {x},{y} is under the keyboard, which would take the touch; \
             `phone key hide_keyboard` first, or --force",
            node.label()
        );
    }

    Ok(())
}

const FIELD_READS: usize = 4;

fn related(a: &a11y::Node, b: &a11y::Node) -> bool {
    a.bounds.holds(b.bounds.center()) || b.bounds.holds(a.bounds.center())
}

fn editable(node: &a11y::Node) -> bool {
    node.class.contains("EditText") || node.class.contains("TextField") || !node.hint.is_empty()
}

fn field_at(screen: &a11y::Screen, at: (i32, i32)) -> Option<&a11y::Node> {
    screen
        .nodes
        .iter()
        .filter(|n| editable(n) && n.bounds.holds(at))
        .min_by_key(|n| n.bounds.area())
        .or_else(|| screen.under(at))
}

/// Flutter reports focus on its host view, a container around every field, so
/// a focused container in front of an editable target says nothing about it.
fn focused_on(focused: &a11y::Node, target: &a11y::Node) -> bool {
    related(focused, target) && (editable(focused) || !editable(target))
}

fn field_after_tap(focused: &a11y::Node, target: &a11y::Node) -> Option<a11y::Node> {
    match (editable(focused), related(focused, target), editable(target)) {
        (true, _, _) => Some(focused.clone()),
        (false, true, true) => Some(target.clone()),
        (false, true, false) => Some(focused.clone()),
        (false, false, _) => None,
    }
}

fn read_back<'a>(screen: &'a a11y::Screen, field: &a11y::Node) -> Option<&'a a11y::Node> {
    let by_id = (!field.res_id.is_empty())
        .then(|| {
            screen
                .nodes
                .iter()
                .find(|n| n.res_id == field.res_id && n.class == field.class)
        })
        .flatten();

    by_id
        .or_else(|| {
            screen
                .nodes
                .iter()
                .find(|n| n.bounds == field.bounds && n.class == field.class)
        })
        .or_else(|| screen.focused())
}

struct Aimed {
    centre: (i32, i32),
    within: Option<a11y::Bounds>,
    size: a11y::Size,
    name: Option<Named>,
}

async fn aimed(s: &Session, what: &str, force: bool) -> Result<Aimed> {
    let size = a11y::size(s.target()?).await?;

    let (centre, within, name) = match cli::parse_point(what) {
        Ok(point) => (point, None, None),
        Err(_) => {
            let (screen, node) = find(s, what).await?;

            if !force {
                refuse_covered(&screen, &node)?;
            }

            let panel = a11y::Bounds {
                x1: 0,
                y1: 0,
                x2: size.width as i32,
                y2: size.height as i32,
            };
            let within = node.bounds.clipped(&panel).unwrap_or(node.bounds);

            (pressable(&screen, &node)?, Some(within), Some(named(&screen, &node, what)))
        }
    };

    Ok(Aimed {
        centre,
        within,
        size,
        name,
    })
}

async fn pinch(s: &Session, what: &str, factor: f64, duration: Duration, angle: f64, force: bool) -> Result<String> {
    let on = aimed(s, what, force).await?;
    let fingers = a11y::fingers(on.centre, on.within, on.size, factor, angle)?;
    a11y::gesture(s.target()?, &fingers, duration).await?;

    let (from, to) = fingers.gap();
    let way = if factor > 1.0 { "out" } else { "in" };

    Ok(format!(
        "pinched {way} on {}, fingers {from} to {to} apart over {}ms",
        aim(on.centre, on.name),
        duration.as_millis()
    ))
}

async fn rotate(s: &Session, what: &str, degrees: f64, duration: Duration, force: bool) -> Result<String> {
    let on = aimed(s, what, force).await?;
    let fingers = a11y::twist(on.centre, on.within, on.size, degrees)?;
    a11y::gesture(s.target()?, &fingers, duration).await?;

    let way = if degrees > 0.0 { "clockwise" } else { "anticlockwise" };

    Ok(format!(
        "turned two fingers {}° {way} on {}, {} apart, over {}ms",
        degrees.abs(),
        aim(on.centre, on.name),
        fingers.gap().0,
        duration.as_millis()
    ))
}

fn counted(fingers: usize) -> String {
    match fingers {
        1 => String::new(),
        n => format!(" with {n} fingers"),
    }
}

async fn tap(s: &Session, what: &str, double: bool, fingers: usize, force: bool) -> Result<String> {
    let t = s.target()?;
    let ((x, y), name) = at(s, what, force).await?;
    let hit = match &name {
        Some(_) => String::new(),
        None => hit(s.read.borrow().as_ref(), (x, y)),
    };

    if !double && fingers == 1 {
        a11y::tap(t, x, y).await?;

        return Ok(format!("tapped {}{hit}", aim((x, y), name)));
    }

    let taps = if double { 2 } else { 1 };
    let g = a11y::Gesture {
        taps,
        ..a11y::side_by_side((x, y), (x, y), a11y::size(t).await?, fingers)
    };
    a11y::gesture(t, &g, a11y::TAP_DOWN).await?;

    let how = if double { "double-tapped" } else { "tapped" };

    Ok(format!("{how} {}{hit}{}", aim((x, y), name), counted(fingers)))
}

fn hit(screen: Option<&a11y::Screen>, at: (i32, i32)) -> String {
    match screen.map(|s| s.under(at)) {
        None => String::new(),
        Some(Some(node)) => format!(" on {}", node.label()),
        Some(None) => " (no element)".to_string(),
    }
}

async fn swipe(
    s: &Session,
    (from, to): ((i32, i32), (i32, i32)),
    duration: Duration,
    hold: Option<Duration>,
    fingers: usize,
) -> Result<String> {
    let t = s.target()?;

    match (hold, fingers) {
        (Some(_), 2..) => bail!("--hold drags one finger; drop --hold or --fingers"),
        (Some(hold), _) => a11y::drag(t, from, to, hold, duration).await?,
        (None, 1) => a11y::swipe(t, from, to, duration).await?,
        (None, _) => {
            let g = a11y::side_by_side(from, to, a11y::size(t).await?, fingers);
            a11y::gesture(t, &g, duration).await?;
        }
    }

    let held = hold
        .map(|h| format!(" after holding {}ms", h.as_millis()))
        .unwrap_or_default();

    Ok(format!(
        "swiped {},{} to {},{}{} over {}ms{held}",
        from.0,
        from.1,
        to.0,
        to.1,
        counted(fingers),
        duration.as_millis()
    ))
}

async fn fill(
    s: &Session,
    what: &str,
    text: &str,
    force: bool,
    keep_keyboard: bool,
) -> Result<String> {
    let (said, keyboard) = filled(s, what, text, force).await?;

    if !hides_keyboard(keep_keyboard, keyboard) {
        return Ok(said);
    }

    Ok(match a11y::close_keyboard(s.target()?).await {
        Ok(true) => format!("{said}, and closed the keyboard"),
        Ok(false) => said,
        Err(e) => format!("{said}, but the keyboard did not close: {e:#}"),
    })
}

fn hides_keyboard(keep: bool, keyboard: Option<a11y::Keyboard>) -> bool {
    !keep && keyboard.is_none_or(|k| k.shown)
}

async fn filled(
    s: &Session,
    what: &str,
    text: &str,
    force: bool,
) -> Result<(String, Option<a11y::Keyboard>)> {
    let t = s.target()?;

    if !matches!(t, a11y::Target::Adb(_)) {
        return filled_on_simulator(s, what, text, force).await;
    }

    a11y::sendable(text)?;

    let (screen, target) = find(s, what).await?;
    let partial = tail(a11y::partial(&screen.nodes, what));

    calls::secret_if(target.password, text);

    let already = screen.focused().filter(|f| focused_on(f, &target)).cloned();

    let field = match already {
        Some(field) => field,
        None => tap_into(t, &screen, &target, force).await?,
    };

    if !field.is_empty_field() {
        a11y::clear(t, field.text.chars().count()).await?;
    }

    if !text.is_empty() {
        a11y::type_text(t, text).await?;
    }

    let label = field.field_name();

    if field.password {
        calls::secret(text);

        let said = format!(
            "filled {label} with {} characters (a password, not read back){partial}",
            text.chars().count()
        );

        return Ok((said, None));
    }

    read_until_filled(t, &field, text, partial).await
}

async fn filled_on_simulator(
    s: &Session,
    what: &str,
    text: &str,
    force: bool,
) -> Result<(String, Option<a11y::Keyboard>)> {
    let t = s.target()?;

    if text.is_empty() {
        bail!("a simulator has no way to clear a field, so fill cannot empty one there");
    }

    a11y::sendable(text)?;

    let (screen, target) = find(s, what).await?;
    let partial = tail(a11y::partial(&screen.nodes, what));

    if !force {
        refuse_covered(&screen, &target)?;
    }

    let (x, y) = pressable(&screen, &target)?;
    a11y::tap(t, x, y).await?;
    tokio::time::sleep(POLL).await;

    calls::typed(text);
    a11y::type_text(t, text).await?;

    let mut last = None;

    for _ in 0..FIELD_READS {
        tokio::time::sleep(POLL).await;

        let screen = a11y::dump(t).await?;
        match read_typed(&screen, &target, text).map(|now| typed_into(&target, now, text)) {
            Some(Ok(said)) => return Ok((format!("{said}{partial}"), None)),
            Some(Err(e)) => last = Some(e),
            None => {}
        }
    }

    Err(last.unwrap_or_else(|| {
        anyhow::anyhow!("typed into {} but no field on screen reads it back", target.field_name())
    }))
}

fn read_typed<'a>(
    screen: &'a a11y::Screen,
    target: &a11y::Node,
    text: &str,
) -> Option<&'a a11y::Node> {
    let same = read_back(screen, target).filter(|n| n.class == target.class);

    same.filter(|n| n.reads(text))
        .or_else(|| screen.nodes.iter().find(|n| n.reads(text)))
        .or(same)
}

fn typed_into(was: &a11y::Node, now: &a11y::Node, text: &str) -> Result<String> {
    let label = was.field_name();
    let count = text.chars().count();

    if now.reads(text) {
        return Ok(format!("filled {label}, which reads {text:?}"));
    }

    if now.text.chars().count() == count && now.text.chars().all(|c| c == '•') {
        calls::secret(text);

        return Ok(format!("filled {label} with {count} characters (a password, not read back)"));
    }

    if !was.text.is_empty() && now.text == format!("{}{text}", was.text) {
        bail!(
            "{label} reads {:?}: it already held {:?}, which a simulator cannot clear",
            now.text,
            was.text
        );
    }

    bail!("{label} reads {:?} rather than {text:?}", now.text)
}

async fn read_until_filled(
    t: &a11y::Target,
    field: &a11y::Node,
    text: &str,
    partial: &str,
) -> Result<(String, Option<a11y::Keyboard>)> {
    let label = field.field_name();
    let mut last = None;

    for attempt in 0..FIELD_READS {
        if attempt > 0 {
            tokio::time::sleep(POLL).await;
        }

        let screen = a11y::dump(t).await?;
        let now = read_back(&screen, field).cloned();

        match now {
            Some(now) if now.reads(text) => {
                let said = match text.is_empty() {
                    true => format!("emptied {label}{partial}"),
                    false => format!("filled {label}, which reads {text:?}{partial}"),
                };

                return Ok((said, screen.keyboard));
            }
            other => last = other,
        }
    }

    match last {
        Some(now) => {
            let actual = if now.is_empty_field() {
                ""
            } else {
                now.text.as_str()
            };

            bail!("{label} reads {actual:?} rather than {text:?}")
        }
        None => bail!("{label} lost focus while being filled; nothing on screen holds it"),
    }
}

async fn tap_into(
    t: &a11y::Target,
    screen: &a11y::Screen,
    target: &a11y::Node,
    force: bool,
) -> Result<a11y::Node> {
    if !force {
        refuse_covered(screen, target)?;
    }

    let (x, y) = pressable(screen, target)?;
    a11y::tap(t, x, y).await?;

    focus_after_tap(t, target).await
}

async fn focus_after_tap(t: &a11y::Target, target: &a11y::Node) -> Result<a11y::Node> {
    let mut stray = None;

    for _ in 0..FIELD_READS {
        tokio::time::sleep(POLL).await;

        let screen = a11y::dump(t).await?;

        if let Some(f) = screen.focused() {
            match field_after_tap(f, target) {
                Some(field) => return Ok(field),
                None => stray = Some(f.label()),
            }
        }
    }

    match stray {
        Some(other) => bail!("tapped {} but focus went to {other}", target.label()),
        None => bail!("tapped {} but nothing took focus", target.label()),
    }
}

type Named = (String, bool);

fn named(screen: &a11y::Screen, node: &a11y::Node, what: &str) -> Named {
    (node.label(), a11y::partial(&screen.nodes, what))
}

fn tail(partial: bool) -> &'static str {
    if partial { " (partial)" } else { "" }
}

/// `at 416,1627` for a bare point, `Gmail at 416,1627` for a named element.
fn aim(point: (i32, i32), name: Option<Named>) -> String {
    match name {
        Some((name, partial)) => format!("{name} at {},{}{}", point.0, point.1, tail(partial)),
        None => format!("{},{}", point.0, point.1),
    }
}

async fn legend(s: &Session, shot: &actions::Shot) -> String {
    let per_unit = match (shot.grid, &s.target) {
        (Some(per_unit), _) => Some(per_unit),
        (None, Some(a11y::Target::Adb(_))) => Some(1.0),
        (None, Some(t @ a11y::Target::Simulator(_))) => a11y::size(t).await.ok().map(|z| z.scale),
        (None, None) => None,
    };

    per_unit.map(|u| shot.legend(u)).unwrap_or_default()
}

async fn grid_scale(s: &Session, grid: bool) -> Result<Option<f64>> {
    Ok(match grid {
        true => Some(a11y::size(s.target()?).await?.scale),
        false => None,
    })
}

async fn crop_of(
    s: &Session,
    spec: Option<&str>,
    expand: Option<u8>,
    pad: i32,
) -> Result<Option<a11y::Bounds>> {
    Ok(match spec {
        Some(spec) => Some(crop_bounds(s, spec, expand, pad).await?),
        None => None,
    })
}

/// The part of the frame to keep, in pixels. An element is padded because a
/// crop tight to its bounds shows a control with nothing around it to say where
/// on the screen it is; an explicit rectangle is taken as given.
async fn crop_bounds(
    s: &Session,
    spec: &str,
    expand: Option<u8>,
    pad: i32,
) -> Result<a11y::Bounds> {
    let t = s.target()?;
    let size = a11y::size(t).await?;
    let panel = (size.width as i32, size.height as i32);

    let bounds = match rect(spec) {
        Some(bounds) => bounds,
        // a rectangle short of four numbers is a typo, not the name of a
        // control, and looking for an element called "100,200" says nothing
        None if spec.split(',').all(|v| v.trim().parse::<i32>().is_ok()) => {
            bail!(
                "a crop rectangle is X,Y,W,H; '{spec}' has {} numbers",
                spec.split(',').count()
            )
        }
        None => {
            let screen = a11y::dump(t).await?;
            let node = s.pick(&screen, spec)?;

            let bounds = match expand {
                None => node.bounds,
                Some(levels) => widen(node, levels)?,
            };

            bounds.padded(pad, Some(panel))
        }
    };

    Ok(size.in_pixels(bounds))
}

/// The box `levels` up from `node`. The two ways this comes back empty are
/// worth telling apart: an element with no enclosing box at all is a screen
/// with nothing above it, while a snapshot that carries no boxes for anything
/// came from a receiver that predates the field.
fn widen(node: &a11y::Node, levels: u8) -> Result<a11y::Bounds> {
    if node.ancestors.is_empty() {
        bail!(
            "this device reports no boxes around '{}', so --expand has nothing to widen to \
             (a simulator needs a receiver new enough to send them)",
            node.label()
        );
    }

    node.enclosing(levels as usize).ok_or_else(|| {
        anyhow::anyhow!(
            "'{}' is not {levels} boxes deep; it sits inside {}",
            node.label(),
            match node.enclosures() {
                0 => "nothing bigger than itself".to_string(),
                n => format!("{n} of them"),
            }
        )
    })
}

/// `X,Y,W,H`, in the space element bounds are reported in.
fn rect(spec: &str) -> Option<a11y::Bounds> {
    let n: Vec<i32> = spec
        .split(',')
        .map(|v| v.trim().parse())
        .collect::<Result<_, _>>()
        .ok()?;

    let [x, y, w, h] = n[..] else {
        return None;
    };

    Some(a11y::Bounds {
        x1: x,
        y1: y,
        x2: x + w,
        y2: y + h,
    })
}

/// How often the screen is re-read while waiting. A dump costs a round trip and
/// a uiautomator pass, so this is a poll rather than anything finer.
const POLL: std::time::Duration = std::time::Duration::from_millis(500);

/// Blocks until an element is on screen, or gone. More honest than a fixed
/// sleep in both directions: it returns as soon as the screen is ready rather
/// than at the end of a guess, and it fails loudly when the screen never gets
/// there instead of acting on whatever was up at the time.
async fn wait(
    t: &a11y::Target,
    what: &str,
    gone: bool,
    timeout: std::time::Duration,
    prior: Option<&[a11y::Node]>,
) -> Result<()> {
    let started = std::time::Instant::now();
    let before = prior.map(|p| a11y::present(p, what) != gone);
    let mut stale = prior.filter(|p| !gone && a11y::present(p, what));
    let mut erred = None;
    let mut first = true;

    loop {
        // a dump that fails mid-transition is not an answer either way, but one
        // that never goes idle will not answer by the timeout either
        let screen = match a11y::dump(t).await {
            Ok(screen) => Some(screen),
            Err(e) if e.is::<a11y::NotIdle>() || e.is::<a11y::Asleep>() => return Err(e),
            Err(_) => None,
        };
        let present = screen
            .as_ref()
            .map_or(gone, |s| a11y::present(&s.nodes, what));

        if let (Some(p), Some(s)) = (stale, &screen) {
            stale = Some(p).filter(|p| present && !renewed(p, &s.nodes, what));
        }

        halted(what, screen.as_ref().filter(|_| !gone && !present), &mut erred)?;

        let elapsed = started.elapsed();

        if present != gone && (stale.is_none() || elapsed >= timeout.min(APPEAR_GRACE)) {
            eprintln!("phone: {}", waited(what, gone, first, before, stale.is_some(), elapsed));
            return Ok(());
        }

        if elapsed >= timeout {
            return Err(missing(what, gone, timeout, screen));
        }

        tokio::time::sleep(POLL).await;
        first = false;
    }
}

/// Whether a match is new since `prior`: a list row that holds the name of the
/// screen it opens still matches once that screen is up, and is no answer.
fn renewed(prior: &[a11y::Node], nodes: &[a11y::Node], what: &str) -> bool {
    let was: Vec<a11y::Signature> = prior
        .iter()
        .filter(|n| n.matches(what))
        .map(a11y::Node::signature)
        .collect();

    nodes
        .iter()
        .filter(|n| n.matches(what))
        .any(|n| !was.contains(&n.signature()))
}

fn waited(
    what: &str,
    gone: bool,
    first: bool,
    before: Option<bool>,
    stale: bool,
    elapsed: std::time::Duration,
) -> String {
    let state = if gone { "gone" } else { "on screen" };

    match (stale, first, before) {
        (true, _, _) => format!(
            "'{what}' is the same element that was on screen before the last step, and nothing new matched it in {:.1}s; this wait proved nothing",
            elapsed.as_secs_f64()
        ),
        (false, true, Some(true)) if gone => {
            format!("'{what}' was already {state} before the last step; nothing changed")
        }
        (false, true, None) => format!(
            "'{what}' is {state} at the first look, so this wait cannot tell whether your last action did it"
        ),
        _ => format!(
            "'{what}' {} after {:.1}s",
            if gone { "left" } else { "appeared" },
            elapsed.as_secs_f64()
        ),
    }
}

const ERROR_HOLD: Duration = Duration::from_secs(5);

fn halted(
    what: &str,
    screen: Option<&a11y::Screen>,
    since: &mut Option<std::time::Instant>,
) -> Result<()> {
    let Some(screen) = screen.filter(|s| up::error(&s.nodes).is_some()) else {
        *since = None;
        return Ok(());
    };

    if since.get_or_insert_with(std::time::Instant::now).elapsed() >= ERROR_HOLD {
        bail!(
            "'{what}' cannot come up past an error screen{}",
            on_screen(&labels(&screen.nodes))
        );
    }

    Ok(())
}

fn missing(
    what: &str,
    gone: bool,
    timeout: std::time::Duration,
    screen: Option<a11y::Screen>,
) -> anyhow::Error {
    anyhow::anyhow!(
        "'{what}' was still {} after {:.0}s{}",
        if gone { "there" } else { "missing" },
        timeout.as_secs_f64(),
        screen
            .filter(|_| !gone)
            .map_or_else(String::new, |s| instead(&s.nodes, what))
    )
}

fn labels(nodes: &[a11y::Node]) -> Vec<String> {
    a11y::rows(nodes)
        .iter()
        .filter(|r| r.within.is_none())
        .map(|r| a11y::row_label(&r.label))
        .collect()
}

fn instead(nodes: &[a11y::Node], what: &str) -> String {
    match a11y::near(nodes, what) {
        close if close.is_empty() => on_screen(&labels(nodes)),
        close => close,
    }
}

const ON_SCREEN_SHOWN: usize = 6;

fn on_screen(labels: &[String]) -> String {
    let named: Vec<&str> = labels
        .iter()
        .map(String::as_str)
        .filter(|l| !l.is_empty())
        .collect();

    if named.is_empty() {
        return "; nothing on screen".to_string();
    }

    let rest = match named.len().saturating_sub(ON_SCREEN_SHOWN) {
        0 => String::new(),
        n => format!(" (+{n} more)"),
    };

    format!(
        "; on screen: {}{rest}",
        named[..named.len().min(ON_SCREEN_SHOWN)].join(" | ")
    )
}

fn print_elements(screen: &a11y::Screen) {
    if let Some(keyboard) = &screen.keyboard {
        let focus = screen
            .focused()
            .map(a11y::Node::describe_field)
            .unwrap_or_else(|| "nothing".to_string());

        println!("focus     {focus}");
        println!("keyboard  {}", keyboard.describe());
        println!();
    }

    for row in a11y::rows(&screen.nodes)
        .iter()
        .filter(|r| r.within.is_none())
    {
        print_row(screen, row, row.node.index);
    }
}

fn print_row(screen: &a11y::Screen, row: &a11y::Row, index: usize) {
    let node = row.node;
    let reach = screen.reach(node);
    let at = reach
        .point()
        .map_or_else(|| "-".to_string(), |(x, y)| format!("{x},{y}"));
    let press = match (node.clickable, reach) {
        (true, a11y::Reach::On(_) | a11y::Reach::Partly { .. }) => "tap",
        _ => "   ",
    };
    let note = reach.note().map(|n| format!("  {n}")).unwrap_or_default();
    let under = if screen.covered(node) {
        "  under keyboard"
    } else {
        ""
    };

    println!(
        "@{:<3} {press}  {:<40} {at}{note}{under}",
        index,
        a11y::row_label(&row.label)
    );
}

fn print_elements_json(screen: &a11y::Screen) -> Result<()> {
    let rows: Vec<serde_json::Value> = a11y::rows(&screen.nodes)
        .into_iter()
        .map(|row| {
            let node = row.node;
            let reach = screen.reach(node);

            serde_json::json!({
                "ref": format!("@{}", node.index),
                "label": row.label,
                "text": node.text,
                "desc": node.desc,
                "id": node.res_id,
                "clickable": node.clickable,
                "focused": node.focused,
                "covered": screen.covered(node),
                "at": reach.point().map(|(x, y)| [x, y]),
                "off_panel": reach.note(),
                "within": row.within.map(|p| format!("@{p}")),
            })
        })
        .collect();

    println!("{}", serde_json::to_string_pretty(&rows)?);

    Ok(())
}

async fn boot(reg: &mut Registry, view: View, timeout: Duration) -> Result<()> {
    if actions::running(&view.reach) {
        eprintln!("phone: {} is already running", view.device.label);

        return Ok(());
    }

    let (rep, drain) = reporter();
    let res = actions::boot(&view.device, timeout, &rep).await;

    drop(rep);
    drain.await;

    eprintln!("phone: {}", res?);

    let (live, notes) = actions::arrive(reg, &view).await?;

    for note in notes {
        eprintln!("phone: {note}");
    }

    println!("{} is {}", live.device.label, live.reach.label());

    Ok(())
}

/// Resolves a device that is about to be read, pressed or handed an app, which
/// is every verb except the ones whose job is to change what a device *is*:
/// `boot`, `connect`, `use`, `forget`.
///
/// A device that is defined and not running is the state a caller hits
/// constantly and fixes with one command, and every layer below this words it
/// differently — simctl says "Unable to lookup in current state: Shutdown", the
/// receiver says "not booted", `simctl io` says nothing at all and waits out the
/// timeout. All three answer with a udid rather than the name that was typed,
/// and none names the fix. The survey that finds the device already knows, so
/// it is answered here once, in the name it was asked in.
async fn driving(reg: &mut Registry, want: Option<&str>, prefer_recent: bool) -> Result<View> {
    reaching(reg, want, prefer_recent, Hold::Respected).await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hold {
    Respected,
    Ignored,
}

async fn reaching_unlocked(reg: &mut Registry, want: Option<&str>) -> Result<View> {
    let view = reaching(reg, want, true, Hold::Ignored).await?;
    lease::unlocked(&view).await?;

    Ok(view)
}

async fn reaching(
    reg: &mut Registry,
    want: Option<&str>,
    prefer_recent: bool,
    hold: Hold,
) -> Result<View> {
    let named = want
        .map(str::to_string)
        .or_else(|| std::env::var("PHONE_TARGET").ok())
        .filter(|s| !s.is_empty());

    if named.is_none() && hold == Hold::Respected {
        return allocated(reg).await;
    }

    if let Some(view) = match &named {
        Some(w) => discover::known::attached(reg, w).await,
        None => None,
    } {
        return named_admit(reg, view, hold).await;
    }

    let views = match &named {
        Some(w) => {
            discover::survey_until(reg, |views| {
                views
                    .iter()
                    .any(|v| v.device.is(w) && actions::running(&v.reach))
            })
            .await
        }
        None => survey(reg).await,
    };

    reg.save()?;

    let view = choose(&views, reg, want, prefer_recent, Aim::Running).await?;

    if view.reach == model::Reach::Off {
        let fit = memory::fit(reg, &views, &view.device).await;

        bail!(off(&view.device.label, fit));
    }

    if let Some(why) = connect::stranded(&views, &view) {
        bail!(why);
    }

    named_admit(reg, view, hold).await
}

async fn allocated(reg: &mut Registry) -> Result<View> {
    if let Some(view) = sticky(reg).await {
        if let lease::Got::Held(_) = lease::acquire(&view, lease::Take::Respect).await? {
            return admit(view, Hold::Ignored).await;
        }
    }

    let project = Project::here().ok().flatten();

    for _ in 0..3 {
        let views = survey(reg).await;
        reg.save()?;

        let view = match alloc::choose(&views, reg, project.as_ref(), &["android", "ios"], false).await? {
            alloc::Chosen::Use(view) => view,
            alloc::Chosen::Boot(view) | alloc::Chosen::Clone(view) => bail!(off(&view.device.label, None)),
        };

        if let Some(why) = connect::stranded(&views, &view) {
            bail!(why);
        }

        match admit(view, Hold::Respected).await {
            Err(e) if e.is::<Refused>() => continue,
            admitted => return admitted,
        }
    }

    Err(Refused("every device this run chose was taken first; run it again".to_string()).into())
}

async fn sticky(reg: &Registry) -> Option<View> {
    let last = lease::sticky::last()?;
    let view = discover::known::attached(reg, &last.device).await?;

    config::get().pick(&view.device).sticks().then_some(view)
}

async fn named_admit(reg: &mut Registry, view: View, hold: Hold) -> Result<View> {
    let refused = view.clone();

    match admit(view, hold).await {
        Err(e) if e.is::<Refused>() => {
            let views = survey(reg).await;
            let project = Project::here().ok().flatten();
            let instead = alloc::instead(&refused, &views, reg, project.as_ref())
                .await
                .map(|free| format!("instead: {free}"))
                .unwrap_or_else(|| "no other device is free to allocate".to_string());

            Err(Refused(format!("{e}\n{instead}")).into())
        }
        admitted => admitted,
    }
}

async fn admit(view: View, hold: Hold) -> Result<View> {
    calls::device(&view.device);

    if hold == Hold::Respected {
        lease::hold(&view).await?;
    }

    if let Some(looked) = pids::look(&view).await {
        looked.settle();
    }

    connect::settle(&view);

    Ok(view)
}

fn off(label: &str, fit: Option<memory::Fit>) -> String {
    let boot = format!("phone device boot {}", quoted(label));

    match fit {
        Some(memory::Fit::Room(room)) => format!("{label} is off; {room}: `{boot}`"),
        Some(memory::Fit::Full(why)) => format!(
            "{label} is off and there is no room to boot it now: {}\n\
             wait for a `phone down` or a release, or `{boot} --over-budget` boots it anyway; ask before using it",
            why.join("\n")
        ),
        None => format!("{label} is off; start it with `{boot}`"),
    }
}

/// A name with a space in it is one argument only if the shell is told so, and
/// every simulator is named like that.
fn quoted(label: &str) -> String {
    match label.contains(char::is_whitespace) {
        true => format!("\"{label}\""),
        false => label.to_string(),
    }
}

/// `prefer_recent` makes a bare `phone device connect` one keystroke: with nothing
/// to go on it reaches for the last device used rather than a mostly-offline picker.
async fn resolve(
    reg: &mut Registry,
    want: Option<&str>,
    prefer_recent: bool,
    aim: Aim,
) -> Result<View> {
    let views = survey(reg).await;
    reg.save()?;

    choose(&views, reg, want, prefer_recent, aim).await
}

async fn choose(
    views: &[View],
    reg: &Registry,
    want: Option<&str>,
    prefer_recent: bool,
    aim: Aim,
) -> Result<View> {
    let view = chosen(views, reg, want, prefer_recent, aim).await?;

    calls::device(&view.device);

    Ok(view)
}

async fn chosen(
    views: &[View],
    reg: &Registry,
    want: Option<&str>,
    prefer_recent: bool,
    aim: Aim,
) -> Result<View> {
    let want = want
        .map(str::to_string)
        .or_else(|| std::env::var("PHONE_TARGET").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some((host, kind)) = want.as_deref().and_then(|w| host_target(views, w)) {
        return on_host(views, reg, &host, kind, aim).await;
    }

    let mut candidates = candidates(views, want.as_deref(), aim);

    if candidates.is_empty() {
        bail!(match want {
            Some(w) => match close_labels(views, &w).as_slice() {
                [] => format!("no device matching '{w}'"),
                near => format!("no device matching '{w}'; close: {}", near.join(", ")),
            },
            None => "no device reachable (check: adb devices, tailscale status)".to_string(),
        });
    }

    if let Some(view) = want
        .is_none()
        .then(|| untargeted(&candidates, reg, prefer_recent))
        .flatten()
    {
        return Ok(view);
    }

    if candidates.len() == 1 {
        return Ok(candidates.remove(0));
    }

    let index = picker::pick(&candidates, "phone").await?;

    Ok(candidates.remove(index))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Aim {
    Running,
    Bootable,
}

fn untargeted(candidates: &[View], reg: &Registry, prefer_recent: bool) -> Option<View> {
    let current = reg
        .current
        .as_ref()
        .and_then(|id| candidates.iter().find(|v| v.device.id == *id));

    let recent = || {
        candidates
            .iter()
            .filter(|_| prefer_recent)
            .filter(|v| v.device.last_connected.is_some())
            .max_by_key(|v| v.device.last_connected.unwrap_or(0))
    };

    current.or_else(recent).cloned()
}

fn close_labels(views: &[View], want: &str) -> Vec<String> {
    let words = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let wanted = words(want);

    let mut scored: Vec<(usize, &str)> = views
        .iter()
        .map(|v| (words(&v.device.label).iter().filter(|w| wanted.contains(w)).count(), v.device.label.as_str()))
        .filter(|(score, _)| *score > 0)
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    scored.dedup_by(|a, b| a.1 == b.1);
    scored.into_iter().take(3).map(|(_, label)| crate::quoted(label)).collect()
}

fn candidates(views: &[View], want: Option<&str>, aim: Aim) -> Vec<View> {
    let Some(w) = want else {
        return views.to_vec();
    };

    let exact: Vec<View> = views
        .iter()
        .filter(|v| v.device.is(w) || v.answers_to(w))
        .cloned()
        .collect();

    if exact.is_empty() {
        return views
            .iter()
            .filter(|v| v.device.matches(w))
            .cloned()
            .collect();
    }

    let running = |v: &View| actions::running(&v.reach);
    let off = |v: &View| v.reach == model::Reach::Off;
    let named = |v: &View| v.device.is(w);

    let by: &[&dyn Fn(&View) -> bool] = match aim {
        Aim::Running => &[&running, &named],
        Aim::Bootable => &[&off, &running, &named],
    };

    let mut left = exact;

    for keep in by {
        if left.len() <= 1 {
            break;
        }

        let hits: Vec<View> = left.iter().filter(|v| keep(v)).cloned().collect();

        if !hits.is_empty() {
            left = hits;
        }
    }

    left
}

pub(crate) fn host_target(views: &[View], want: &str) -> Option<(String, Option<Platform>)> {
    if views
        .iter()
        .any(|v| v.device.is(want) || v.answers_to(want))
    {
        return None;
    }

    let (host, kind) = match want.split_once('/') {
        Some((host, kind)) => {
            let kind = [Platform::Emulator, Platform::Simulator]
                .into_iter()
                .find(|p| p.as_str().eq_ignore_ascii_case(kind))?;

            (host, Some(kind))
        }
        None => (want, None),
    };

    let host = views
        .iter()
        .filter_map(|v| v.device.host.as_deref())
        .find(|h| h.eq_ignore_ascii_case(host))?;

    Some((host.to_string(), kind))
}

fn pool<'a>(views: &'a [View], host: &str, kind: Option<Platform>) -> Vec<&'a View> {
    views.iter().filter(|v| pooled(v, host, kind)).collect()
}

pub(crate) fn pooled(view: &View, host: &str, kind: Option<Platform>) -> bool {
    matches!(view.device.platform, Platform::Emulator | Platform::Simulator)
        && kind.is_none_or(|k| view.device.platform == k)
        && view.device.host.as_deref() == Some(host)
}

fn pick<'a>(
    pool: &[&'a View],
    driven: &BTreeMap<String, usage::Driven>,
    free: impl Fn(&View) -> bool,
) -> Option<&'a View> {
    let mut up: Vec<&View> = pool
        .iter()
        .copied()
        .filter(|v| actions::running(&v.reach) && free(v))
        .collect();

    usage::rank(&mut up, |v| {
        driven.get(&v.device.id).copied().unwrap_or_default()
    });

    up.first().copied()
}

fn stranded(
    host: &str,
    pool: &[&View],
    driven: &BTreeMap<String, usage::Driven>,
    room: Option<&memory::Room>,
) -> String {
    let mut said = vec![match pool.iter().any(|v| actions::running(&v.reach)) {
        true => format!("everything up on {host} is held by another project"),
        false => format!("nothing on {host} is up"),
    }];

    let off: Vec<&View> = pool
        .iter()
        .copied()
        .filter(|v| v.reach == model::Reach::Off)
        .collect();
    let usual = usage::usual(&off, driven);

    match usual {
        Some((view, true)) => {
            said.push(format!("this project usually boots {}", view.device.label))
        }
        Some((view, false)) => said.push(format!("{} is the most driven there", view.device.label)),
        None => {}
    }

    let fit = room
        .zip(usual)
        .and_then(|(room, (view, _))| room.room_for(view.device.platform));

    if let Some(room) = room {
        said.push(match fit {
            Some(n) if n > 0 => format!("room to boot {n}"),
            _ => room.brief(),
        });
    }

    said.push(match (usual, fit) {
        (_, Some(0)) => format!("`phone device list` shows who holds what on {host}"),
        (Some((view, _)), _) => format!("`phone device boot {}`", quoted(&view.device.label)),
        (None, _) => format!("`phone device list` ranks what {host} has"),
    });

    said.join("; ")
}

async fn on_host(
    views: &[View],
    reg: &Registry,
    host: &str,
    kind: Option<Platform>,
    aim: Aim,
) -> Result<View> {
    let at = ssh::Where::of(Some(host));
    let pool = pool(views, host, kind);

    let (book, tree) = tokio::join!(lease::Book::open(&at), lease::here_tree());
    let book = book.ok();
    let tree = tree.as_deref();

    let driven: BTreeMap<String, usage::Driven> = pool
        .iter()
        .map(|v| {
            let used = book.as_ref().map(|b| b.usage.of(&v.device, tree));

            (v.device.id.clone(), used.unwrap_or_default())
        })
        .collect();

    if aim == Aim::Bootable {
        let off: Vec<&View> = pool
            .iter()
            .copied()
            .filter(|v| v.reach == model::Reach::Off)
            .collect();

        return match usage::usual(&off, &driven) {
            Some((view, _)) => Ok(view.clone()),
            None => bail!("nothing on {host} was driven before; name one: `phone device list` ranks what {host} has"),
        };
    }

    let free = |v: &View| {
        book.as_ref().is_none_or(|b| {
            !matches!(b.standing(&v.device, actions::running(&v.reach)), lease::Standing::Held(_))
        })
    };

    if let Some(view) = pick(&pool, &driven, free) {
        return Ok(view.clone());
    }

    let rooms = memory::rooms(reg, views, std::slice::from_ref(&at)).await;
    let room = rooms.into_iter().next().and_then(|(_, room)| room.ok());

    Err(Refused(stranded(host, &pool, &driven, room.as_ref())).into())
}

fn whose(holder: &lease::Lease) -> String {
    match holder.owned_by(agent::me()) {
        true => format!("yours ({})", model::ago(holder.since)),
        false => holder.describe(model::now()),
    }
}

fn print_table(
    views: &[View],
    holds: &BTreeMap<String, lease::Lease>,
    driven: &BTreeMap<String, usage::Driven>,
) {
    if views.is_empty() {
        eprintln!("phone: nothing reachable or remembered");

        return;
    }

    for view in views {
        let d = &view.device;

        // two AVDs from one image carry one name, and so does a handset listed
        // beside the emulator named after it. The id is what a command can be
        // pointed at without a picker, so it is printed where a name is not
        // enough on its own.
        let name = listed_name(views, d);

        let endpoint = d
            .ranked_endpoints()
            .first()
            .map(|e| {
                let pin = e.pin.as_str();

                if pin.is_empty() {
                    e.addr()
                } else {
                    format!("{} [{pin}]", e.addr())
                }
            })
            // a device driven through a host has no address of its own; the host is it
            .or_else(|| d.host.clone())
            .unwrap_or_else(|| "-".into());

        let row = format!(
            "{:<12} {:<28} {:<20} {:<16} {:<24} {:<12} {}",
            format!("{} {}", d.platform.os(), d.platform.kind()),
            truncate(&name, 28),
            truncate(&d.model, 20),
            view.reach.label(),
            endpoint,
            driven.get(&d.id).copied().unwrap_or_default().label(),
            holds
                .get(&d.id)
                .map(whose)
                .unwrap_or_default(),
        );

        println!("{}", row.trim_end());
    }
}

fn listed_name(views: &[View], d: &model::Device) -> String {
    if views.iter().filter(|v| v.device.label == d.label).count() <= 1 {
        return d.label.clone();
    }

    if d.platform != Platform::Simulator {
        return d.id.clone();
    }

    let udid = d.id.rsplit('/').next().unwrap_or(&d.id);
    let short: String = udid.chars().take(8).collect();

    format!("{} {short}", truncate(&d.label, 19))
}

fn print_json(
    views: &[View],
    holds: &BTreeMap<String, lease::Lease>,
    driven: &BTreeMap<String, usage::Driven>,
) -> Result<()> {
    let rows: Vec<serde_json::Value> = views
        .iter()
        .map(|v| {
            serde_json::json!({
                "hold": holds.get(&v.device.id),
                "driven": driven.get(&v.device.id),
                "id": v.device.id,
                "label": v.device.label,
                "model": v.device.model,
                "platform": v.device.platform.as_str(),
                "os": v.device.platform.os(),
                "kind": v.device.platform.kind(),
                "reach": v.reach.label(),
                "serial": v.reach.serial(),
                "host": v.device.host,
                "discovered_id": v.device.discovered_id,
                "endpoints": v.device.endpoints,
                "last_connected": v.device.last_connected,
            })
        })
        .collect();

    println!("{}", serde_json::to_string_pretty(&rows)?);

    Ok(())
}

fn truncate(s: &str, width: usize) -> String {
    if s.chars().count() <= width {
        return s.to_string();
    }

    s.chars()
        .take(width.saturating_sub(1))
        .chain(['…'])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(what: &str) -> Command {
        Command::Tap {
            what: what.to_string(),
            double: false,
            fingers: Default::default(),
            force: false,
        }
    }

    fn settled_after(how: answer::How, ms: u64, changing: &[&str]) -> answer::Change {
        answer::Change {
            screen: a11y::Screen { nodes: Vec::new(), keyboard: None, panel: None },
            how,
            appeared: Vec::new(),
            gone: Vec::new(),
            changing: changing.iter().map(|c| c.to_string()).collect(),
            waited: std::time::Duration::from_millis(ms),
        }
    }

    fn labelled(text: &str, y: i32) -> a11y::Node {
        a11y::Node {
            index: 0,
            text: text.to_string(),
            desc: String::new(),
            res_id: String::new(),
            class: "android.widget.TextView".to_string(),
            clickable: false,
            bounds: a11y::Bounds { x1: 0, y1: y, x2: 100, y2: y + 50 },
            ancestors: Vec::new(),
            focused: false,
            hint: String::new(),
            password: false,
            parent: None,
        }
    }

    #[test]
    fn a_simulator_fill_reads_back_the_field_or_says_what_it_holds() {
        let empty = labelled("", 300);

        assert!(typed_into(&empty, &labelled("ios-port-1", 300), "ios-port-1").is_ok());
        assert!(typed_into(&empty, &labelled("•••••", 300), "hunter").is_err());
        assert!(typed_into(&empty, &labelled("••••••", 300), "hunter").unwrap().contains("not read back"));

        let held = typed_into(&labelled("old", 300), &labelled("oldnew", 300), "new").unwrap_err();
        assert!(held.to_string().contains("cannot clear"), "{held}");
    }

    #[test]
    fn a_fill_at_a_point_takes_the_field_there_over_the_label_drawn_in_it() {
        let field = a11y::Node { class: "android.widget.EditText".to_string(), ..labelled("", 300) };
        let mut label = labelled("Password", 310);
        label.bounds.y2 = 330;
        let screen = a11y::Screen { nodes: vec![field, label, labelled("Log in", 500)], keyboard: None, panel: None };

        assert_eq!(field_at(&screen, (50, 320)).unwrap().class, "android.widget.EditText");
        assert_eq!(field_at(&screen, (50, 520)).unwrap().text, "Log in");
        assert!(field_at(&screen, (50, 900)).is_none());
        assert!(!a11y::partial(&screen.nodes, "50,320"));
    }

    #[test]
    fn a_simulator_fill_finds_its_text_after_the_keyboard_moved_the_field() {
        let label = labelled("Dev account", 300);
        let screen = a11y::Screen {
            nodes: vec![labelled("Dev account", 300), labelled("ios-port-1", 120)],
            keyboard: None,
            panel: None,
        };

        assert_eq!(read_typed(&screen, &label, "ios-port-1").unwrap().text, "ios-port-1");
    }

    #[test]
    fn a_wait_does_not_take_the_row_that_opened_a_screen_for_its_title() {
        let list = [labelled("Viaje QA Cusco, colecta fija", 700)];
        let still = [labelled("Viaje QA Cusco, colecta fija", 700)];
        let detail = [labelled("Viaje QA Cusco", 200), labelled("Recaudado", 400)];

        assert!(!renewed(&list, &still, "Viaje QA Cusco"));
        assert!(renewed(&list, &detail, "Viaje QA Cusco"));
    }

    #[test]
    fn a_wait_that_only_saw_the_old_element_says_it_proved_nothing() {
        let line = waited("Inicio", false, false, Some(true), true, Duration::from_secs(2));

        assert!(line.contains("proved nothing"), "{line}");
        assert_eq!(
            waited("Inicio", false, true, Some(true), false, Duration::ZERO),
            "'Inicio' appeared after 0.0s"
        );
    }

    #[test]
    fn a_sequence_settles_after_every_act_and_reports_the_last() {
        let steps = [tap("Login"), tap("Next"), parse_step(2, "wait Inbox").unwrap(), tap("Inbox")];
        let last = steps.len() - 1;
        let plan: Vec<After> = steps
            .iter()
            .enumerate()
            .map(|(n, c)| after_step(c, n == last))
            .collect();

        assert_eq!(plan, [After::Settle, After::Settle, After::Nothing, After::Report]);
    }

    #[test]
    fn an_act_line_says_how_long_it_settled() {
        let change = settled_after(answer::How::Moved, 840, &[]);

        assert_eq!(
            acted(Some("tapped Login at 540,1200".into()), Some(&change)).as_deref(),
            Some("tapped Login at 540,1200, settled in 840ms")
        );
        assert_eq!(acted(None, Some(&change)).as_deref(), Some("settled in 840ms"));
        assert_eq!(acted(Some("typed 3 characters".into()), None).as_deref(), Some("typed 3 characters"));
    }

    #[test]
    fn an_act_that_hits_the_cap_says_it_is_still_changing() {
        let change = settled_after(answer::How::Restless, 6000, &["Loading [0,0][10,10]"]);

        assert_eq!(
            acted(Some("tapped Sync at 10,10".into()), Some(&change)).as_deref(),
            Some("tapped Sync at 10,10, settled: still changing after 6000ms")
        );
        assert_eq!(
            changing_line(&change).as_deref(),
            Some("changing   Loading [0,0][10,10]")
        );
    }

    #[test]
    fn rows_changing_before_the_act_are_not_reported() {
        let change = settled_after(answer::How::Moved, 500, &["0:02 [0,0][10,10]"]);

        assert_eq!(changing_line(&change), None);
    }

    fn fill(what: &str, keep_keyboard: bool) -> Command {
        Command::Fill {
            what: what.to_string(),
            text: String::new(),
            force: false,
            keep_keyboard,
        }
    }

    fn kept(commands: &[Command]) -> Vec<Option<bool>> {
        commands
            .iter()
            .map(|c| match c {
                Command::Fill { keep_keyboard, .. } => Some(*keep_keyboard),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_fill_keeps_the_keyboard_only_for_a_fill_or_key_after_it() {
        let enter = || Command::Key {
            name: "enter".to_string(),
        };
        let wait = || Command::Wait {
            what: "Inbox".to_string(),
            gone: false,
            timeout: Duration::from_secs(1),
        };
        let mut commands = vec![
            fill("a", false),
            fill("b", false),
            enter(),
            fill("c", false),
            wait(),
            fill("d", false),
            fill("e", true),
        ];

        keep_keyboard_for_next_input(&mut commands);

        let (keep, hide) = (Some(true), Some(false));

        assert_eq!(
            kept(&commands),
            [keep, keep, None, hide, None, keep, keep],
            "a fill before any other step hides; the last keeps only what it was told"
        );
    }

    #[test]
    fn the_keyboard_is_closed_after_a_fill_unless_kept_or_known_down() {
        let up = Some(a11y::Keyboard {
            shown: true,
            frame: None,
        });
        let down = Some(a11y::Keyboard {
            shown: false,
            frame: None,
        });

        assert!(hides_keyboard(false, up));
        assert!(
            hides_keyboard(false, None),
            "unknown is asked again, not assumed down"
        );
        assert!(!hides_keyboard(false, down));
        assert!(!hides_keyboard(true, up));
    }

    #[test]
    fn a_partial_name_is_flagged_after_where_it_aimed() {
        let screen = a11y::Screen {
            nodes: a11y::parse(
                r#"<hierarchy rotation="0">
  <node class="android.widget.Button" bounds="[0,0][100,100]" clickable="true" text="AG AGENT TASKS OFF" content-desc="" resource-id=""/>
</hierarchy>"#,
            )
            .unwrap(),
            keyboard: None,
            panel: None,
        };
        let node = &screen.nodes[0];

        assert_eq!(
            format!("tapped {}", aim((50, 50), Some(named(&screen, node, "AGENT TASKS")))),
            "tapped AG AGENT TASKS OFF at 50,50 (partial)"
        );
        assert_eq!(
            aim((50, 50), Some(named(&screen, node, "ag agent tasks off"))),
            "AG AGENT TASKS OFF at 50,50"
        );
        assert_eq!(aim((50, 50), Some(named(&screen, node, "@0"))), "AG AGENT TASKS OFF at 50,50");
    }

    #[test]
    fn a_focused_flutter_host_view_is_not_the_field_inside_it() {
        let nodes = a11y::parse(
            r#"<hierarchy rotation="0">
  <node class="android.widget.FrameLayout" bounds="[0,0][1080,2400]" focused="true" text="" content-desc="" resource-id=""/>
  <node class="android.widget.EditText" bounds="[40,560][1040,660]" clickable="true" text="UPGRADE HOST VM" content-desc="" resource-id=""/>
  <node class="android.widget.EditText" bounds="[40,700][1040,800]" clickable="true" text="" content-desc="" resource-id=""/>
</hierarchy>"#,
        )
        .unwrap();
        let (host, address) = (&nodes[0], &nodes[2]);

        assert!(
            !focused_on(host, address),
            "the address field still needs its tap, or the text lands in the name field"
        );
        assert_eq!(
            field_after_tap(host, address).map(|f| f.bounds),
            Some(address.bounds),
            "read the address back, not the host view's empty text"
        );
    }

    #[test]
    fn a_field_with_an_id_is_read_back_wherever_it_moved() {
        let parse = |y: u32| {
            a11y::parse(&format!(
                r#"<hierarchy rotation="0">
  <node class="android.widget.FrameLayout" bounds="[0,0][1080,2400]" focused="true" text="" content-desc="" resource-id=""/>
  <node class="android.widget.EditText" bounds="[40,{y}][1040,{}]" clickable="true" text="10.9.8.7" content-desc="" resource-id="host.address"/>
</hierarchy>"#,
                y + 100
            ))
            .unwrap()
        };
        let field = parse(700).remove(1);
        let after = a11y::Screen {
            nodes: parse(400),
            keyboard: None,
            panel: None,
        };

        assert_eq!(
            read_back(&after, &field).map(|n| n.text.as_str()),
            Some("10.9.8.7"),
            "the keyboard scrolled the form; the id still names the field"
        );
    }

    #[test]
    fn a_missed_wait_with_no_near_spelling_names_what_is_on_screen() {
        let labels = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();

        assert_eq!(
            on_screen(&labels(&["/ UPGRADE / HOSTS", "SSH", "TOOLS"])),
            "; on screen: / UPGRADE / HOSTS | SSH | TOOLS"
        );
        assert_eq!(
            on_screen(&labels(&["a", "b", "c", "d", "e", "f", "g", "h"])),
            "; on screen: a | b | c | d | e | f (+2 more)"
        );
        assert_eq!(
            on_screen(&labels(&["a", "", "b"])),
            "; on screen: a | b",
            "an unnamed row tells the agent nothing"
        );
        assert_eq!(on_screen(&[]), "; nothing on screen");
    }

    #[test]
    fn a_step_with_a_flag_of_another_verb_names_that_verb() {
        let err = |raw| parse_step(0, raw).err().unwrap().to_string();

        assert_eq!(
            err("wait Inbox --settle"),
            "step 1 (wait Inbox --settle): unexpected argument '--settle' found; --settle belongs to `shot`"
        );
        assert!(
            err("swipe up --timeout 3")
                .ends_with("; --timeout belongs to `up`, `wait`, `device boot`, `daemon`"),
            "an exact flag elsewhere beats clap's look-alike on this verb"
        );
        assert_eq!(
            err("tap OK --xyzzy"),
            "step 1 (tap OK --xyzzy): unexpected argument '--xyzzy' found"
        );
    }

    #[test]
    fn a_name_that_needs_quoting_is_handed_back_ready_to_paste() {
        assert_eq!(quoted("iPhone 17 Pro Max"), "\"iPhone 17 Pro Max\"");
        assert_eq!(quoted("pixel-9"), "pixel-9");
    }

    #[test]
    fn a_simulator_sharing_its_name_keeps_it_and_adds_a_typeable_udid() {
        let sim = |id: &str| {
            View::new(
                Device::new(id, "iPad (A16)", Platform::Simulator),
                Reach::Off,
            )
        };

        let views = vec![
            sim("rose/E6A29D48-6AD8-4F4B-9C6B-0A1B2C3D4E5F"),
            sim("rose/11111111-2222-3333-4444-555555555555"),
            emu("android_id:1111aaaa", "pixel_7-api36", Reach::Known),
            emu("avd:mac/pixel_7-api36", "pixel_7-api36", Reach::Off),
            emu("avd:mac/pixel_7-api36-c", "pixel_7-api36-c", Reach::Off),
        ];

        assert_eq!(listed_name(&views, &views[0].device), "iPad (A16) E6A29D48");
        assert_eq!(listed_name(&views, &views[2].device), "android_id:1111aaaa");
        assert_eq!(listed_name(&views, &views[4].device), "pixel_7-api36-c");
    }

    #[test]
    fn an_off_device_says_whether_booting_it_is_welcome() {
        let room = memory::Fit::Room("rose has room for it (6.3 GB left, it needs 2.5)".into());

        assert_eq!(
            off("pixel_7-api36", Some(room)),
            "pixel_7-api36 is off; rose has room for it (6.3 GB left, it needs 2.5): \
             `phone device boot pixel_7-api36`"
        );

        let full = memory::Fit::Full(vec![
            "no room on rose: this needs 2.5 GB and 0.4 is left".into()
        ]);
        let said = off("iPad (A16)", Some(full));

        assert!(said.starts_with("iPad (A16) is off and there is no room to boot it now: no room"));
        assert!(said.contains("`phone device boot \"iPad (A16)\" --over-budget`"));

        assert_eq!(
            off("pixel_7-api36", None),
            "pixel_7-api36 is off; start it with `phone device boot pixel_7-api36`"
        );
    }

    use model::{Device, Reach};

    fn mac() -> Server {
        Server::Remote {
            host: "mac".into(),
            port: 5038,
        }
    }

    fn emu(id: &str, label: &str, reach: Reach) -> View {
        View::new(Device::new(id, label, Platform::Emulator), reach).on(mac())
    }

    fn attached(serial: &str) -> Reach {
        Reach::Attached {
            serial: serial.into(),
            wireless: false,
        }
    }

    fn ids(views: &[View]) -> Vec<&str> {
        views.iter().map(|v| v.device.id.as_str()).collect()
    }

    fn wiped() -> Vec<View> {
        vec![
            emu(
                "android_id:1111aaaa",
                "pixel_7-api36",
                attached("emulator-5554"),
            ),
            emu("android_id:2222bbbb", "pixel_7-api36", Reach::Known),
            emu("android_id:3333cccc", "pixel_7-api36", Reach::Known),
            emu(
                "android_id:4444dddd",
                "pixel_7-api36-b",
                attached("emulator-5556"),
            ),
        ]
    }

    #[test]
    fn a_name_shared_with_rows_left_by_a_wipe_means_the_one_running() {
        let views = wiped();

        assert_eq!(
            ids(&candidates(&views, Some("pixel_7-api36"), Aim::Running)),
            ["android_id:1111aaaa"]
        );
    }

    #[test]
    fn booting_a_name_that_is_running_finds_it_running_rather_than_asking() {
        let views = wiped();

        assert_eq!(
            ids(&candidates(&views, Some("pixel_7-api36"), Aim::Bootable)),
            ["android_id:1111aaaa"]
        );
    }

    #[test]
    fn booting_a_name_a_running_handset_shares_starts_the_avd() {
        let handset = View::new(
            Device::new("SERIALNUMBER01", "pixel-9", Platform::Android),
            attached("SERIALNUMBER01"),
        );
        let avd = emu("avd:mac/pixel-9", "pixel-9", Reach::Off);

        let views = [handset, avd];

        assert_eq!(
            ids(&candidates(&views, Some("pixel-9"), Aim::Bootable)),
            ["avd:mac/pixel-9"]
        );
        assert_eq!(
            ids(&candidates(&views, Some("pixel-9"), Aim::Running)),
            ["SERIALNUMBER01"]
        );
    }

    #[test]
    fn an_unknown_device_name_lists_labels_sharing_a_word() {
        let views = [
            emu("android_id:1111", "pixel_7-api36", attached("emulator-5554")),
            emu("android_id:2222", "pixel_7-api36-b", attached("emulator-5556")),
            View::new(Device::new("UDID-1", "iPhone 17 Pro", Platform::Simulator), Reach::Online).on(mac()),
        ];

        assert_eq!(close_labels(&views, "iPhone 17 2205D353"), vec!["\"iPhone 17 Pro\""]);
        assert_eq!(close_labels(&views, "pixel_7-api36-c"), vec!["pixel_7-api36", "pixel_7-api36-b"]);
        assert!(close_labels(&views, "galaxy").is_empty());
    }

    #[test]
    fn a_coordinate_tap_says_when_it_hit_nothing() {
        let empty = a11y::Screen { nodes: Vec::new(), keyboard: None, panel: None };

        assert_eq!(hit(Some(&empty), (223, 940)), " (no element)");
        assert_eq!(hit(None, (223, 940)), "", "an unread screen claims nothing");
    }

    #[test]
    fn two_running_devices_of_one_name_are_still_asked_about() {
        let views = [
            emu("android_id:1111", "sdk_gphone", attached("emulator-5554")),
            emu("android_id:2222", "sdk_gphone", attached("emulator-5556")),
        ];

        assert_eq!(
            candidates(&views, Some("sdk_gphone"), Aim::Running).len(),
            2
        );
    }

    #[test]
    fn a_serial_names_the_device_holding_it_on_any_host() {
        let views = wiped();

        for want in ["emulator-5556", "mac/emulator-5556"] {
            assert_eq!(
                ids(&candidates(&views, Some(want), Aim::Running)),
                ["android_id:4444dddd"],
                "{want}"
            );
        }
    }

    #[test]
    fn a_serial_still_filed_under_a_row_loses_to_the_device_holding_it() {
        let mut ghost = Device::new("android_id:5555eeee", "tablet-api35", Platform::Emulator);

        ghost.add_alias("emulator-5554");

        let views = [View::new(ghost, Reach::Known), wiped().remove(0)];

        assert_eq!(
            ids(&candidates(&views, Some("emulator-5554"), Aim::Running)),
            ["android_id:1111aaaa"]
        );
    }

    #[test]
    fn a_local_serial_typed_in_full_beats_the_same_serial_on_a_host() {
        let local = View::new(
            Device::new("emulator-5554", "remote-android", Platform::Emulator),
            attached("emulator-5554"),
        );
        let hosted = emu(
            "mac/emulator-5554",
            "remote-android",
            attached("emulator-5554"),
        );

        let views = [hosted, local];

        assert_eq!(
            ids(&candidates(&views, Some("emulator-5554"), Aim::Running)),
            ["emulator-5554"]
        );
    }

    #[test]
    fn a_substring_is_never_narrowed_to_whichever_is_running() {
        let views = wiped();

        assert_eq!(candidates(&views, Some("pixel"), Aim::Running).len(), 4);
    }

    use crate::usage::tests::on_rose;

    fn rose() -> Vec<View> {
        vec![
            on_rose("avd:pixel", "pixel", Platform::Emulator, Reach::Off),
            on_rose(
                "avd:tab",
                "tab",
                Platform::Emulator,
                attached("emulator-5554"),
            ),
            on_rose(
                "avd:fold",
                "fold",
                Platform::Emulator,
                attached("emulator-5556"),
            ),
            on_rose("AAAA", "iPhone 17", Platform::Simulator, Reach::Off),
        ]
    }

    fn used(project: u64, all: u64) -> usage::Driven {
        let of = |count| (count > 0).then_some(usage::Use { at: 1, count });

        usage::Driven {
            project: of(project),
            all: of(all),
        }
    }

    #[test]
    fn a_host_with_a_kind_names_its_devices_of_that_kind() {
        let views = rose();

        assert_eq!(host_target(&views, "ROSE"), Some(("rose".into(), None)));
        assert_eq!(
            host_target(&views, "rose/sim"),
            Some(("rose".into(), Some(Platform::Simulator)))
        );
        assert_eq!(host_target(&views, "rose/tablet"), None);
        assert_eq!(host_target(&views, "nyx"), None);
        assert_eq!(
            ids(&pool(&views, "rose", Some(Platform::Emulator))
                .into_iter()
                .cloned()
                .collect::<Vec<_>>()),
            ["avd:pixel", "avd:tab", "avd:fold"]
        );
    }

    #[test]
    fn a_device_named_like_a_host_wins_over_the_host() {
        let mut views = rose();
        views.push(on_rose("avd:rose", "rose", Platform::Emulator, Reach::Off));

        assert_eq!(host_target(&views, "rose"), None);
        assert_eq!(host_target(&views, "emulator-5554"), None);
    }

    #[test]
    fn a_host_gives_the_most_driven_device_up_that_nobody_else_holds() {
        let views = rose();
        let pool = pool(&views, "rose", None);
        let driven = BTreeMap::from([
            ("avd:tab".to_string(), used(0, 40)),
            ("avd:fold".to_string(), used(2, 2)),
        ]);

        let got = pick(&pool, &driven, |_| true).map(|v| v.device.id.as_str());
        assert_eq!(got, Some("avd:fold"));

        let got = pick(&pool, &driven, |v| v.device.id != "avd:fold").map(|v| v.device.id.as_str());
        assert_eq!(got, Some("avd:tab"));

        assert!(pick(&pool, &driven, |_| false).is_none());
    }

    #[test]
    fn a_host_with_nothing_up_spells_out_what_to_boot() {
        let views = rose();
        let off: Vec<View> = views
            .iter()
            .filter(|v| v.reach == Reach::Off)
            .cloned()
            .collect();
        let pool = pool(&off, "rose", None);

        let driven = BTreeMap::from([("avd:pixel".to_string(), used(3, 9))]);
        assert_eq!(
            stranded("rose", &pool, &driven, None),
            "nothing on rose is up; this project usually boots pixel; `phone device boot pixel`"
        );

        let driven = BTreeMap::from([("AAAA".to_string(), used(0, 9))]);
        assert_eq!(
            stranded("rose", &pool, &driven, None),
            "nothing on rose is up; iPhone 17 is the most driven there; `phone device boot \"iPhone 17\"`"
        );

        let everyone = super::pool(&views, "rose", None);
        assert_eq!(
            stranded("rose", &everyone, &BTreeMap::new(), None),
            "everything up on rose is held by another project; `phone device list` ranks what rose has"
        );
    }
}
