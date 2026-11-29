//! Starting an app, stopping it, and handing it a URL.
//!
//! Without these the only way into an app is to press its icon, which needs the
//! launcher to be in front — so the first act of driving a screen depends on
//! which screen is already up. These three do not care what is on screen.
//!
//! Each verb is one device-side script rather than a sequence of calls, because
//! every `adb shell` is a round trip to whichever host holds the device, and the
//! useful version of `launch` takes three of them.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};

use crate::adb::{self, Server};
use crate::connect::serial_of;
use crate::model::{Device, Platform};
use crate::{simctl, ssh};

/// Long enough for a cold start on a loaded emulator, short enough that a
/// launch which is never going to happen is reported rather than waited on.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);

const STOP_TIMEOUT: Duration = Duration::from_secs(15);

const PUSH_TIMEOUT: Duration = Duration::from_secs(120);

const PID_WAIT: Duration = Duration::from_secs(5);

/// A package name on Android, a bundle id on iOS. The two are the same shape,
/// which is why one check covers both.
///
/// Everything here ends up inside a shell command on the device, so this is
/// also what keeps a name from carrying syntax rather than an identifier.
pub fn app_id(app: &str) -> Result<&str> {
    if app.is_empty()
        || !app
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        bail!("invalid app id: {app}");
    }

    Ok(app)
}

/// A URL is not an identifier and cannot be validated down to a charset — a
/// query string is allowed to hold nearly anything. What it must not do is end
/// the quoting it is about to sit inside, so that is the whole of the check.
pub fn url(raw: &str) -> Result<&str> {
    if raw.is_empty() || raw.contains('\'') || raw.chars().any(char::is_whitespace) {
        bail!("a url cannot be empty or hold quotes or spaces: {raw}");
    }

    if !raw.contains(':') {
        bail!("{raw} has no scheme; a url to open looks like https://… or myapp://…");
    }

    Ok(raw)
}

/// The launcher intent first, which is what a user pressing the icon sends. An
/// app whose launchable activity is not declared the usual way answers that
/// with an error and exit 0 alike, so the fallback asks the package manager
/// which component to name and starts it outright.
fn launch_script(app: &str, extras: &[(String, String)]) -> String {
    let with: String = match extras {
        [] => String::new(),
        _ => std::iter::once(" -S".to_string())
            .chain(extras.iter().map(|(k, v)| format!(" --es '{k}' '{v}'")))
            .collect(),
    };

    format!(
        r#"out=$(am start{with} -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -p {app} 2>&1)
case "$out" in
  *Error*) ;;
  *) echo "$out"; exit 0 ;;
esac
comp=$(cmd package resolve-activity --brief -a android.intent.action.MAIN -c android.intent.category.LAUNCHER {app} 2>/dev/null | tail -1)
case "$comp" in
  */*) exec am start{with} -n "$comp" 2>&1 ;;
  *) echo "$out"; exit 1 ;;
esac"#
    )
}

/// `args` reach the app as its own `argv`, which is how a runtime that would
/// otherwise sit on a menu can be told what to start. Only a simulator takes
/// them: `am start` sends an intent rather than spawning a process, so Android
/// has no argv to put them in, and a manifest declaring them for it is refused
/// when it is read rather than ignored here.
pub async fn launch(
    server: &Server,
    device: &Device,
    app: &str,
    args: &[String],
    extras: &[(String, String)],
) -> Result<String> {
    let app = app_id(app)?;

    if device.platform == Platform::Ios {
        bail!("cannot launch an app on an iPhone from here");
    }

    if device.platform == Platform::Simulator {
        let mut argv = match extras {
            [] => vec![],
            _ => vec!["--terminate-running-process".to_string()],
        };

        argv.extend([simctl::udid(device)?.to_string(), app.to_string()]);
        argv.extend(args.iter().cloned());
        argv.extend(
            extras
                .iter()
                .flat_map(|(k, v)| [format!("-{k}"), v.clone()]),
        );

        let ran = crate::actions::where_of(device)
            .exec(
                // `"$@"` rather than a fixed `"$1" "$2"`, so that however many
                // arguments the manifest declares arrive as that many words
                r#"xcrun simctl launch "$@""#,
                &argv.iter().map(String::as_str).collect::<Vec<_>>(),
                LAUNCH_TIMEOUT,
            )
            .await?;

        if !ran.ok() {
            bail!("{}", refused(server, device, &ran.said, app).await);
        }

        // simctl answers `com.example.app: 51234`
        let said = ran.text();

        return Ok(match said.rsplit_once(": ") {
            Some((_, pid)) => format!("launched {app} on {} (pid {})", device.label, pid.trim()),
            None => format!("launched {app} on {}", device.label),
        });
    }

    if !args.is_empty() {
        bail!("{} takes no launch arguments", device.label);
    }

    let serial = attached(server, device).await?;
    let script = launch_script(app, extras);

    let out = adb::run_timeout(server, &["-s", &serial, "shell", &script], LAUNCH_TIMEOUT).await?;

    let said = format!("{}{}", out.stdout, out.stderr);

    if !out.ok() || said.contains("Error") {
        bail!("{}", refused(server, device, &said, app).await);
    }

    // the pid is the only proof that separates a started app from an intent the
    // system accepted and dropped. `am start` returns once the intent is sent,
    // before a cold process has forked, so one look is too early
    match settled_pid(server, &serial, app).await {
        Some(pid) => Ok(format!("launched {app} on {} (pid {pid})", device.label)),
        None => Ok(format!(
            "started {app} on {}, but nothing ran under that name within {}s",
            device.label,
            PID_WAIT.as_secs()
        )),
    }
}

async fn settled_pid(server: &Server, serial: &str, app: &str) -> Option<String> {
    let deadline = tokio::time::Instant::now() + PID_WAIT;

    loop {
        if let Some(pid) = adb::pidof(server, serial, app).await {
            return Some(pid);
        }

        if tokio::time::Instant::now() >= deadline {
            return None;
        }

        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The three ways a launch fails read very differently on the wire and mean the
/// same thing, so all of them are answered with the step that fixes it. A
/// simulator names no bundle and no reason, only `code=4`.
fn absent(said: &str) -> bool {
    let said = said.trim();

    said.contains("does not exist")
        || said.contains("unable to resolve")
        || said.contains("FBSOpenApplicationServiceErrorDomain, code=4")
        || said.is_empty()
}

async fn refused(server: &Server, device: &Device, said: &str, app: &str) -> String {
    let ids = match absent(said) {
        true => installed_ids(server, device).await.unwrap_or_default(),
        false => Vec::new(),
    };

    missing(said, app, &ids)
}

fn missing(said: &str, app: &str, ids: &[String]) -> String {
    if !absent(said) {
        return detail(said.trim()).to_string();
    }

    match nearest(app, ids).as_slice() {
        [] => format!("nothing launchable named {app}; `phone app install` it first"),
        near => format!(
            "nothing launchable named {app}; installed and close: {} (or `phone app install` it)",
            near.join(", ")
        ),
    }
}

async fn installed_ids(server: &Server, device: &Device) -> Result<Vec<String>> {
    if device.platform == Platform::Simulator {
        let ran = crate::actions::where_of(device)
            .exec(r#"xcrun simctl listapps "$1""#, &[simctl::udid(device)?], LAUNCH_TIMEOUT)
            .await?;

        return Ok(ran
            .text()
            .lines()
            .filter_map(|l| l.trim().strip_prefix("CFBundleIdentifier = "))
            .map(|id| id.trim_end_matches(';').trim_matches('"').to_string())
            .collect());
    }

    let serial = attached(server, device).await?;
    let out = adb::run_timeout(server, &["-s", &serial, "shell", "pm list packages"], LAUNCH_TIMEOUT).await?;

    Ok(out
        .stdout
        .lines()
        .filter_map(|l| l.trim().strip_prefix("package:"))
        .map(str::to_string)
        .collect())
}

const GENERIC_SEGMENTS: &[&str] = &["com", "org", "net", "io", "dev", "app", "apps", "android", "ios", "debug", "release", "mobile"];

fn segments(id: &str) -> Vec<String> {
    id.split(['.', '_', '-'])
        .map(str::to_ascii_lowercase)
        .filter(|s| s.len() > 1 && !GENERIC_SEGMENTS.contains(&s.as_str()))
        .collect()
}

fn nearest(app: &str, ids: &[String]) -> Vec<String> {
    let want = segments(app);

    let mut scored: Vec<(usize, &String)> = ids
        .iter()
        .filter(|id| id.as_str() != app)
        .map(|id| (segments(id).iter().filter(|s| want.contains(s)).count(), id))
        .filter(|(score, _)| *score > 0)
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    scored.into_iter().take(3).map(|(_, id)| id.clone()).collect()
}

/// The installed base.apk is the streamed file byte for byte, so size picks it.
pub async fn just_installed(server: &Server, serial: &str, size: u64) -> Option<String> {
    let script = r#"pm list packages -f -3 | while IFS= read -r l; do l=${l#package:}; stat -c "%Y %s ${l##*=}" "${l%=*}" 2>/dev/null; done"#;
    let out = adb::run_timeout(server, &["-s", serial, "shell", script], LAUNCH_TIMEOUT).await.ok()?;

    newest_of_size(&out.stdout, size)
}

fn newest_of_size(listing: &str, size: u64) -> Option<String> {
    listing
        .lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            let mtime: u64 = words.next()?.parse().ok()?;
            let bytes: u64 = words.next()?.parse().ok()?;
            let id = words.next()?;

            (bytes == size).then(|| (mtime, id.to_string()))
        })
        .max_by_key(|(mtime, _)| *mtime)
        .map(|(_, id)| id)
}

pub async fn stop(server: &Server, device: &Device, app: &str) -> Result<String> {
    let app = app_id(app)?;

    if device.platform == Platform::Ios {
        bail!("cannot stop an app on an iPhone from here");
    }

    if device.platform == Platform::Simulator {
        let ran = on_host(
            device,
            r#"xcrun simctl terminate "$1" "$2""#,
            app,
            STOP_TIMEOUT,
        )
        .await?;

        // simctl says `found nothing to terminate` and fails for an app that
        // was not up, which is the state being asked for rather than an error
        if !ran.ok() {
            return match ran.said.contains("found nothing to terminate") {
                true => Ok(format!("{app} was not running on {}", device.label)),
                false => bail!("{}", ran.said),
            };
        }

        return Ok(format!("stopped {app} on {}", device.label));
    }

    let serial = attached(server, device).await?;

    // `am force-stop` succeeds against a package that was never running and one
    // that does not exist alike, so the pid is read first or there is nothing to
    // report but a guess
    let script = format!("pidof {app} 2>/dev/null; am force-stop {app} >/dev/null 2>&1");

    let out = adb::run_timeout(server, &["-s", &serial, "shell", &script], STOP_TIMEOUT).await?;

    if !out.ok() {
        bail!("{}", out.stderr.trim());
    }

    Ok(match out.trimmed().split_whitespace().next() {
        Some(pid) => format!("stopped {app} on {} (was pid {pid})", device.label),
        None => format!("{app} was not running on {}", device.label),
    })
}

pub async fn push(server: &Server, device: &Device, file: &Path, app: &str, dest: Option<&str>) -> Result<String> {
    let app = app_id(app)?;

    if device.platform.os() != "android" {
        bail!("app push writes through run-as, which only android has");
    }

    let name = file.file_name().and_then(|n| n.to_str());
    let dest = match (dest, name) {
        (Some(dest), _) => dest.to_string(),
        (None, Some(name)) => format!("files/{name}"),
        (None, None) => bail!("name a destination for {}", file.display()),
    };
    let size = std::fs::metadata(file).with_context(|| format!("cannot read {}", file.display()))?.len();
    let serial = attached(server, device).await?;

    let mut cmd = tokio::process::Command::from(server.command());
    cmd.args(["-s", &serial, "exec-in", &push_script(app, &dest)])
        .stdin(std::fs::File::open(file)?)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let out = tokio::time::timeout(PUSH_TIMEOUT, cmd.output())
        .await
        .map_err(|_| anyhow!("push to {} timed out after {}s", device.label, PUSH_TIMEOUT.as_secs()))??;
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));

    if !out.status.success() || !said.trim().is_empty() {
        bail!("{}", said.trim());
    }

    let stat = format!("run-as {app} stat -c %s {}", shell_words::quote(&dest));
    let landed = adb::run_timeout(server, &["-s", &serial, "shell", &stat], STOP_TIMEOUT).await?;

    match landed.trimmed().parse::<u64>() {
        Ok(n) if n == size => Ok(format!("pushed {size} bytes to {app}:{dest} on {}", device.label)),
        _ => bail!("{app}:{dest} on {} holds {} after the push, not {size} bytes", device.label, landed.trimmed()),
    }
}

fn push_script(app: &str, dest: &str) -> String {
    let dest = shell_words::quote(dest);
    let inner = format!(r#"mkdir -p "$(dirname {dest})" && cat > {dest}"#);

    format!("run-as {app} sh -c {}", shell_words::quote(&inner))
}

pub async fn open(server: &Server, device: &Device, raw: &str) -> Result<String> {
    let raw = url(raw)?;

    if device.platform == Platform::Ios {
        bail!("cannot open a url on an iPhone from here");
    }

    if device.platform == Platform::Simulator {
        let ran = on_host(
            device,
            r#"xcrun simctl openurl "$1" "$2""#,
            raw,
            LAUNCH_TIMEOUT,
        )
        .await?;

        if !ran.ok() {
            bail!("{}", unhandled(&ran.said, raw));
        }

        return Ok(format!("opened {raw} on {}", device.label));
    }

    let serial = attached(server, device).await?;
    let script = format!("am start -a android.intent.action.VIEW -d '{raw}' 2>&1");

    let out = adb::run_timeout(server, &["-s", &serial, "shell", &script], LAUNCH_TIMEOUT).await?;
    let said = format!("{}{}", out.stdout, out.stderr);

    if !out.ok() || said.contains("Error") {
        bail!("{}", unhandled(&said, raw));
    }

    Ok(format!("opened {raw} on {}", device.label))
}

/// Whether `app` is on the device at all.
///
/// The other half of the freshness question `up` asks: a build can be current
/// and the device still not carry it — a wiped emulator, a fresh AVD, an
/// uninstall between runs. Answering it costs one round trip and saves a build
/// that would otherwise be skipped as up to date.
pub async fn installed(server: &Server, device: &Device, app: &str) -> Result<bool> {
    let app = app_id(app)?;

    if device.platform == Platform::Ios {
        bail!("cannot read what is installed on an iPhone from here");
    }

    if device.platform == Platform::Simulator {
        // `get_app_container` exits non-zero for a bundle id the simulator does
        // not carry, which is the whole answer
        let ran = on_host(
            device,
            r#"xcrun simctl get_app_container "$1" "$2""#,
            app,
            LAUNCH_TIMEOUT,
        )
        .await?;

        return Ok(ran.ok());
    }

    let serial = attached(server, device).await?;

    // `pm list packages <name>` matches on substring, so the answer has to be
    // compared rather than counted: `app.example` would report `app.example.dev`
    // as itself
    let script = format!("pm list packages {app}");
    let out = adb::run_timeout(server, &["-s", &serial, "shell", &script], LAUNCH_TIMEOUT).await?;

    if !out.ok() {
        bail!("{}", out.stderr.trim());
    }

    Ok(out
        .stdout
        .lines()
        .filter_map(|l| l.trim().strip_prefix("package:"))
        .any(|name| name == app))
}

/// A url nothing is registered for is the common failure and both platforms
/// describe it in their own words, neither of which names the scheme. On a
/// simulator the words are a number: `LSApplicationWorkspaceErrorDomain` 115.
fn unhandled(said: &str, raw: &str) -> String {
    let said = said.trim();
    let scheme = raw.split_once(':').map(|(s, _)| s).unwrap_or(raw);

    if said.contains("unable to resolve")
        || said.contains("NSOSStatusErrorDomain")
        || said.contains("LSApplicationWorkspaceErrorDomain, code=115")
    {
        return format!("no app on this device handles {scheme}: urls");
    }

    detail(said).to_string()
}

/// The line worth printing out of what a device said. Android puts it first and
/// starts it with `Error`; a simulator buries it under a line naming a domain
/// and a code, and repeats it under a second one. Neither header is readable,
/// and printing all four lines to say one thing is worse than printing none.
fn detail(said: &str) -> &str {
    let lines = || {
        said.lines().map(str::trim).filter(|l| {
            !l.is_empty()
                && !l.starts_with("An error was encountered")
                && !l.starts_with("Underlying error")
        })
    };

    lines()
        .find(|l| l.starts_with("Error"))
        .or_else(|| lines().next())
        .unwrap_or(said)
}

/// One `simctl` verb against a simulator, always in the shape `<verb> <udid>
/// <thing>`, run on the machine holding the simulator — this one when it is
/// here. It goes through `Where::exec` rather than a plain command because a
/// remote session's own exit code cannot be trusted: a brokered one is 0
/// whatever simctl did, which is the difference between reporting a launch and
/// reporting that an app nobody installed started fine.
async fn on_host(device: &Device, verb: &str, arg: &str, limit: Duration) -> Result<ssh::Ran> {
    crate::actions::where_of(device)
        .exec(verb, &[simctl::udid(device)?, arg], limit)
        .await
}

pub async fn notifications(server: &Server, device: &Device, app: Option<&str>) -> Result<String> {
    let app = app.map(app_id).transpose()?;

    if device.platform.is_hosted() {
        bail!(
            "cannot read notifications on {}; only Android exposes them",
            device.label
        );
    }

    let serial = attached(server, device).await?;
    let out = adb::run_timeout(
        server,
        &["-s", &serial, "shell", "dumpsys notification --noredact"],
        STOP_TIMEOUT,
    )
    .await?;

    if !out.ok() {
        bail!("{}", out.stderr.trim());
    }

    let lines: Vec<String> = posted(&out.stdout)
        .into_iter()
        .filter(|n| app.is_none_or(|a| n.pkg == a))
        .map(|n| format!("{}: {} — {}", n.pkg, n.title, n.text))
        .collect();

    Ok(match lines.is_empty() {
        true => format!("no notifications on {}", device.label),
        false => lines.join("\n"),
    })
}

pub async fn info(server: &Server, device: &Device, app: &str) -> Result<String> {
    let app = app_id(app)?;

    if device.platform.is_hosted() {
        bail!("cannot read the package record on {}; Android only", device.label);
    }

    let serial = attached(server, device).await?;
    let out = adb::run_timeout(
        server,
        &["-s", &serial, "shell", &format!("dumpsys package {app}")],
        STOP_TIMEOUT,
    )
    .await?;

    if !out.ok() {
        bail!("{}", out.stderr.trim());
    }

    Ok(out.stdout)
}

pub async fn version(server: &Server, device: &Device, app: &str) -> Result<serde_json::Value> {
    let app = app_id(app)?;

    let found = match device.platform {
        Platform::Ios => bail!("cannot read app versions on an iPhone from here"),
        Platform::Simulator => {
            let ran = crate::actions::where_of(device)
                .exec(r#"xcrun simctl listapps "$1""#, &[simctl::udid(device)?], STOP_TIMEOUT)
                .await?;

            if !ran.ok() {
                bail!("{}", ran.said);
            }

            bundle_version(&ran.text(), app)
        }
        _ => {
            let serial = attached(server, device).await?;
            let out = adb::run_timeout(
                server,
                &["-s", &serial, "shell", &format!("dumpsys package {app}")],
                STOP_TIMEOUT,
            )
            .await?;

            if !out.ok() {
                bail!("{}", out.stderr.trim());
            }

            package_version(&out.stdout, app)
        }
    };

    let installed = found.is_some();
    let (version, build) = found.unwrap_or_default();

    Ok(serde_json::json!({
        "app": app,
        "device": device.label,
        "installed": installed,
        "version": version,
        "build": build,
    }))
}

fn package_version(dump: &str, app: &str) -> Option<(Option<String>, Option<String>)> {
    let header = format!("Package [{app}]");
    let mut lines = dump.lines().skip_while(|l| !l.trim_start().starts_with(&header));
    let depth = indent(lines.next()?);
    let (mut name, mut code) = (None, None);

    for line in lines.take_while(|l| indent(l) > depth) {
        for word in line.split_whitespace() {
            if let Some(v) = word.strip_prefix("versionName=") {
                name.get_or_insert(v.to_string());
            } else if let Some(v) = word.strip_prefix("versionCode=") {
                code.get_or_insert(v.to_string());
            }
        }
    }

    Some((name, code))
}

fn bundle_version(listing: &str, app: &str) -> Option<(Option<String>, Option<String>)> {
    let value = |line: &str, key: &str| {
        let rest = line.trim().strip_prefix(key)?.trim_start().strip_prefix('=')?;

        Some(rest.trim().trim_end_matches(';').trim_matches('"').to_string())
    };

    listing.split("};").find_map(|block| {
        let found = block.lines().any(|l| value(l, "CFBundleIdentifier").as_deref() == Some(app));

        found.then(|| {
            let (mut name, mut code) = (None, None);

            for line in block.lines() {
                name = name.or_else(|| value(line, "CFBundleShortVersionString"));
                code = code.or_else(|| value(line, "CFBundleVersion"));
            }

            (name, code)
        })
    })
}

#[derive(Debug, Default, PartialEq)]
struct Posted {
    pkg: String,
    title: String,
    text: String,
}

fn posted(dump: &str) -> Vec<Posted> {
    let mut lines = dump
        .lines()
        .skip_while(|l| l.trim() != "Notification List:");
    let Some(header) = lines.next() else {
        return vec![];
    };
    let depth = indent(header);
    let mut found: Vec<Posted> = vec![];

    for line in lines.take_while(|l| l.trim().is_empty() || indent(l) > depth) {
        let line = line.trim();

        if let Some(rest) = line.strip_prefix("NotificationRecord(") {
            let pkg = rest.split_whitespace().find_map(|w| w.strip_prefix("pkg="));
            found.push(Posted {
                pkg: pkg.unwrap_or_default().to_string(),
                ..Posted::default()
            });
        } else if let (Some(n), Some(v)) = (found.last_mut(), extra(line, "android.title=")) {
            n.title = v;
        } else if let (Some(n), Some(v)) = (found.last_mut(), extra(line, "android.text=")) {
            n.text = v;
        }
    }

    found
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn extra(line: &str, key: &str) -> Option<String> {
    let (_, value) = line.strip_prefix(key)?.split_once(" (")?;

    Some(value.strip_suffix(')').unwrap_or(value).to_string())
}

async fn attached(server: &Server, device: &Device) -> Result<String> {
    serial_of(server, device).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_version_is_read_off_its_own_record() {
        const DUMP: &str = "Package Changes:\n  User 0:\n    seq=17, package=app.cuentacero.staging\n\nPackages:\n  Package [app.cuentacero.staging] (b251cb0):\n    userId=10014\n    pkg=Package{3e2b39c app.cuentacero.staging}\n    codePath=/data/app/app.cuentacero.staging-bFLZENlhA-eGxkR4Qe4AVA==\n    resourcePath=/data/app/app.cuentacero.staging-bFLZENlhA-eGxkR4Qe4AVA==\n    legacyNativeLibraryDir=/data/app/app.cuentacero.staging-bFLZENlhA-eGxkR4Qe4AVA==/lib\n    primaryCpuAbi=arm64-v8a\n    secondaryCpuAbi=null\n    versionCode=230 minSdk=24 targetSdk=36\n    versionName=2026.6.21\n    splits=[base]\n    timeStamp=2026-11-26 12:17:13\n\nHidden system packages:\n  Package [app.cuentacero.staging] (1):\n    versionCode=1 minSdk=24 targetSdk=36\n    versionName=0.0.1\n";

        assert_eq!(
            package_version(DUMP, "app.cuentacero.staging"),
            Some((Some("2026.6.21".into()), Some("230".into())))
        );
        assert_eq!(package_version(DUMP, "app.cuentacero"), None);
        assert_eq!(package_version("Compiler stats:\n  Unable to find package: no.such.app\n", "no.such.app"), None);
    }

    #[test]
    fn a_bundle_version_is_read_off_its_own_entry() {
        const LISTING: &str = r#"{
    "com.apple.Bridge" =     {
        ApplicationType = System;
        CFBundleIdentifier = "com.apple.Bridge";
        CFBundleShortVersionString = "1.0";
        CFBundleVersion = 1;
    };
    "app.cuentacero.staging" =     {
        ApplicationType = User;
        Bundle = "file:///Users/dev/Library/Developer/CoreSimulator/Devices/AAAA/data/Containers/Bundle/Application/BBBB/CuentaCero.app/";
        CFBundleDisplayName = "Cuenta Cero";
        CFBundleExecutable = CuentaCero;
        CFBundleIdentifier = "app.cuentacero.staging";
        CFBundleName = CuentaCero;
        CFBundleShortVersionString = "2026.6.21";
        CFBundleVersion = 230;
        GroupContainers =         {
        };
        Path = "/Users/dev/CuentaCero.app";
    };
}"#;

        assert_eq!(
            bundle_version(LISTING, "app.cuentacero.staging"),
            Some((Some("2026.6.21".into()), Some("230".into())))
        );
        assert_eq!(bundle_version(LISTING, "com.apple.Bridge"), Some((Some("1.0".into()), Some("1".into()))));
        assert_eq!(bundle_version(LISTING, "app.cuentacero"), None);
    }

    #[test]
    fn a_push_destination_survives_both_shells() {
        assert_eq!(
            push_script("com.example.app", "files/my seed.json"),
            r#"run-as com.example.app sh -c 'mkdir -p "$(dirname '\''files/my seed.json'\'')" && cat > '\''files/my seed.json'\'''"#
        );
    }

    #[test]
    fn a_missing_app_id_suggests_installed_ids_sharing_a_name_segment() {
        let ids: Vec<String> = ["com.android.settings", "dev.luisnquin.dazzle", "dev.luisnquin.upgrade", "com.google.android.apps.photos"]
            .map(String::from)
            .to_vec();

        assert_eq!(nearest("com.dazzle.app", &ids), vec!["dev.luisnquin.dazzle"]);
        assert_eq!(nearest("dev.upgrade", &ids), vec!["dev.luisnquin.upgrade"]);
        assert!(nearest("com.example.app", &ids).is_empty(), "com and app are not a name");

        let said = missing("Error: Activity class does not exist.", "com.dazzle.app", &ids);
        assert!(said.contains("installed and close: dev.luisnquin.dazzle"), "{said}");
    }

    #[test]
    fn the_installed_package_is_the_newest_of_the_apk_size() {
        let listing = "1700000000 4096 com.other\n1700000500 123456 dev.luisnquin.dazzle\n1600000000 123456 com.stale\ngarbage\n";

        assert_eq!(newest_of_size(listing, 123456).as_deref(), Some("dev.luisnquin.dazzle"));
        assert_eq!(newest_of_size(listing, 1), None);
    }

    #[test]
    fn refuses_an_app_id_that_could_carry_shell_syntax() {
        assert!(app_id("com.example.app").is_ok());
        assert!(app_id("host.exp.Exponent").is_ok());
        assert!(app_id("com.example app; rm -rf /").is_err());
        assert!(app_id("$(id)").is_err());
        assert!(app_id("").is_err());
    }

    /// A url is quoted on the device side rather than validated to a charset,
    /// so the one thing that must not get through is the quote itself.
    #[test]
    fn refuses_a_url_that_could_end_its_own_quoting() {
        assert!(url("https://example.com/a?b=1&c=2").is_ok());
        assert!(url("exp+cuenta-cero://expo-development-client/?url=x").is_ok());
        assert!(url("https://example.com/'; reboot; '").is_err());
        assert!(url("https://example.com/a b").is_err());
    }

    /// The bug this closes: every simulator verb went through `host_of`, which
    /// errors for a device that hangs off no host — so a `phone` running on the
    /// mac could not stop, open or query an app on a simulator sitting right
    /// there. The script stands in for `xcrun`, which this machine has not got.
    #[tokio::test]
    async fn a_simulator_verb_runs_here_when_the_simulator_is_here() {
        let device = Device::new(
            "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".to_string(),
            "iPhone 16".to_string(),
            Platform::Simulator,
        );

        let ran = on_host(
            &device,
            r#"printf '%s %s' "$1" "$2""#,
            "com.example.app",
            LAUNCH_TIMEOUT,
        )
        .await
        .unwrap();

        assert_eq!(
            ran.text(),
            "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE com.example.app"
        );
    }

    /// Without a scheme `am start -d` resolves nothing and says so in words
    /// that do not mention the url, which is a round trip to learn a typo.
    #[test]
    fn refuses_a_url_with_no_scheme() {
        let err = url("example.com").unwrap_err().to_string();

        assert!(err.contains("no scheme"), "{err}");
    }

    #[test]
    fn a_launch_that_resolves_nothing_says_what_to_do_about_it() {
        let said = missing("Error: Activity class does not exist.", "com.example.app", &[]);

        assert!(said.contains("phone app install"), "{said}");
    }

    /// The fallback has to run for an app whose launcher activity is missing
    /// from the intent, and must not run when the first start worked — the
    /// second `am start` would relaunch an app already in front.
    #[test]
    fn the_launcher_intent_is_tried_before_the_package_manager_is_asked() {
        let script = launch_script("com.example.app", &[]);
        let (first, rest) = script.split_once("resolve-activity").unwrap();

        assert!(first.contains("category.LAUNCHER -p com.example.app"));
        assert!(first.contains("exit 0"), "a clean start must stop there");
        assert!(rest.contains("am start -n"));
    }

    #[test]
    fn only_the_shade_is_read_from_a_notification_dump() {
        const DUMP: &str = "Current Notification Manager state:\n  Notification List:\n    NotificationRecord(0x0f9e2c4a: pkg=app.repbit user=UserHandle{0} id=7 tag=null importance=4 key=0|app.repbit|7|null|10190: Notification(channel=invites))\n      uid=10190 userId=0\n      extras={\n        android.title=String (Ana te invit\u{f3})\n        android.text=SpannableString (Liga de amigos (beta))\n        android.subText=null\n      }\n    NotificationRecord(0x1: pkg=com.android.systemui user=UserHandle{0} id=1 tag=null)\n      extras={\n        android.title=null\n      }\n\n  mSnoozedNotifications:\n    NotificationRecord(0x2: pkg=gone.app user=UserHandle{0} id=2 tag=null)\n        android.title=String (snoozed)\n";

        assert_eq!(
            posted(DUMP),
            vec![
                Posted {
                    pkg: "app.repbit".into(),
                    title: "Ana te invit\u{f3}".into(),
                    text: "Liga de amigos (beta)".into()
                },
                Posted {
                    pkg: "com.android.systemui".into(),
                    ..Posted::default()
                },
            ]
        );
        assert!(posted("no list here").is_empty());
    }

    #[test]
    fn extras_restart_the_app_and_ride_both_starts() {
        let script = launch_script("com.example.app", &[("dev_sub".into(), "ana b".into())]);
        let (first, rest) = script.split_once("resolve-activity").unwrap();

        assert!(
            first.contains("am start -S --es 'dev_sub' 'ana b' -a"),
            "{first}"
        );
        assert!(
            rest.contains("am start -S --es 'dev_sub' 'ana b' -n"),
            "{rest}"
        );
    }

    /// A simulator identifies both failures by a number and says nothing else
    /// about them, so the number is the only thing there is to recognise.
    #[test]
    fn a_simulator_failure_is_read_off_the_code_it_carries() {
        const NOT_INSTALLED: &str = "An error was encountered processing the command (domain=FBSOpenApplicationServiceErrorDomain, code=4):\nSimulator device failed to launch com.example.nope.";
        const NO_HANDLER: &str = "An error was encountered processing the command (domain=LSApplicationWorkspaceErrorDomain, code=115):\nSimulator device failed to open exp+nope://x.";

        assert!(missing(NOT_INSTALLED, "com.example.nope", &[]).contains("phone app install"));
        assert_eq!(
            unhandled(NO_HANDLER, "exp+nope://x"),
            "no app on this device handles exp+nope: urls"
        );
    }

    /// Four lines of domains and codes to say one thing, and the sentence in
    /// words is never the first of them.
    #[test]
    fn an_unrecognised_simulator_failure_prints_its_sentence_not_its_domain() {
        let said = "An error was encountered processing the command (domain=X, code=9):\nSimulator device refused.\nUnderlying error (domain=X, code=9):\n\tsomething";

        assert_eq!(detail(said), "Simulator device refused.");
    }

    #[test]
    fn an_unhandled_url_is_reported_by_its_scheme() {
        let said = unhandled(
            "Error: Activity not started, unable to resolve Intent",
            "exp+app://x",
        );

        assert_eq!(said, "no app on this device handles exp+app: urls");
    }
}
