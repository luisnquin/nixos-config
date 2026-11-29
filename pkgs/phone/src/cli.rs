use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(
    name = "phone",
    about = "drive the handsets, emulators and iPhone on this desk",
    long_about = "Run without a command to open the device browser.",
    after_help = OVERVIEW,
    version
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Device to act on; also read from PHONE_TARGET. The commands that take it
    /// positionally accept either.
    #[arg(short, long, global = true)]
    pub target: Option<String>,

    /// Press X,Y before reading or acting, to pull focus to the app meant
    /// (split screen: the dump and every key follow whichever window has it)
    #[arg(long, global = true, value_parser = parse_point)]
    pub focus: Option<(i32, i32)>,

    #[arg(long, global = true, help = "Take the device even when another agent holds it; logged with its holder")]
    pub take: bool,

    #[arg(long, global = true, help = "What this agent holds the device for; shown to any agent its hold turns away. Also read from PHONE_WHY")]
    pub why: Option<String>,

    /// Android display to read and act on; without it, a monitor in desktop
    /// mode while it is awake, else the handset's own panel
    #[arg(long, global = true, value_enum)]
    pub screen: Option<Screen>,
}

/// Shown under `--help`. An agent that arrives here with no other
/// documentation has to be able to get from it to a working command, so it
/// describes the loop the verbs are meant to be used in rather than listing
/// them again.
const OVERVIEW: &str = r#"How this is meant to be used

  In a project with a phone.toml, one command puts everything where that file
  says it should be: devices booted, ports forwarded, a build no older than the
  sources installed, the app in front.

    phone up                 # start here; safe to repeat, and cheap when nothing moved
    phone status             # what drifted; exits non-zero when anything has

  Then drive it. A screen cannot be acted on until it has been read, so the loop
  is: read what is on it, press something by the name you just read, wait for the
  result, read again.

    phone snapshot           # read: every element on screen, by name
    phone tap "Log in"       # act: by a name that came from the snapshot
    phone wait Dashboard     # let the screen catch up before reading again
    phone shot --crop @2     # look, for anything text cannot describe

  Steps known in advance belong in one `do`, which runs them against one device:

    phone do "tap 'Log in'" "wait Dashboard" "shot --settle --crop Dashboard"

The commands

  project  up down release ask lock unlock grant run status
  screen   snapshot shot size tap press swipe pinch rotate type fill key wait do
  device   list connect disconnect pair pin use forget boot clone delete shutdown reverse net
  app      install launch stop open logs notifications info version push
  host     list enable disable budget
  panel    display
  this     mirror stream record doctor daemon hook

What to know before scripting it

  Reading the screen costs tokens: a full frame is roughly 1500, while a
  --crop of one control, or --scale 0.3 --jpeg 60 of the whole thing, is a
  fraction of that. `snapshot` is text and usually answers the question anyway.

  What costs more than any single read is reading twice to find out whether the
  first act landed. `wait <name>` and `shot --settle` are the answer to that:
  both return once the screen has caught up, so the next read is the only read.

  A host short of memory takes taps and never acts on them. `phone status` and
  `phone device list` end with each host's memory and what may be booted there;
  follow that line rather than guessing. A boot it has no room for is refused
  with exit status 3, which means "not now", not "broken"; so is a
  device held by another project, or under another session id.

Naming things

  -t <name> targets one command and PHONE_TARGET a whole shell. With neither,
  each command allocates: the device this agent already holds, else the one it
  last held if still free, else a free running device, preferring one that is
  warm or has the app. `phone device use` only ranks that choice. A name matches
  on text, model, host or alias, and an ambiguous one is refused with the
  candidates listed rather than guessed at. Pass nothing unless a device matters.
  Export PHONE_TARGET in the running shell only, never in a shell rc file: it
  would outlive the task and retarget every later session.

  @index names a row of the last snapshot printed for that device. It is found
  again by what was on that row, and refused once the element has moved or gone,
  so a stale index fails rather than pressing whatever took its place.

  A snapshot row printed as <View> or <EditText> has no name of its own — that
  is its class, shown in angle brackets because nothing will match on it. Reach
  those by the @index beside them.

Every verb carries its own examples: phone help <verb>."#;

/// How far a directional swipe travels when nothing says otherwise. Named so
/// that dispatch can tell "the default" from a figure the caller chose.
pub const DEFAULT_AMOUNT: f64 = 0.6;

#[derive(Subcommand)]
pub enum Command {
    // the project: everything phone.toml declares, brought to where it says
    /// Bring this project's devices to the state phone.toml declares
    #[command(after_help = r#"Examples:
  phone up
  phone up --profile e2e
  phone up --rebuild
  phone up --take
  phone up -t rose/emu
  phone up --timeout 5m

Reads the nearest phone.toml, works out what is missing, and does only that:
boots what is off, attaches to it, forwards the ports it declares, writes the
settings it declares, builds when the sources have moved, and starts the app.

Safe to repeat, and that is the point. A second run against a converged project
opens the app and stops — it does not rebuild. A build happens when the project's
own freshness command prints something different from last time, or when the app
is not on the device at all, which is what makes a wiped emulator rebuild without
being told to. `--rebuild` forces it when the check is right and the answer is
still wrong.

When phone.toml names a host, each step runs there over ssh, next to the tree
and the toolchain, and its devices are driven from here. What it remembers
having built stays there too, so a second machine converging the same project
does not rebuild what the first one already did.
`phone status` says what is not there yet without changing any of it.

phone.toml names no device. Its `[android]` and `[ios]` sections describe what
any device of that platform should look like, and `up` allocates one device per
platform the project builds for: the one this agent holds, else its last one if
free, else a free running device, else a free one that is off (booted), else a
clone where the host allows it, else one marked `pick = "last"`, else a refusal
naming the holders. `-t` pins the device instead, or keeps the choice to a host
(`-t rose`) or one kind on it (`-t rose/emu`, `-t rose/sim`), and `$PHONE_ID` in a
build command is whichever device was allocated. `--profile` narrows a run to the
platforms a named profile lists.

A device is held by the agent that last used it, until it lets go with `phone
release`, `phone down`, exits, or leaves it idle past its ttl. Another agent's
`up` on that device is refused and names the holder: a second launch would put
its app in front of the first's, and every snapshot the first agent took from
then on would describe the wrong screen without anything saying so. `--take`
overrides it, and is logged. `phone device list` names the holder of every
device, so a hold can be read before it is what a refusal is about. Every device
verb, reads included, takes the same lease; only `stream` and `mirror` pass it.

Devices on different platforms converge at once rather than in turn, so an iPhone
does not wait out an android build. Two devices that would run the same build take
turns, since they would run it in the same directory. While more than one is going
each line of output says which device it came from.

A device that has to be booted is weighed against its host's memory first, as
`phone device boot` does, and `--over-budget` is how past it."#)]
    Up {
        #[arg(long, help = "Only the platforms this profile names")]
        profile: Option<String>,

        /// Run the build steps whatever the freshness checks say
        #[arg(long)]
        rebuild: bool,

        #[arg(long, help = "Boot what is off even where its host has no room for it")]
        over_budget: bool,

        /// Give up on a device that is still not usable by then
        #[arg(long, default_value = "180s", value_parser = parse_duration)]
        timeout: Duration,
    },
    /// Stop what `up` started, leaving handsets alone
    #[command(after_help = r#"Examples:
  phone down

Stops the bundler, drops the forwards and shuts down the emulators and
simulators this agent holds for the project, then releases them. A handset is
left running, only released: it was on before `up` ran and `up` did not turn it
on. Devices other agents hold are not touched. To stop one device and nothing
else, name it: `phone device shutdown NAME`.

What is installed on a device stays installed, so the next `up` boots it and
goes straight to the app."#)]
    Down,

    #[command(about = "Hand back the device this agent holds, so another agent can take it", after_help = r#"Examples:
  phone release -t pixel_7
  phone release

Every device verb takes a lease on the device it reaches and renews it while it
is used; a lease left idle past its ttl, or whose agent has exited, lapses on its
own. This frees one now. Handing a device to a subagent is a `phone release -t X`
here, then any verb there. Without -t, every lease this agent holds is freed."#)]
    Release {
        #[arg(id = "device")]
        target: Option<String>,
    },

    #[command(about = "Ask the agent holding a device to move to another one", after_help = r#"Examples:
  phone ask -t pavlov "need a real camera for the scan flow"
  phone up --why "banner screenshot for the ticket"

A refusal names the holder and, when it gave one with --why, what it holds the
device for. This leaves the holder a note on its lease; it is printed on the
holder's next phone verb with the command that hands the device over. Nothing
waits for the answer: retry the device later, or take one of the free devices
the refusal lists in the meantime. A second ask from the same agent replaces
its first."#)]
    Ask {
        #[arg(help = "What you need the device for, in a line the holder can act on")]
        text: String,
    },

    #[command(about = "Keep every agent off a device until you unlock it", after_help = r#"Examples:
  phone lock -t pixel_7
  phone unlock -t pixel_7

Human shells only: refused under Claude, Codex or PHONE_AGENT. A lock has no ttl
and `--take` does not lift it. Any agent verb on a locked device is refused and
raises a desktop notification on the machine the agent runs on."#)]
    Lock {
        #[arg(id = "device")]
        target: Option<String>,
    },

    #[command(about = "Lift `phone lock`")]
    Unlock {
        #[arg(id = "device")]
        target: Option<String>,
    },

    #[command(about = "Say whether an agent may use a device that needs your consent", after_help = r#"Examples:
  phone grant faraday allow
  phone grant faraday allow --for 15m
  phone grant faraday refuse --agent codex:thread-b
  phone grant faraday stop
  phone grant --waybar

Human shells only. A device needs consent when its config says `consent = true`,
which it does by default when it is physical. An agent reaching such a device
with no grant raises a desktop prompt and waits up to a minute for it. Without
--agent a verdict goes to the agent holding the device, else the one waiting on
its prompt. `stop` drops the grant and that agent's lease, so its next verb asks
again; `ask` only drops the grant. Changes are logged to grants.jsonl in the
state directory."#)]
    Grant {
        #[arg(id = "device")]
        target: Option<String>,

        #[arg(value_enum)]
        verdict: Option<Verdict>,

        #[arg(long, help = "The agent id to rule on, instead of the device's holder")]
        agent: Option<String>,

        #[arg(long = "for", value_parser = parse_duration, help = "With allow: only for this long")]
        window: Option<Duration>,

        #[arg(long, conflicts_with = "waybar", help = "Every consent device and its state, as JSON")]
        json: bool,

        #[arg(long, help = "The same, as one line for a waybar custom module")]
        waybar: bool,
    },

    #[command(about = "Run a command against the device this agent holds, with plain adb pointed at it", after_help = r#"Examples:
  phone run -- adb shell getprop ro.product.model
  phone run -t pixel_7-api36 -- just seed
  phone run -- flutter test integration_test

The device is leased for as long as the command runs. The command gets
ANDROID_SERIAL, and for a device on another host ADB_SERVER_SOCKET and
ANDROID_ADB_SERVER_PORT aimed at its forwarded adb server, so a script written
for plain adb drives it unchanged. Exits with the command's status. Android only."#)]
    Run {
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true, value_name = "COMMAND")]
        command: Vec<String>,
    },
    /// Say what this project declares and what is actually there
    #[command(after_help = r#"Examples:
  phone status
  phone status --json
  phone status --profile e2e
  phone status -t pixel_7-api36   # that device and the project steps alone

Reads and changes nothing. Exits 0 when everything declared is where it was
declared to be and non-zero when anything has drifted, which is what lets a test
script gate on one command: `phone status || phone up`. Exit 2 is drift on the
device commands here drive (-t, PHONE_TARGET, else the one this agent holds) or
on a step; exit 4 means that device is in place and only another platform's is not.

A `!` in the first column marks the rows that differ, and a running device no
agent holds is listed under them.

Under those, each host the project's devices run on gets a memory line — what
it has, what its running devices commit and who holds them — and what may be
booted there, with a warning for any declared emulator deep in its own swap.
Neither counts as drift."#)]
    Status {
        #[arg(long, help = "Only the platforms this profile names")]
        profile: Option<String>,

        /// Emit JSON instead of a table
        #[arg(long)]
        json: bool,
    },

    // the screen: read it, then act on what the reading named
    /// List what is on screen, as elements that can be named
    #[command(after_help = r#"Examples:
  phone snapshot
  phone snapshot --json
  phone --focus 297,1971 snapshot  # pull focus first, in split screen

The cheapest way to see a screen, and the one that gives names to press. Empty
on anything drawn rather than laid out — a game, a canvas, a video — and there
`shot` plus a coordinate is the only way through.

On Android two lines come first: the field holding focus and what is in it, and
whether the keyboard is up and where. The keyboard is not part of the app's
window and never appears as rows, so a row it is drawn over is marked
`under keyboard` instead; a tap there would land on a key.

A label drawn inside a row that already reads it out is folded into that row,
which leaves gaps in the numbers, and a nameless pressable around a single
label is listed by that label. Folded rows still answer to their name and
`@index`; `--json` lists them all, each with the row it went `within`.

A screen that animates without end cannot be read at all: uiautomator waits for
it to go idle first. That is refused with the reason rather than retried."#)]
    #[command(alias = "dump", alias = "ui", alias = "snap")]
    Snapshot {
        #[arg(id = "device")]
        target: Option<String>,

        /// Emit JSON instead of a table
        #[arg(long)]
        json: bool,
    },
    /// Screenshot the screen, or one control out of it
    #[command(after_help = r#"Examples:
  phone shot                         # PNG to the clipboard
  phone shot -o /tmp/s.png           # to a file; "-" writes the image to stdout
  phone shot --crop "Log in"         # just that control, padded
  phone shot --crop "Log in" --expand 1  # the row or card it sits in
  phone shot --crop @12 --pad 40     # the element snapshot numbered 12
  phone shot --crop 0,2000,1080,300  # an explicit X,Y,W,H rectangle
  phone shot --scale 0.3 --jpeg 60   # the whole screen for a fraction of the bytes
  phone shot --settle                # let the screen stop changing first
  phone do "tap Save" "shot --settle --crop Saved"  # act and look in one call

A full frame costs roughly 1500 tokens to read, and most looks are aimed at one
control. Crop it, or scale it down, or use `snapshot` instead when the answer is
text.

`--crop <name>` finds the element carrying that name, which for a card is its
label rather than the card. `--expand 1` widens to the box around it, `--expand
2` to the box around that; use it when what you want to see is the control and
its state rather than the words on it.

`--settle` takes frames until two in a row match. Inside a `do`, straight after
a step that acts, it also waits for the screen to move off the frame from before
that step, so an act that has not landed yet is not mistaken for a still screen.
When nothing moves within 3s it hands over what is there and says so."#)]
    Shot {
        #[arg(id = "device")]
        target: Option<String>,

        /// Write to FILE instead of the clipboard; "-" writes the image to stdout
        #[arg(short, long)]
        out: Option<String>,

        /// Keep only part of the frame: an element by text, @index or X,Y,W,H
        #[arg(long)]
        crop: Option<String>,

        /// Crop to the Nth box around --crop instead: its row, card or dialog
        #[arg(long, requires = "crop", value_parser = clap::value_parser!(u8).range(1..=8))]
        expand: Option<u8>,

        /// Room to leave around a cropped element, in the coordinate space
        #[arg(long, default_value_t = 24)]
        pad: i32,

        /// Resize by this factor, 1.0 being the panel's own resolution
        #[arg(long, value_parser = parse_scale)]
        scale: Option<f64>,

        /// Encode as JPEG at this quality rather than PNG
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=100))]
        jpeg: Option<u8>,

        /// Capture until the screen stops changing
        #[arg(long)]
        settle: bool,

        #[arg(long, help = "Draw lines labelled in the coordinates tap takes")]
        grid: bool,
    },
    /// The panel, in the space taps and element bounds use
    #[command(after_help = r#"Examples:
  phone size  # on Android -> 1080x2400 pixels
  phone size  # on a simulator -> 402x874 points (1206x2622 pixels, scale 3)
  phone size --json

Android works in pixels throughout. A simulator reports bounds and takes taps in
points while screenshotting at 2x or 3x, so a coordinate measured by eye off an
iOS screenshot has to be divided by `scale` before it can be tapped."#)]
    Size {
        #[arg(id = "device")]
        target: Option<String>,

        /// Emit JSON instead of a line
        #[arg(long)]
        json: bool,
    },
    /// Press an element, named by its text, description, @index or X,Y
    #[command(after_help = r#"Examples:
  phone tap "Log in"  # by text, content description or resource id
  phone tap @62       # by the index `snapshot` printed
  phone tap 540,1200  # by coordinate, where there are no elements to name
  phone tap Map --double         # two taps 100ms apart, as one gesture
  phone tap Map --fingers 2      # fingers side by side around the point
  phone do "tap 'Log in'" "wait Inbox" "shot --crop Inbox"  # several steps, one call

An ambiguous name is refused with the candidates listed as @index rather than
guessed at, except when every match sits inside one pressable match — a button
and its own label — where the button is pressed. An @index is the row of the
last snapshot or refusal shown for this device, found again by what was on it;
if that element has moved or gone the tap is refused.

An element the keyboard is drawn over is refused too, since the keyboard would
take the tap: close it with `phone key hide_keyboard`, or pass --force.

Then it waits for the screen to settle, up to 6s, says how long on its own line
(`tapped Login at 540,1200, settled in 840ms`), and prints what changed: the rows that
came, each with an @index a later tap takes, and the ones that went; or
`unchanged` when nothing moved within 3s. press, swipe, pinch, rotate, type,
fill and key do the same.

--double is one injected gesture, not two taps, so the app reads a double tap
rather than two single ones. A simulator takes at most two --fingers."#)]
    Tap {
        what: String,

        #[arg(long, help = "Tap twice in one gesture, as a double tap is read")]
        double: bool,

        #[arg(
            long,
            default_value_t = 1,
            value_parser = clap::value_parser!(u8).range(1..=5),
            help = "How many fingers touch at once, side by side"
        )]
        fingers: u8,

        #[arg(long, help = "Press a named element even where the keyboard covers it")]
        force: bool,
    },
    /// Hold an element down, named as `tap` names one
    #[command(after_help = r#"Examples:
  phone press Settings  # held for 800ms
  phone press @12 --hold 2s
  phone press 540,1200 --hold 1s

A hold is what opens a context menu, starts an icon rearrange or selects text. A
tap on the same element does something else entirely."#)]
    Press {
        what: String,

        /// How long to keep the touch down, with its unit: 800ms, 2s
        #[arg(long, default_value = "800ms", value_parser = parse_gesture_time)]
        hold: Duration,

        #[arg(long, help = "Press a named element even where the keyboard covers it")]
        force: bool,
    },
    /// Drag between two points, or scroll the screen a direction
    #[command(after_help = r#"Examples:
  phone swipe up                     # scrolls a list down: the content follows the finger
  phone swipe down --amount 0.3      # across less of the panel
  phone swipe left --duration 800ms  # slow enough to drag rather than fling
  phone swipe 540,1800 540,700       # between two points
  phone swipe Photos Trash           # or between two elements
  phone swipe 980,200 540,1200 --hold 1500ms  # long-press, then drag
  phone swipe up --fingers 3         # three fingers abreast, across the motion

--amount is a fraction of the panel and belongs to a directional swipe only. A
directional swipe stays clear of the edges, because a drag begun at the very
edge is a system gesture and never reaches the app.

--hold keeps the touch still at the start before it moves, which is what a
floating bubble, a reorderable row or a home screen icon waits for. Android only;
the drag then takes at least --duration rather than exactly that.

--fingers lines the fingers up across the direction of travel, and the points
given are where the middle of that line starts and ends. A simulator takes at
most two; --hold drags one finger only.

Scrolling to something:
  phone swipe up --until "About phone"       # swipe, read, repeat until it is in view
  phone swipe left --until "Card 9" --max 8
  phone swipe 900,640 200,640 --until "Card 9"  # a carousel off the middle line
  phone tap @14                              # the row it printed

--until repeats the swipe, reading the screen after each one, and stops once
the element is wholly in view: clear of the list's edges, the system bars and
the keyboard. A last short, slow drag brings it there when a swipe left it
half off. It prints the element's row with an @index, or fails when the list
stops moving or after --max swipes, naming what is on screen instead. Each
swipe crosses 0.4 of the panel over 500ms unless --amount or --duration say
otherwise, so a target is not flung past between two reads.

Edge gestures, which belong to the system rather than the app:
  phone swipe --edge left    # back: Android's predictive back, iOS's in-app back
  phone swipe --edge right   # back on Android
  phone swipe --edge bottom  # home with gesture navigation, iOS included;
                             # with --duration 1s, the app switcher
  phone swipe --edge top     # Android's notification shade, iOS's Notification Center

--edge starts on the panel's outermost pixel and drags inward over --amount of
it. A simulator never hands a bottom-edge touch to the home indicator, so there
--edge bottom is the home button and `phone key app-switcher` the switcher.
On a simulator, `phone key back` is the left one; on Android `key back`
sends the key instead, which skips the predictive-back animation and the app's
handling of the gesture."#)]
    Swipe {
        /// X,Y, an element, or a direction (up, down, left, right)
        #[arg(required_unless_present = "edge")]
        from: Option<String>,

        /// X,Y or an element; left out when the first is a direction
        to: Option<String>,

        /// How long the drag takes, with its unit: 300ms, 1s
        #[arg(long, default_value = "300ms", value_parser = parse_gesture_time)]
        duration: Duration,

        #[arg(
            long,
            value_parser = parse_gesture_time,
            help = "How long to hold still before moving, with its unit: 1500ms, 2s"
        )]
        hold: Option<Duration>,

        /// How much of the panel a directional swipe crosses
        #[arg(long, default_value_t = DEFAULT_AMOUNT)]
        amount: f64,

        #[arg(
            long,
            default_value_t = 1,
            value_parser = clap::value_parser!(u8).range(1..=5),
            help = "How many fingers drag at once, abreast"
        )]
        fingers: u8,

        #[arg(
            long,
            help = "Start or end on a named element even where the keyboard covers it"
        )]
        force: bool,

        #[arg(
            long,
            value_enum,
            conflicts_with_all = ["from", "to", "hold", "until", "fingers"],
            help = "Drag in from this edge of the panel: a system gesture"
        )]
        edge: Option<Edge>,

        #[arg(
            long,
            value_name = "NAME",
            conflicts_with_all = ["hold", "fingers"],
            help = "Repeat the swipe until this element is wholly on screen"
        )]
        until: Option<String>,

        #[arg(
            long,
            default_value_t = 20,
            requires = "until",
            help = "How many swipes --until takes before it gives up"
        )]
        max: usize,
    },
    #[command(about = "Two fingers spreading or closing on an element or a point", after_help = r#"Examples:
  phone pinch Map 2          # spread the fingers: zoom in
  phone pinch Map 0.5        # close them: zoom out
  phone pinch @7 3 --duration 800ms
  phone pinch 540,1200 2 --angle 90  # vertically, around a point

The factor is how much farther apart the fingers end than they start. They
straddle the exact centre asked for, which never moves. The wider of the two
spans fills the element, or a quarter of the panel's short side for a point,
and shrinks to keep both fingers on the panel; the narrower one never comes
closer than a fingertip, so a large factor has a smaller effect than it says. A
point too close to the edge for two fingers is refused. The line printed gives
the spans used.

--angle turns the line the fingers move along, in degrees: 0 is horizontal, 90
vertical."#)]
    Pinch {
        #[arg(help = "An element, @index or X,Y to pinch around")]
        what: String,

        #[arg(help = "Above 1 spreads the fingers, below 1 closes them")]
        factor: f64,

        #[arg(
            long,
            default_value = "400ms",
            value_parser = parse_gesture_time,
            help = "How long the pinch takes, with its unit: 400ms, 1s"
        )]
        duration: Duration,

        #[arg(
            long,
            default_value_t = 0.0,
            allow_negative_numbers = true,
            help = "The line the fingers move along, in degrees"
        )]
        angle: f64,

        #[arg(long, help = "Pinch a named element even where the keyboard covers it")]
        force: bool,
    },
    #[command(about = "Two fingers turning around an element or a point", after_help = r#"Examples:
  phone rotate Map 45        # an eighth of a turn, clockwise
  phone rotate Map -90       # negative turns anticlockwise
  phone rotate 540,1200 180 --duration 1s

The fingers start level, either side of the exact centre asked for, as far
apart as the element allows (or a quarter of the panel's short side, for a
point) while the whole circle stays on the panel, and walk the circle between
them, so they never cross. A point too close to the edge for two fingers is
refused."#)]
    Rotate {
        #[arg(help = "An element, @index or X,Y to turn around")]
        what: String,

        #[arg(
            allow_negative_numbers = true,
            help = "Degrees to turn: positive is clockwise on screen, negative anticlockwise"
        )]
        degrees: f64,

        #[arg(
            long,
            default_value = "600ms",
            value_parser = parse_gesture_time,
            help = "How long the turn takes, with its unit: 600ms, 1s"
        )]
        duration: Duration,

        #[arg(long, help = "Turn on a named element even where the keyboard covers it")]
        force: bool,
    },
    /// Type into whatever holds focus
    #[command(after_help = r#"Examples:
  phone tap "Search"
  phone type "rust lang"
  phone key enter

Goes to whatever holds focus, so tap the field first — or use `fill`, which
does that and checks the result. Printable ASCII only, and anything else is
refused outright: the device drops what it cannot spell and still reports
success."#)]
    Type { text: String },
    #[command(about = "Put exactly this text in a field: focus it, clear it, type, read it back")]
    #[command(after_help = r#"Examples:
  phone fill "Search settings" wifi
  phone fill @4 "ana@example.com"
  phone fill email ""  # empty it

Taps the field unless it already holds focus, and fails if nothing takes focus.
What was there is cleared, the text typed, and the screen read again: a field
that does not then say exactly that — an autocorrect, a mask, a length limit, a
keystroke that went to the wrong window — fails and shows what it says instead.
A password field cannot be read back, so there the check is skipped.

Once the field reads right, the keyboard is closed if it is up, as `key
hide_keyboard` closes it; no `key back` is needed after, and one could leave the
screen. A fill that fails leaves it up. In `do`, a fill followed by another
fill or a `key` step keeps it up for that step.

Android only, and printable ASCII only, as with `type`."#)]
    Fill {
        #[arg(help = "The field, named as `tap` names one")]
        what: String,

        text: String,

        #[arg(long, help = "Tap the field even where the keyboard covers it")]
        force: bool,

        #[arg(long, help = "Leave the keyboard up after the field is filled")]
        keep_keyboard: bool,
    },
    /// Send a key, by keycode name (back, home, enter, tab…)
    #[command(after_help = r#"Examples:
  phone key enter
  phone key home
  phone key app_switch
  phone key hide_keyboard  # closes the keyboard if it is up, and nothing else
  phone keyboard hide      # the same
  phone key back  # on Android this navigates, and can leave a form losing it

With the keyboard up, `back` closes the keyboard rather than navigating, and
returns once it is gone. `hide_keyboard` is that and only that: with the keyboard
already down it sends nothing, where `back` would leave the screen.

A simulator has no back button, so there `back` is a drag in from the left
edge, the gesture iOS goes back with; any other key it refuses is listed with
the ones it does take, and hiding the keyboard is not one."#)]
    #[command(alias = "keyboard")]
    Key { name: String },
    /// Block until an element appears, or stop waiting and fail
    #[command(after_help = r#"Examples:
  phone wait Dashboard
  phone wait --gone "Loading..." --timeout 10s

Exits 0 the moment the answer is yes and non-zero if it never is, which is both
quicker and more honest than a sleep: a screenshot taken straight after a tap
returns the frame that was already up. Takes a name, not an @index."#)]
    Wait {
        what: String,

        /// Wait for it to leave the screen instead
        #[arg(long)]
        gone: bool,

        #[arg(long, default_value = "15s", value_parser = parse_duration)]
        timeout: Duration,
    },
    /// Run several screen verbs against one device, surveying once
    #[command(after_help = r#"Examples:
  phone do "fill Email ana@example.com" "tap 'Log in'"
  phone do "tap 'Log in'" "wait Inbox" "shot --settle --crop Inbox"
  phone do -t pixel_7-api36 "swipe up --amount 0.5" "snapshot"

Every invocation of `phone` surveys the hosts before it acts. `do` pays that
once and runs each step against the same device, in one process.

Each step is a whole command, quoted, and takes the flags it takes on its own.
Steps run in order and stop at the first failure, which is reported with its
number. Only verbs that read or press a screen can be sequenced, and -t/--focus
belong on `do` rather than on a step. Every step that acts waits for the screen
to settle before the next one runs, so no `sleep` is needed between them. Only
a last step that acts prints what it changed, as `tap` does."#)]
    Do {
        /// Each a whole command, quoted: `phone do "tap Login" "wait Inbox"`
        #[arg(required = true)]
        steps: Vec<String>,
    },

    /// What exists, how to reach it, and whether it is up
    #[command(after_help = r#"Examples:
  phone device                    # same as `phone device list`
  phone device list --json
  phone device use pixel_7-api36
  phone device boot medium_phone

A bare `phone device` lists. Everything a device is or has — its transport, its
pairing, whether it is running — is under here."#)]
    #[command(alias = "devices", alias = "ls", alias = "list")]
    Device {
        #[command(subcommand)]
        action: Option<DeviceAction>,
    },
    /// Put an app on a device, start it, point it somewhere, watch it
    #[command(after_help = r#"Examples:
  phone app launch com.example.app
  phone app logs com.example.app

In a project with a phone.toml, `phone up` installs and starts the app already.
These are for the times that is not what is wanted: a one-off apk, a url, a log
stream."#)]
    App {
        #[command(subcommand)]
        action: AppAction,
    },
    /// Choose which ssh hosts to survey for devices
    #[command(after_help = r#"Examples:
  phone host              # what each host was found to offer
  phone host enable mac  # probe it, and survey it from then on
  phone host disable mac

Only enabled hosts are surveyed, so each one adds to what every command costs.
Enabling a host again re-probes what it can drive."#)]
    Host {
        #[command(subcommand)]
        action: Option<HostAction>,
    },

    #[command(about = "Read or override an android device's screen size, density and font scale", after_help = r#"Examples:
  phone display
  phone display --size 720x1600 --density 320
  phone display --font-scale 1.3
  phone display --reset

Bare, it prints the size, density and font scale, marking each one something
has overridden. With flags it applies them, any of the three at once.

An override outlives the agent that set it, so phone keeps a record of it in
the device's lease ledger and undoes it: on `phone release` (with or without
-t), and when another agent next takes the device after the lease lapsed or
under `--take`. `--reset` undoes it now. Android only."#)]
    Display {
        #[arg(long, value_parser = parse_display_size, help = "Screen size in pixels, WIDTHxHEIGHT")]
        size: Option<(u32, u32)>,

        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=2000), help = "Density in dpi")]
        density: Option<u32>,

        #[arg(long, value_parser = parse_font_scale, help = "Font scale, 1.0 being stock")]
        font_scale: Option<f64>,

        #[arg(long, conflicts_with_all = ["size", "density", "font_scale"], help = "Undo every override")]
        reset: bool,
    },

    // this machine, and the two verbs that want a person watching
    /// Watch the screen live in a window on this machine
    #[command(after_help = r#"Examples:
  phone mirror

Opens a window on this machine, so it needs a display and is for a person
watching rather than for a script. To see a screen without one, use `snapshot`
or `shot`.

Android goes through scrcpy, which returns at once and takes input too. A
Simulator plays in ffplay, view only, until the window is closed. A physical
iPhone has no screen this machine can read."#)]
    Mirror {
        #[arg(id = "device")]
        target: Option<String>,
    },
    #[command(
        about = "Print the screen as a live run of small raw RGB frames",
        after_help = r#"Examples:
  phone stream --size 40x90 --base64
  phone stream --size 108x240
  phone stream --size 432x960 --shm emu

Each frame is WIDTH*HEIGHT*3 bytes of rgb24, or that as one base64 line with
`--base64`, or a shared-memory object with `--shm`. Frames arrive only when the picture changes, so an idle screen
prints nothing. It runs until the reader goes away.

Android devices and iOS Simulators, local or on an ssh host; not a physical
iPhone."#)]
    Stream {
        #[arg(id = "device")]
        target: Option<String>,

        #[arg(
            long,
            help = "Frame size in pixels, WIDTHxHEIGHT",
            default_value = "40x90",
            value_parser = parse_size
        )]
        size: crate::stream::Size,

        #[arg(long, help = "One base64 line per frame instead of raw bytes")]
        base64: bool,

        #[arg(
            long,
            help = "Write each frame to /dev/shm/phone.PID.NAME-N and print its name; the reader unlinks it, and the next --shm sweeps what a killed stream left",
            value_name = "NAME",
            conflicts_with = "base64",
            value_parser = parse_shm
        )]
        shm: Option<String>,
    },
    /// Record the screen, and pull stills out of the clip
    #[command(after_help = r#"Examples:
  phone record                       # 5s, clip path printed
  phone record --seconds 12
  phone record --frames 4            # the clip plus 4 evenly spaced stills
  phone record --frames changed      # a still wherever the picture moved
  phone record --frames 6 --scale 0.4 --jpeg 60
  phone record --frames 3 -o /tmp/login.mp4

A screenshot says what is on screen; it cannot say what happened on the way
there. An animation that lands wrong, a splash that never clears, a swipe that
scrolled the inner list — those look the same before and after.

The clip itself is unreadable to anything that reads text, so `--frames N` cuts
it into N stills spanning the whole clip, first frame to last. They take
`--scale` and `--jpeg` the way `shot` does, and every path is printed.

Even spacing is the wrong sampling for a route change, which is short and
bunched: a tap whose animation is over in half a second gets one still of the
old screen and three of the settled new one. `--frames changed` picks the
moments the picture actually moved instead, still anchored by the first and
last frame, and says how big the gaps between them are.

A still that cannot be taken is reported and skipped; the clip and the rest of
the stills are still written, and the run only fails if none of them landed.

Without `-o` the clip lands under the state directory and its path is printed.
Android and simulators; up to 180 seconds."#)]
    Record {
        #[arg(id = "device", value_parser = not_a_length)]
        target: Option<String>,

        /// How long to record for
        #[arg(short, long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=180))]
        seconds: u32,

        /// Also write stills: N evenly spaced, or `changed` for the moments the picture moved
        #[arg(long, value_parser = parse_frames)]
        frames: Option<crate::record::Frames>,

        /// Write the clip here instead of under the state directory
        #[arg(short, long)]
        out: Option<PathBuf>,

        /// Resize the stills, 1.0 being the panel's own resolution
        #[arg(long, requires = "frames", value_parser = parse_scale)]
        scale: Option<f64>,

        /// Encode the stills as JPEG at this quality rather than PNG
        #[arg(long, requires = "frames", value_parser = clap::value_parser!(u8).range(1..=100))]
        jpeg: Option<u8>,
    },
    /// Check the tools and daemons this depends on, and the project's phone.toml
    #[command(after_help = r#"Examples:
  phone doctor

Reports what is missing rather than what is wrong with a device: adb, the
clipboard, the ssh hosts that answer and what each one still offers. Inside a
project it also reads phone.toml for settings known to break screen reads, such
as a transition_animation_scale pinned above 0; those are warnings, not
failures. Run it when a command fails in a way that looks like a tool is absent,
not when a device will not respond."#)]
    Doctor,
    /// Run one bounded cleanup pass on this host and exit
    #[command(after_help = "Normal phone commands automatically start cleanup in the background when tracked clones are old enough. One worker per host runs at most hourly, removes at most three devices, and exits after one pass. It has a two-minute runtime limit, a 32 MiB resident-memory budget checked every 100ms, and no idle loop. --keep preserves named devices; explicit device pools are also kept. --adopt records existing temporary devices once. --dry-run previews cleanup without changing device state.")]
    Daemon {
        #[arg(long, default_value = "168h", value_parser = parse_duration)]
        idle: Duration,
        #[arg(long, default_value = "1h", value_parser = parse_duration)]
        interval: Duration,
        #[arg(long)]
        keep: Vec<String>,
        #[arg(long)]
        adopt: Vec<String>,
        #[arg(long, hide = true)]
        once: bool,
        #[arg(long, default_value = "2m", value_parser = parse_duration)]
        timeout: Duration,
        #[arg(long, hide = true)]
        ensure: bool,
        #[arg(long, hide = true)]
        scheduled: bool,
        #[arg(long)]
        dry_run: bool,
    },

    /// Print one line pointing an agent at phone when a harness is about to run raw adb, emulator or simctl
    #[command(after_help = r#"Examples:
  phone hook --harness claude

Reads the payload a harness hands its pre-shell hook on stdin. The command always
runs: nothing is denied and no permission is granted. Exit status is 0 whatever
was sent."#)]
    Hook {
        #[arg(long, value_enum)]
        harness: crate::hook::Harness,
    },
    /// Print a shell completion script. Hidden: `default.nix` calls it in
    /// postInstall to generate the completion files, and nothing else does.
    #[command(hide = true)]
    Completions { shell: Shell },
}

#[derive(Subcommand)]
pub enum DeviceAction {
    /// List every reachable and remembered device
    #[command(after_help = r#"Examples:
  phone device list
  phone device list --json

The state column says what to do next: `attached` and `online` are ready to
drive, `off` exists but is not running and takes `boot`, `known` and `offline`
take `connect`."#)]
    List {
        /// Emit JSON instead of a table
        #[arg(long)]
        json: bool,
    },
    /// Bring up a transport to a device, trying history before discovery
    #[command(after_help = r#"Examples:
  phone device connect             # the most recent device
  phone device connect pixel-9
  phone device connect --no-sweep  # skip the port sweep when an address is remembered

Brings up a transport to a device that is already running. To start one that is
not, see `phone device boot`."#)]
    Connect {
        #[arg(id = "device")]
        target: Option<String>,

        /// Skip the tailnet port sweep
        #[arg(long)]
        no_sweep: bool,

        /// Ports to sweep, as START-END
        #[arg(long, value_parser = parse_range)]
        range: Option<RangeInclusive<u16>>,

        /// Concurrent probes during the sweep
        #[arg(long, default_value_t = 512)]
        concurrency: usize,
    },
    /// Drop a wireless transport
    #[command(after_help = r#"Examples:
  phone device disconnect        # the device in use
  phone device disconnect --all  # every wireless transport at once

Only drops the transport. The device keeps running, and `connect` brings it back
without a new pairing."#)]
    Disconnect {
        #[arg(id = "device")]
        target: Option<String>,

        /// Drop every wireless transport
        #[arg(long)]
        all: bool,
    },
    /// Pair with a device that is in wireless-debugging pairing mode
    #[command(after_help = r#"Examples:
  phone device pair 314159
  phone device pair 314159 --addr 192.168.1.40:37021

Needed once per handset, from Developer options > Wireless debugging > Pair
device with pairing code. The code and the port are both shown in that dialog
and both expire when it closes. Emulators and simulators never need this."#)]
    Pair {
        /// Six digit code from the pairing dialog
        code: String,

        /// host:port from the dialog; discovered over mDNS when omitted
        #[arg(long)]
        addr: Option<String>,
    },
    /// Restart adbd on a fixed port so later reconnects skip discovery
    #[command(after_help = r#"Examples:
  phone device pin              # port 5555 on the device in use
  phone device pin --port 5678

A paired handset picks a fresh port every time it reconnects, which is what
makes `connect` sweep for it. Pinning one costs a few seconds now and saves that
sweep on every later connect. Does not survive a reboot of the device."#)]
    Pin {
        #[arg(id = "device")]
        target: Option<String>,

        #[arg(long, default_value_t = 5555)]
        port: u16,
    },
    /// Set the device other commands target by default
    #[command(after_help = r#"Examples:
  phone device use pixel_7-api36  # every later command targets it
  phone device use                # settle on the default already in force

Ranks this device first when a command allocates one, as long as no agent holds
it. A -t or PHONE_TARGET on a single command still wins over it, and so does a
device this agent already holds."#)]
    Use {
        #[arg(id = "device")]
        target: Option<String>,
    },
    /// Drop a device from the registry
    #[command(after_help = r#"Examples:
  phone device forget galaxy-s26-plus

Removes what was remembered about it: its address, its alias, its pairing. It
reappears the next time it is discovered, so this is for a device that is gone
for good or one whose remembered address is wrong."#)]
    Forget {
        #[arg(id = "device")]
        target: String,
    },
    /// Start a simulator or emulator and wait until it can be driven
    #[command(after_help = r#"Examples:
  phone device boot "iPhone 17 Pro"  # a simulator, on whichever host has it
  phone device boot medium_phone     # an AVD, here or on a host
  phone device boot --timeout 5m remote-android

Returns only once the device can actually be driven, not when the process
starts: a simulator answers immediately and an emulator shows its window well
before its system is up, and a tap sent at either moment is lost. Booting one
that is already running says so and exits 0, so it is safe in front of a script.

`phone device list` lists what can be booted as `off`. Expect 20-30s. This
starts something already defined; creating an AVD or a simulator is still
`avdmanager` or `simctl create`.

Before booting, the host's memory is weighed: its RAM less a reserve, less what
each running device costs (`phone host budget`). A boot that does not fit, or
one onto a host whose kernel reports memory pressure, is refused with exit
status 3 and says what is running there, who holds it and what to do instead:
reuse an unheld device, or wait. A starved host takes taps and never acts on
them. `--over-budget` boots it anyway; ask before using it."#)]
    Boot {
        #[arg(id = "device")]
        target: Option<String>,

        #[arg(long, help = "Boot it even where its host has no room for it")]
        over_budget: bool,

        /// Give up if it is still not usable by then
        #[arg(long, default_value = "180s", value_parser = parse_duration)]
        timeout: Duration,
    },
    #[command(about = "Copy a simulator or emulator that is off into a new one", after_help = r#"Examples:
  phone device clone medium_phone medium_phone-2
  phone device clone "iPhone 17 Pro" "iPhone 17 Pro B"

The copy lands on the same host as the source and starts out `off`; `phone
device boot <new>` starts it. The source has to be shut down first, and a name
already taken on that host is refused.

A simulator is copied by `simctl clone`. An AVD is copied copy-on-write where
the disk allows it, so it costs little space until the two diverge, and without
its snapshots, which only load in the AVD they were taken in: the copy's first
boot is a cold one. AVD names take only letters, digits, '.', '_' and '-'."#)]
    Clone {
        #[arg(id = "device")]
        target: String,

        #[arg(value_name = "new", help = "Name for the copy")]
        new: String,
    },
    #[command(about = "Permanently remove a simulator or emulator that is off", after_help = r#"Examples:
  phone device delete medium_phone-2
  phone device delete "iPhone 17 Pro B" --yes

Removes the device and everything on it from its host, and drops it from the
registry. It has to be shut down first; handsets are refused.

A simulator goes through `simctl delete`. An AVD loses its directory and its
.ini in the AVD home, and nothing else. On a terminal it asks first; without
one, `--yes` is required."#)]
    Delete {
        #[arg(id = "device")]
        target: String,

        #[arg(long, short, help = "Delete without asking")]
        yes: bool,
    },
    /// Stop a running simulator or emulator
    #[command(after_help = r#"Examples:
  phone device shutdown medium_phone
  phone device shutdown "iPhone 17 Pro"

Stopping one that is not running is a no-op. Handsets cannot be stopped."#)]
    Shutdown {
        #[arg(id = "device")]
        target: Option<String>,
    },
    /// Point a port on the device at the same port on its host
    #[command(after_help = r#"Examples:
  phone device reverse 8081
  phone device reverse 8081:3000
  phone device reverse --list
  phone device reverse --clear

A dev server is reachable from a device only if the device has a port that
answers to it, and `localhost:8081` inside an emulator is the emulator, not the
machine the bundler is on. This is the forward that fixes that.

The port it reaches is on the machine running the adb server that holds the
device: for an emulator on a mac, this sends the device to that mac's loopback,
where a bundler started over ssh there is listening. One on this machine is not
what it will find.

`DEVICE:HOST` when the two differ. Android only — a simulator is already on its
host's loopback. A project's phone.toml declares these per platform, and `phone
up` opens them."#)]
    Reverse {
        /// PORT, or DEVICE:HOST when the numbers differ
        #[arg(value_parser = parse_ports, conflicts_with_all = ["list", "clear"])]
        ports: Option<(u16, u16)>,

        /// Show the forwards this device already has
        #[arg(long, conflicts_with = "clear")]
        list: bool,

        /// Remove every forward on this device
        #[arg(long)]
        clear: bool,
    },
    #[command(about = "Turn wifi and mobile data off or on", after_help = r#"Examples:
  phone device net off
  phone device net on
  phone device net off --only wifi

Off then on drops every open socket, which is how an app that holds a stale
connection, a push channel that stopped delivering, is made to reconnect.
Android only; a simulator shares its host's network."#)]
    Net {
        state: Switch,

        #[arg(long, value_enum, help = "Only this radio")]
        only: Option<Radio>,
    },
}

#[derive(Subcommand)]
pub enum AppAction {
    /// Install an apk, or a .app bundle on a simulator
    #[command(after_help = r#"Examples:
  phone app install ./app/build/outputs/apk/debug/app-debug.apk
  phone app install -t "iPhone 17 Pro" ./build/Debug-iphonesimulator/App.app

An .apk goes to a handset or an emulator, a .app bundle to a simulator. The file
is read here and sent to whichever host holds the device, so a path on this
machine is what it wants. `phone app launch <app>` starts what was installed."#)]
    Install { apk: PathBuf },
    /// Start an app, whatever is on screen
    #[command(after_help = r#"Examples:
  phone app launch com.example.app
  phone app launch -t "iPhone 17 Pro Max" com.example.app
  phone app launch com.example.app --extra dev_sub=ana

Sends the intent the launcher icon sends, so the app comes up the way a person
starting it would find it. Returns once the process exists, which is what makes
the next `snapshot` a snapshot of the app rather than of whatever was in front.

A package name on Android, a bundle id on a simulator. The app has to be
installed already — `phone app install` puts it there.

--extra hands the app a string: an intent extra on Android, read with
getStringExtra, and a `-KEY VALUE` argument on a simulator, read from
UserDefaults. A running app is stopped first so it starts with them."#)]
    Launch {
        app: String,

        /// KEY=VALUE, repeatable
        #[arg(long = "extra", value_name = "KEY=VALUE", value_parser = parse_extra)]
        extras: Vec<(String, String)>,
    },
    /// Force-stop an app, leaving the device up
    #[command(after_help = r#"Examples:
  phone app stop com.example.app

This is the app, not the device: `phone device shutdown` is the one that turns a
device off. Stopping an app that was not running is not an error, and says so."#)]
    Stop { app: String },
    /// Open a url or a deep link on the device
    #[command(after_help = r#"Examples:
  phone app open https://example.com
  phone app open "exp+myapp://expo-development-client/?url=http://localhost:8081"

The device resolves the url, so a deep link lands in whichever app registered
the scheme and an http url lands in the browser. Quote it: a shell reads `?` and
`&` before this ever sees them."#)]
    Open { url: String },
    /// Print an app's recent logs, or stream them with --follow
    #[command(after_help = r#"Examples:
  phone app logs com.example.app
  phone app logs --since 10m com.example.app
  phone app logs -f -t pixel-9 com.example.app

A package name on Android, a bundle id on a simulator or an iPhone.

Without --follow it prints the running process's lines and exits: those since
it started, at most the last 2m, at most the last 300 lines. An app that is not
running prints nothing and says so. An iPhone only streams."#)]
    Logs {
        app: String,

        #[arg(short, long, conflicts_with = "since", help = "Keep streaming instead of printing and exiting")]
        follow: bool,

        #[arg(long, value_parser = parse_duration, help = "How far back to print (30s, 5m), in place of the process's age")]
        since: Option<Duration>,
    },
    /// List the notifications posted on the device, optionally for one app
    #[command(after_help = r#"Examples:
  phone app notifications
  phone app notifications com.example.app

One line per notification in the shade: the package, its title and its text.
Android only; a simulator has no command that reads its notification center."#)]
    Notifications { app: Option<String> },
    /// Print an app's package record: versionCode, install and update times
    #[command(after_help = r#"Examples:
  phone app info com.example.app

The raw `dumpsys package` record. A read, so it works on a handset its owner
touched by hand, the way `app install` does. Android only."#)]
    Info { app: String },
    /// Print an installed app's version and build as JSON
    #[command(after_help = r#"Examples:
  phone app version -t pixel_7-api36 com.example.app

{"app","device","installed","version","build"}: versionName and versionCode on
Android, CFBundleShortVersionString and CFBundleVersion on a simulator. An app
that is not installed prints installed false and nulls. A read, like `app info`."#)]
    Version { app: String },

    /// Write a file into an app's private data, through run-as
    #[command(after_help = r#"Examples:
  phone app push seed.json com.example.app
  phone app push seed.json com.example.app files/seed/bundle.json

The destination is relative to the app's data directory and defaults to
`files/<name>`; missing directories are made. run-as only enters a debuggable
build, so a release build refuses. Android only."#)]
    Push {
        file: PathBuf,
        app: String,
        dest: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum HostAction {
    /// Show every ssh host and what it was found to offer
    #[command(after_help = r#"Examples:
  phone host list"#)]
    List,

    /// Survey this host's devices from now on, probing what it can drive
    #[command(after_help = r#"Examples:
  phone host enable mac

Probes the host once for adb, the Android sdk and the iOS tools, remembers what
answered, and surveys it from then on."#)]
    Enable { name: String },

    /// Stop surveying it
    #[command(after_help = r#"Examples:
  phone host disable mac

Its devices stop appearing and every command gets quicker. What was remembered
about it is kept, so enabling it again does not re-probe from nothing."#)]
    Disable { name: String },

    #[command(about = "Show or set how much of a host's memory its devices may take")]
    #[command(after_help = r#"Examples:
  phone host budget rose
  phone host budget rose --reserve 7
  phone host budget rose --emulator-overhead 0.7 --simulator 4

In GB. A host's RAM less the reserve is what its devices may commit between
them; an emulator is taken to cost its AVD's hw.ramSize plus the overhead, a
simulator the flat figure. `device boot` and `up` refuse a boot that does not
fit, and `status` and `device list` say how much is left."#)]
    Budget {
        name: String,

        #[arg(long, help = "What the OS, the bundler and the builds keep for themselves")]
        reserve: Option<f64>,

        #[arg(long, help = "What an emulator costs over its hw.ramSize")]
        emulator_overhead: Option<f64>,

        #[arg(long, help = "What a booted simulator costs")]
        simulator: Option<f64>,
    },
}

impl Command {
    /// Whether this verb acts on one device's screen, and the device it named
    /// positionally. Those verbs share a resolved device, which is what lets a
    /// sequence of them survey once instead of once each.
    pub fn leases(&self) -> bool {
        matches!(self, Command::Release { .. } | Command::Ask { .. } | Command::Lock { .. } | Command::Unlock { .. } | Command::Grant { .. })
    }

    pub fn on_screen(&self) -> Option<Option<&str>> {
        let positional = match self {
            Command::Shot { target, .. }
            | Command::Size { target, .. }
            | Command::Snapshot { target, .. } => target.as_deref(),

            Command::Tap { .. }
            | Command::Press { .. }
            | Command::Swipe { .. }
            | Command::Pinch { .. }
            | Command::Rotate { .. }
            | Command::Wait { .. }
            | Command::Type { .. }
            | Command::Fill { .. }
            | Command::Key { .. }
            | Command::Do { .. } => None,

            _ => return None,
        };

        Some(positional)
    }

    pub fn acts(&self) -> bool {
        matches!(
            self,
            Command::Tap { .. }
                | Command::Press { .. }
                | Command::Swipe { until: None, .. }
                | Command::Pinch { .. }
                | Command::Rotate { .. }
                | Command::Type { .. }
                | Command::Fill { .. }
                | Command::Key { .. }
        )
    }
}

impl Cli {
    /// A device can be named host/name, so a `/` alone does not make a path.
    pub fn misplaced_path(&self, env_target: Option<&str>) -> Option<String> {
        let Some(Command::Shot { target: Some(given), out: None, .. }) = &self.command else {
            return None;
        };

        let targeted = self.target.as_deref().or(env_target).is_some_and(|t| !t.is_empty());
        let lower = given.to_ascii_lowercase();
        let path = ["/", "./", "../", "~/"].iter().any(|p| given.starts_with(p))
            || [".png", ".jpg", ".jpeg"].iter().any(|e| lower.ends_with(e));

        (targeted && path).then(|| {
            format!("'{given}' reads as a file, not a device; did you mean `phone shot -o {given}`?")
        })
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum Screen {
    Main,
    External,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum Verdict {
    Allow,
    Refuse,
    Stop,
    Ask,
}

#[derive(Copy, Clone, ValueEnum)]
pub enum Switch {
    On,
    Off,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Copy, Clone, ValueEnum)]
pub enum Radio {
    Wifi,
    Data,
}

#[derive(Copy, Clone, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

impl From<Shell> for clap_complete::Shell {
    fn from(s: Shell) -> Self {
        match s {
            Shell::Bash => clap_complete::Shell::Bash,
            Shell::Zsh => clap_complete::Shell::Zsh,
            Shell::Fish => clap_complete::Shell::Fish,
        }
    }
}

pub fn parse_point(s: &str) -> Result<(i32, i32), String> {
    let (x, y) = s
        .split_once(',')
        .ok_or_else(|| "expected X,Y".to_string())?;

    Ok((
        x.trim().parse().map_err(|_| "bad x")?,
        y.trim().parse().map_err(|_| "bad y")?,
    ))
}

pub fn parse_extra(s: &str) -> Result<(String, String), String> {
    let (key, value) = s
        .split_once('=')
        .ok_or_else(|| format!("{s} is not KEY=VALUE"))?;

    if key.is_empty()
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_'))
    {
        return Err(format!("invalid extra key: {key}"));
    }

    if value.contains('\'') {
        return Err(format!("an extra value cannot hold single quotes: {value}"));
    }

    Ok((key.to_string(), value.to_string()))
}

pub fn parse_duration(s: &str) -> Result<Duration, String> {
    let s = s.trim();
    let (value, unit) = s.split_at(
        s.find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(s.len()),
    );

    let value: f64 = value.parse().map_err(|_| format!("{s} is not a time"))?;

    let seconds = match unit.trim() {
        "ms" => value / 1000.0,
        "s" | "" => value,
        "m" => value * 60.0,
        "h" => value * 3600.0,
        other => return Err(format!("unknown unit '{other}' (try ms, s, m, h)")),
    };

    Ok(Duration::from_secs_f64(seconds))
}

/// `--duration 800` is milliseconds to anyone who has used `input swipe` and
/// seconds to anyone who has used `sleep`, so a gesture time carries its unit.
pub fn parse_gesture_time(s: &str) -> Result<Duration, String> {
    let s = s.trim();

    if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err(format!("{s} needs a unit: {s}ms or {s}s"));
    }

    parse_duration(s)
}

/// A factor, not a percentage or a pixel count. The ceiling is there because
/// the frame is decoded in memory: 1080x2400 at 10x is 260 megapixels.
fn parse_scale(s: &str) -> Result<f64, String> {
    let by: f64 = s
        .trim()
        .parse()
        .map_err(|_| format!("{s} is not a number"))?;

    if by <= 0.0 || by > 4.0 {
        return Err(format!("{by} is out of range (0 < scale <= 4)"));
    }

    Ok(by)
}

fn parse_size(s: &str) -> Result<crate::stream::Size, String> {
    let side = |raw: &str| raw.trim().parse::<u32>().ok().filter(|n| (1..=1024).contains(n));

    match s.split_once('x').map(|(w, h)| (side(w), side(h))) {
        Some((Some(width), Some(height))) => Ok(crate::stream::Size { width, height }),
        _ => Err(format!("{s} is not WIDTHxHEIGHT, each side 1 to 1024")),
    }
}

fn parse_display_size(s: &str) -> Result<(u32, u32), String> {
    let side = |raw: &str| raw.trim().parse::<u32>().ok().filter(|n| (1..=10_000).contains(n));

    match s.split_once('x').map(|(w, h)| (side(w), side(h))) {
        Some((Some(width), Some(height))) => Ok((width, height)),
        _ => Err(format!("{s} is not WIDTHxHEIGHT, each side 1 to 10000")),
    }
}

fn parse_font_scale(s: &str) -> Result<f64, String> {
    match s.trim().parse::<f64>() {
        Ok(by) if by > 0.0 && by <= 4.0 => Ok(by),
        _ => Err(format!("{s} is not a font scale (0 < scale <= 4)")),
    }
}

fn parse_shm(s: &str) -> Result<String, String> {
    match !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        true => Ok(s.to_owned()),
        false => Err(format!("{s} is not a shared-memory name: letters, digits, - and _")),
    }
}

/// `--frames 4` is four evenly spaced stills, `--frames changed` however many
/// moments the picture moved in. One flag rather than two, because both answer
/// the same question and a caller should not have to know which one it is
/// asking before it can ask it.
fn parse_frames(s: &str) -> Result<crate::record::Frames, String> {
    use crate::record::Frames;

    if s.eq_ignore_ascii_case("changed") {
        return Ok(Frames::Changed);
    }

    match s.parse::<u8>() {
        Ok(n) if (1..=32).contains(&n) => Ok(Frames::Count(n)),
        Ok(_) => Err("between 1 and 32 stills, or `changed`".to_string()),
        Err(_) => Err(format!("{s} is neither a number of stills nor `changed`")),
    }
}

/// Every verb takes the device first, so `record 12` is a device named `12` —
/// survey and an ambiguity to say what `--seconds` says plainly. No device is
/// named for a number alone, so reading it as one costs nothing.
fn not_a_length(s: &str) -> Result<String, String> {
    if s.parse::<u32>().is_ok() {
        return Err(format!(
            "the device comes first here; for a length say --seconds {s}"
        ));
    }

    Ok(s.to_string())
}

/// `8081`, or `8081:3000` when the device port and the host port differ. Port 0
/// is refused rather than passed on: adb reads it as "pick one for me", and a
/// forward on a port nobody was told about is a forward nobody can use.
fn parse_ports(s: &str) -> Result<(u16, u16), String> {
    let (device, host) = s.split_once(':').unwrap_or((s, s));

    let port = |raw: &str, side| {
        raw.trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or_else(|| match raw.trim() {
                // the two flags are the only other things this argument is
                // ever handed, and adb spells them the same way
                word @ ("list" | "clear") => format!("{word} is a flag here: --{word}"),
                raw => format!("{raw} is not a {side} port"),
            })
    };

    Ok((port(device, "device")?, port(host, "host")?))
}

fn parse_range(s: &str) -> Result<RangeInclusive<u16>, String> {
    let (start, end) = s
        .split_once('-')
        .ok_or_else(|| "expected START-END".to_string())?;

    let start: u16 = start.trim().parse().map_err(|_| "bad start port")?;
    let end: u16 = end.trim().parse().map_err(|_| "bad end port")?;

    if start > end {
        return Err("start port is above end port".into());
    }

    Ok(start..=end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    type Parsed = (Option<(u32, u32)>, Option<u32>, Option<f64>, bool);

    fn display(args: &[&str]) -> Result<Parsed, String> {
        let cli = Cli::try_parse_from(["phone", "display"].iter().chain(args)).map_err(|e| e.to_string())?;

        match cli.command {
            Some(Command::Display { size, density, font_scale, reset }) => Ok((size, density, font_scale, reset)),
            _ => Err("not display".into()),
        }
    }

    #[test]
    fn display_takes_any_mix_of_overrides_or_a_reset() {
        assert_eq!(display(&[]), Ok((None, None, None, false)));
        assert_eq!(display(&["--size", "720x1600"]), Ok((Some((720, 1600)), None, None, false)));
        assert_eq!(
            display(&["--density", "320", "--font-scale", "1.3"]),
            Ok((None, Some(320), Some(1.3), false))
        );
        assert_eq!(display(&["--reset"]), Ok((None, None, None, true)));
        assert!(display(&["--reset", "--density", "320"]).is_err());
        assert!(display(&["--size", "720"]).is_err());
        assert!(display(&["--size", "0x1600"]).is_err());
        assert!(display(&["--density", "0"]).is_err());
        assert!(display(&["--font-scale", "-1"]).is_err());
        assert!(display(&["--font-scale", "big"]).is_err());
    }

    #[test]
    fn the_word_and_the_count_are_the_same_flag() {
        use crate::record::Frames;

        assert_eq!(parse_frames("4"), Ok(Frames::Count(4)));
        assert_eq!(parse_frames("changed"), Ok(Frames::Changed));
        assert_eq!(parse_frames("Changed"), Ok(Frames::Changed));
        assert!(parse_frames("0").is_err());
        assert!(parse_frames("every").is_err());
    }

    #[test]
    fn a_bare_number_is_read_as_a_length_asked_for_in_the_wrong_place() {
        let err = not_a_length("12").unwrap_err();

        assert!(err.contains("--seconds 12"), "{err}");
        assert_eq!(
            not_a_length("pixel_7-api36"),
            Ok("pixel_7-api36".to_string())
        );
    }

    #[test]
    fn a_port_pair_reads_the_device_side_first() {
        assert_eq!(parse_ports("8081"), Ok((8081, 8081)));
        assert_eq!(parse_ports("8081:3000"), Ok((8081, 3000)));
        assert!(parse_ports("0").is_err());
        assert!(parse_ports("8081:0").is_err());
    }

    /// `adb reverse --list` is a flag and this reads like a subcommand, so the
    /// wrong one gets typed; the error is the only place to say which it is.
    #[test]
    fn the_flags_are_named_when_they_arrive_as_an_argument() {
        assert_eq!(
            parse_ports("list"),
            Err("list is a flag here: --list".to_string())
        );
        assert_eq!(
            parse_ports("clear"),
            Err("clear is a flag here: --clear".to_string())
        );
    }

    #[test]
    fn a_time_carries_the_unit_it_is_in() {
        assert_eq!(parse_duration("800ms").unwrap(), Duration::from_millis(800));
        assert_eq!(parse_duration("15s").unwrap(), Duration::from_secs(15));
        assert_eq!(parse_duration("2m").unwrap(), Duration::from_secs(120));
        assert_eq!(
            parse_duration("15").unwrap(),
            Duration::from_secs(15),
            "a bare number is seconds, as everywhere else a timeout is typed"
        );

        assert!(parse_duration("soon").is_err());
        assert!(parse_duration("15 fortnights").is_err());
    }

    #[test]
    fn tap_and_shot_help_point_at_do() {
        for verb in ["tap", "shot"] {
            let help = Cli::command().find_subcommand_mut(verb).unwrap().render_long_help().to_string();

            assert!(help.contains("phone do "), "{verb}: {help}");
        }
    }

    #[test]
    fn a_gesture_time_without_a_unit_is_refused_rather_than_read_as_seconds() {
        let err = parse_gesture_time("800").unwrap_err();
        assert!(err.contains("800ms"), "{err}");
        assert!(parse_gesture_time("0.5").is_err());

        assert_eq!(
            parse_gesture_time("800ms").unwrap(),
            Duration::from_millis(800)
        );
        assert_eq!(parse_gesture_time("2s").unwrap(), Duration::from_secs(2));

        assert!(Cli::try_parse_from(["phone", "swipe", "up", "--duration", "800"]).is_err());
        assert!(Cli::try_parse_from(["phone", "press", "OK", "--hold", "2"]).is_err());
        assert!(Cli::try_parse_from(["phone", "swipe", "1,2", "3,4", "--hold", "1500"]).is_err());
        assert!(Cli::try_parse_from(["phone", "swipe", "1,2", "3,4", "--hold", "1500ms"]).is_ok());
        assert!(
            Cli::try_parse_from(["phone", "wait", "Inbox", "--timeout", "10"]).is_ok(),
            "a timeout keeps its bare seconds"
        );
    }

    #[test]
    fn app_logs_dumps_by_default_and_streams_with_follow() {
        let logs = |args: &[&str]| match Cli::try_parse_from(args).map(|c| c.command) {
            Ok(Some(Command::App { action: AppAction::Logs { app, follow, since } })) => {
                Ok((app, follow, since))
            }
            Ok(_) => panic!("not app logs"),
            Err(e) => Err(e.kind()),
        };

        assert_eq!(logs(&["phone", "app", "logs", "com.x"]), Ok(("com.x".into(), false, None)));
        assert_eq!(logs(&["phone", "app", "logs", "-f", "com.x"]), Ok(("com.x".into(), true, None)));
        assert_eq!(
            logs(&["phone", "app", "logs", "--since", "5m", "com.x"]),
            Ok(("com.x".into(), false, Some(Duration::from_secs(300))))
        );
        assert!(logs(&["phone", "app", "logs", "-f", "--since", "30s", "com.x"]).is_err());
    }

    #[test]
    fn fill_takes_a_field_and_the_text_for_it() {
        let cli = Cli::try_parse_from(["phone", "fill", "Search settings", ""]).unwrap();

        match cli.command {
            Some(Command::Fill {
                what, text, force, ..
            }) => {
                assert_eq!(
                    (what.as_str(), text.as_str(), force),
                    ("Search settings", "", false)
                );
            }
            _ => panic!("not a fill"),
        }
    }

    #[test]
    fn fill_closes_the_keyboard_unless_told_to_keep_it() {
        for (args, want) in [
            (vec!["phone", "fill", "Email", "a"], false),
            (vec!["phone", "fill", "Email", "a", "--keep-keyboard"], true),
        ] {
            match Cli::try_parse_from(args).unwrap().command {
                Some(Command::Fill { keep_keyboard, .. }) => assert_eq!(keep_keyboard, want),
                _ => panic!("not a fill"),
            }
        }
    }

    #[test]
    fn keyboard_hide_is_the_hide_keyboard_key() {
        match Cli::try_parse_from(["phone", "keyboard", "hide"]).unwrap().command {
            Some(Command::Key { name }) => assert_eq!(name, "hide"),
            _ => panic!("not a key"),
        }
    }

    /// The overview's table of commands, as `(heading, verbs)`. A heading that
    /// is itself a command names a group and its verbs are that group's; one
    /// that is not — `project`, `screen`, `this` — is only a way of reading
    /// the list, and its verbs are top level.
    fn overview_rows() -> Vec<(&'static str, Vec<&'static str>)> {
        OVERVIEW
            .lines()
            .skip_while(|line| *line != "The commands")
            .take_while(|line| !line.starts_with("What to know"))
            .filter_map(|line| line.strip_prefix("  "))
            .filter(|line| !line.starts_with(' ') && !line.is_empty())
            .filter_map(|line| line.split_once("  "))
            .map(|(head, verbs)| (head.trim(), verbs.split_whitespace().collect()))
            .collect()
    }

    fn subcommands(cmd: &clap::Command) -> Vec<String> {
        cmd.get_subcommands()
            .filter(|sub| !sub.is_hide_set())
            .map(|sub| sub.get_name().to_string())
            .filter(|name| name != "help")
            .collect()
    }

    /// The overview groups the verbs and `--help` lists them; a reader who
    /// learns the order in one has to find it in the other. Nothing in clap
    /// enforces that, so it is enforced here.
    #[test]
    fn the_overview_lists_every_verb_in_the_order_help_does() {
        let cli = Cli::command();
        let top = subcommands(&cli);

        let mut expected: Vec<String> = Vec::new();

        for (head, verbs) in overview_rows() {
            // a heading that is a command of its own is the group, and what
            // follows it belongs to that group rather than to the top level
            match top.iter().any(|name| name == head) {
                true => expected.push(head.to_string()),
                false => expected.extend(verbs.iter().map(|verb| verb.to_string())),
            }
        }

        assert_eq!(expected, top, "the overview and the command list disagree");
    }

    /// A group is only worth grouping if the overview says what is in it, and
    /// only useful if that list is the real one.
    #[test]
    fn every_group_lists_the_verbs_it_actually_has() {
        let cli = Cli::command();
        let top = subcommands(&cli);

        let mut checked = 0;

        for (head, verbs) in overview_rows() {
            if !top.iter().any(|name| name == head) {
                continue;
            }

            let group = cli
                .get_subcommands()
                .find(|sub| sub.get_name() == head)
                .expect("named in the top level list");

            assert_eq!(
                verbs,
                subcommands(group),
                "the overview and `phone {head} --help` disagree"
            );

            checked += 1;
        }

        assert_eq!(checked, 3, "device, app and host are the groups");
    }

    /// Every invocation printed under `--help`, from the overview and from each
    /// verb alike. A line is a command up to its `#`, which is what lets the
    /// examples be checked rather than merely written.
    fn documented_invocations() -> Vec<String> {
        fn collect(cmd: &clap::Command, out: &mut Vec<String>) {
            if let Some(help) = cmd.get_after_help() {
                for line in help.to_string().lines() {
                    let line = line.trim();

                    if let Some(rest) = line.strip_prefix("phone ") {
                        let command = rest.split(" #").next().unwrap_or(rest);

                        out.push(command.trim().to_string());
                    }
                }
            }

            for sub in cmd.get_subcommands() {
                collect(sub, out);
            }
        }

        let mut out = Vec::new();
        collect(&Cli::command(), &mut out);

        out
    }

    /// Help that does not parse is worse than no help: an agent reads it, runs
    /// it verbatim and gets a usage error back from the tool that suggested it.
    #[test]
    fn every_example_in_the_help_runs() {
        let examples = documented_invocations();

        assert!(
            examples.len() > 65,
            "expected the help to carry examples, found {}",
            examples.len()
        );

        for example in examples {
            let words = shell_words::split(&example)
                .unwrap_or_else(|e| panic!("`phone {example}` is not a command line: {e}"));

            if let Err(e) = Cli::try_parse_from(std::iter::once("phone".to_string()).chain(words)) {
                panic!(
                    "`phone {example}` is in --help but does not parse:\n{}",
                    e.to_string().lines().next().unwrap_or_default()
                );
            }
        }
    }

    /// A subcommand that names an argument the same as a global one silently
    /// takes it over, and the global stops reaching that subcommand at all.
    #[test]
    fn a_subcommand_does_not_shadow_a_global_flag() {
        Cli::command().debug_assert();

        let cli = Cli::try_parse_from(["phone", "size", "-t", "pixel-9"]).unwrap();
        assert_eq!(cli.target.as_deref(), Some("pixel-9"));
    }

    /// `-t` has to survive being written after a group as well as after a verb,
    /// which is the position it is typed in for everything under `app`.
    #[test]
    fn a_global_flag_reaches_through_a_group_to_its_verb() {
        let cli =
            Cli::try_parse_from(["phone", "app", "launch", "-t", "pixel-9", "com.example.app"])
                .unwrap();

        assert_eq!(cli.target.as_deref(), Some("pixel-9"));
    }

    /// A group with nothing after it is a question about what it holds, and the
    /// two whose answer is a list say it rather than a usage error.
    #[test]
    fn the_groups_that_list_can_be_asked_bare() {
        let bare = |args: &[&str]| {
            Cli::try_parse_from(std::iter::once("phone").chain(args.iter().copied())).is_ok()
        };

        assert!(bare(&["device"]));
        assert!(bare(&["host"]));
        assert!(!bare(&["app"]), "there is nothing to list without a device");
    }

    #[test]
    fn the_verbs_agents_guess_reach_the_ones_that_exist() {
        let verb = |args: &[&str]| {
            Cli::try_parse_from(std::iter::once("phone").chain(args.iter().copied()))
                .ok()
                .and_then(|c| c.command)
        };

        for word in ["devices", "ls", "list"] {
            assert!(
                matches!(verb(&[word]), Some(Command::Device { action: None })),
                "{word}"
            );
        }

        for word in ["dump", "ui", "snap"] {
            assert!(
                matches!(verb(&[word, "--json"]), Some(Command::Snapshot { json: true, .. })),
                "{word}"
            );
        }

        assert!(verb(&["scroll", "down"]).is_none(), "scroll down is swipe up");
    }

    #[test]
    fn a_shot_path_given_as_the_device_points_at_out() {
        let check = |args: &[&str], env: Option<&str>| {
            Cli::try_parse_from(std::iter::once("phone").chain(args.iter().copied()))
                .unwrap()
                .misplaced_path(env)
        };

        let err = check(&["-t", "pixel-9", "shot", "/tmp/x.png"], None).unwrap();
        assert!(err.contains("-o /tmp/x.png"), "{err}");
        assert!(check(&["shot", "x.jpg"], Some("pixel-9")).is_some());
        assert!(check(&["shot", "./x"], Some("pixel-9")).is_some());

        assert!(check(&["shot", "/tmp/x.png"], None).is_none(), "no target to compete with");
        assert!(check(&["-t", "mac", "shot", "rose/emu"], None).is_none());
        assert!(check(&["-t", "pixel-9", "shot", "-o", "/tmp/x.png"], None).is_none());
    }
}
