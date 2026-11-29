# Phone

`phone` drives every Android handset, emulator and iOS simulator reachable from
this machine, including the ones on remote Macs (rose) over ssh. Use it instead
of `adb`, `emulator`, `simctl`, `avdmanager` or `ssh <host> …`: it boots with a
memory check, holds the device for your project, and survives macOS shell quirks
a hand-rolled `nohup emulator &` does not.

This page is enough to work without `phone --help`. Reach for
`phone help <verb>` only when a flag below is not enough.

## Keep calls few

A call costs about a second; the tool round trip costs more. So:

- Pass no target. Each command allocates a device for you and keeps it leased
  to you while you use it: the one you hold, else a free running one. Pin one
  with `-t` or `export PHONE_TARGET=<name>` only when a specific device matters,
  in this shell only, never in a shell rc file.
- Put steps known in advance in one `phone do "…" "…"`: one survey, one tool
  call. A step is parsed like a command line, so quote multi-word names
  inside it: `"wait 'Order history'"`. Chain only names you have already seen:
  a step after an act names something on the next screen, and one guessed
  wrong aborts every step after it.
- Every act (`tap`, `press`, `swipe`, `pinch`, `rotate`, `key`, `type`, `fill`),
  including each step of a `do`, waits for the screen to settle and says how
  long: `tapped Login at 540,1200, settled in 840ms`. Alone or as the last step
  of a `do` it then prints what changed: `changed N new, M gone`, the new rows
  with an `@index` you can use, then what went; or `unchanged`. Do not follow
  it with `snapshot` or `wait` to check. `wait` is for something slower than
  the settle, like a network result still loading.
- Never `sleep` between an act and a read. `wait <what>` and `shot --settle`
  return as soon as the screen catches up.
- Never pipe `phone` through `head` or `tail`: its output is already trimmed,
  and a cut drops rows or the error line.
- A refusal names its next step. Take that step; never repeat the refused call
  unchanged. `the screen is off` wants one `phone key wakeup`. A boot that
  timed out fails the same way again: read the log it names first.

## Pick a device

`phone device list` prints a per-host summary (memory left, what may still boot),
then the devices ranked by how often this project drives them. Take the top
row unless told otherwise.

| state | next step |
| --- | --- |
| `attached`, `online` | drive it |
| `off` | `phone device boot <name>` |
| `known`, `offline` | `phone device connect <name>` |
| `unauthorized` | the user accepts the dialog on the device |

A name matches on text, model, host or alias: `-t pixel_7`, `-t rose` (its most-driven free
running device), `-t rose/emu`, `-t rose/sim`.

Exit status 3 means "not now", not broken: the device is held by another agent,
or its host has no memory for a boot. The message names the holder, how long it
has been idle and a free alternative. Do not pass `--take` or `--over-budget`
without asking the user. When done with a device, `phone release` hands it back.
A device "locked by" someone is the user's: stop and ask them. Never try to
unlock it or reach it by other means (raw adb, simctl, another target).

In a repo with `phone.toml`, run `phone up` first. It allocates one device per
platform the project builds for, boots, forwards ports, installs a fresh build
and opens the app, doing only what is missing, and is safe to repeat. It returns
once the `ready` text phone.toml declares is on screen, or fails with the dev
client's error; without `ready` it only proves no load error is showing.
`phone status` checks without changing anything: exit 2 is drift on your device,
4 only on another platform's. `phone down` stops and releases what you hold.

A script or tool that speaks plain adb (a just recipe, gradle, `flutter test`)
runs under `phone run -- <cmd>`: it leases the device, hands the command
`ANDROID_SERIAL` and, for a device on rose, the forwarded `ADB_SERVER_SOCKET`,
and exits with its status. Never export those by hand.

## Verbs

```
phone snapshot                      # elements on screen, as text with @index
phone tap "Log in" | @3 | X,Y       # name (or whole words of one label), snapshot row, or coordinate (prints the element it hit)
phone tap <what> --double | --fingers 2  # one double-tap gesture; 2-5 fingers
phone press <what> --hold 2s        # long press
phone swipe up|down|left|right [--amount 0.6] | swipe <from> <to> [--hold 1500ms]
phone swipe up --fingers 3          # fingers side by side; a simulator takes 2
phone swipe up --until "About phone" # one call scrolls until it is wholly visible, prints its @index
phone swipe --edge left|right|top|bottom  # system edge gesture: back, shade, home
phone pinch <what> 2 | 0.5 [--angle 90]  # two fingers: >1 zooms in, <1 out
phone rotate <what> 45 | -90        # two fingers turning: positive is clockwise
phone type "text"                   # into whatever has focus
phone fill <field> "text"           # focus, clear, type, read back, close the keyboard [--keep-keyboard]
phone key back|home|enter|tab|…     # go back with `key back`, not a named arrow; iOS: an edge swipe
phone keyboard hide                 # close the keyboard without navigating
phone wait <what> [--gone] [--timeout 15s]
phone shot -o /tmp/s.png [--crop <what>|@N [--expand 1]] [--scale 0.3 --jpeg 60] [--settle] [--grid]
phone size                          # panel size and scale
phone do "fill Email a@b.co" "tap 'Log in'"  # the last act prints what changed
phone record -s 5 --frames changed
phone device list|boot|shutdown|connect|reverse 8081
phone device net off|on [--only wifi|data]   # off then on resets stale sockets
phone app install app.apk | stop <id> | open <url> | notifications [<id>]  # install prints the package id
phone app logs <id> [--since 5m] [-f] # prints the running process's lines and exits; -f streams
phone app info <id>                   # dumpsys package record; reads through a hand hold
phone app version <id>                # {app,device,installed,version,build} JSON; android and simulators
phone display [--size 720x1600] [--density 320] [--font-scale 1.3] [--reset]  # android; reverted on release
phone app launch <id> [--extra KEY=VALUE]    # restarts the app with string extras; a missing id names close installed ones
phone app push seed.json <id> [files/seed.json]  # into a debug build's data dir, via run-as
```

`-t <device>` and `--focus X,Y` work on any verb; with `do` they go on `do`, not inside a step.

- A coordinate is one argument, `540,1200`, never `540 1200`.
- `key del` is backspace; `key back` leaves the screen. After `fill` the keyboard
  is already closed, so never send `key back` to dismiss it.
- On a simulator `fill` taps and types without clearing: fill empty fields only.
- A partial name works only when its whole words belong to one label; the act
  line ends in `(partial)`. Otherwise the refusal lists the `@index` to use.
- Never `timeout` or wrap `app logs`, and never call raw `logcat`, `wm size`
  or `settings put` by hand: `app logs` and `display` do it under the lease.
  The exception is a dead process; see "When the app dies".
- `app open` takes a url. An app id goes to `app launch <id>`. Nothing opens
  `data:` urls: serve the page over http and `phone device reverse <port>`.
- `down` takes no device name. One device: `phone release -t <name>`, or
  `phone device shutdown <name>` to stop it.

## Keep reads cheap

- `shot` without `-o` goes to the clipboard, which you cannot read: always pass
  `-o <file>` and open that file.
- `snapshot` is text and usually answers the question. A full `shot` costs about
  1500 tokens; `--crop` one element, or `--scale 0.3 --jpeg 60`, costs a fraction.
- An `@index` whose element moved is followed only when exactly one element
  on screen has its name and id (`(re-found)`); otherwise it is refused, so
  take a new snapshot after the screen changes rather than guessing. Rows an act printed keep the
  numbers it gave them, alongside the last snapshot's.
- Rows shown as `<View>` or `<EditText>` have no name. Use their `@index`.
- A trailing `…` or `(+N lines)` on a row is output being trimmed, not part
  of the name. Tap that row by its `@index`.
- A label inside a row that already reads it is not listed (the gaps in the
  `@` numbers), and a nameless pressable around one label is listed by it. Tap
  that name: it outlives the screen change that makes an `@index` stale.
- Tap by name or `@index`. When only a coordinate works, take it from the
  labels `shot --grid` draws: the image you see is scaled, so a position
  estimated off it misses.
- `unchanged` means no row moved within 3s: the act hit nothing, or its result
  is slow (network, low memory). Never repeat the act on that alone; `wait`
  for the result or check with `shot --grid`.
- `wait` passes at once when its target is already on screen, and says so;
  in a `do` right after an act it first gives a new match 2s to come up.
  Wait for something the action creates, not for something already there.
- `wait` gives up after 5s on a crash or ANR dialog, a redbox or a dev-client
  load error, and prints that screen.

## When the app dies

`app logs` reads only a running process: after a crash it prints nothing. The
stack trace and the death reason live in logcat's crash and events buffers,
which `app logs` does not read. This is the one raw logcat call to make, under
the lease:

```
phone run -- adb logcat -d -b crash -t 200 | grep -A40 <app-id>
phone run -- adb logcat -d -b events -t 400 | grep -E "am_crash|am_anr|am_kill|killinfo" | grep <app-id>
```

Both buffers hold every app's entries; filter by the app id.

- `am_crash` with a stack in the crash buffer is the app's own exception.
- `am_anr` is a frozen main thread, not a crash.
- `killinfo` (lmkd), or `am_kill` whose reason names low memory, is the
  system reclaiming memory. On an emulator with a tight RAM budget, rule this
  out before reporting a crash.
- `am_proc_died` follows every death, including the force-stop that
  `app launch` does first; alone it proves nothing.

On a simulator, crash reports land in the host's
`~/Library/Logs/DiagnosticReports/` on the Mac that runs it.

## Testing offline

`device net off` cuts wifi and data. A port forwarded with `device reverse`
rides adb, not the radios, so an app that talks to `localhost:<port>` stays
online. A test of lost connectivity must cut the path the app actually uses:
`phone device reverse --clear` (put it back with `phone device reverse <port>`
afterwards). Stopping the server or tunnel behind it also works, but cuts
every device that shares it. A simulator shares its host's network, so `net`
does nothing there and only stopping what it reaches takes it offline.

## What phone does not cover

- iOS taps and bounds are in points and screenshots in pixels. A coordinate read
  off an image is divided by the `scale` from `phone size`. `--crop` already
  converts.
- In split screen, a snapshot shows both halves but keys go to the focused
  one. `--focus X,Y` presses a point first. A coordinate `tap` always goes where it points.
- Creating a new AVD or simulator: `avdmanager` or `xcrun simctl create` on its
  host, by hand. `device boot` only starts one that exists.
- Folding a foldable:
  `phone run -- adb shell cmd device_state state 0|2` (closed or open), then
  always `phone run -- adb shell cmd device_state state reset`.
- A physical iPhone can only be screenshotted and have its logs read.
