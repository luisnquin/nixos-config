use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::Value;

pub type Tokens = BTreeMap<String, Option<String>>;
pub type Picture = BTreeMap<String, Tokens>;

pub const SPIN_MS: u64 = 150;
pub const PULSE_MS: u64 = SPIN_MS * 5;
const IDLE_GRACE_MS: u64 = 2500;
const FRESH_MS: u64 = 15 * 60_000;
const STALE_MS: u64 = 120 * 60_000;

const SPINNER: [&str; 8] = ["⣷", "⣯", "⣟", "⡿", "⢿", "⣻", "⣽", "⣾"];
const WORKTREE_MARK: &str = "\u{f418} ";
const INDENT: &str = "\u{200b}  ";
const NESTED_INDENT: &str = "\u{200b}    ";
const GAP: &str = "\u{200b}";

const VENDORS: [(&str, &str, &str); 27] = [
    ("claude", "\u{e1a0}", "Claude Code"),
    ("codex", "\u{e1a1}", "Codex"),
    ("opencode", "\u{e1a2}", "OpenCode"),
    ("omp", "\u{e1a3}", "Oh My Pi"),
    ("cline", "\u{e1a4}", "Cline"),
    ("mastracode", "\u{e1a5}", "Mastra"),
    ("kimi", "\u{e1a6}", "Kimi"),
    ("kilo", "\u{e1a7}", "Kilo"),
    ("maki", "\u{e1a8}", "Maki"),
    ("pi", "\u{e1a9}", "Pi"),
    ("hermes", "\u{e1aa}", "Hermes"),
    ("cursor", "\u{e1ab}", "Cursor"),
    ("copilot", "\u{e1ac}", "Copilot"),
    ("deepseek", "\u{e1ad}", "DeepSeek"),
    ("gemini", "\u{e1ae}", "Gemini"),
    ("gpt", "\u{e1af}", "GPT"),
    ("qwen", "\u{e1b0}", "Qwen"),
    ("grok", "\u{e1b1}", "grok"),
    ("agy", "\u{e1b2}", "Antigravity"),
    ("kiro", "\u{e1b3}", "Kiro"),
    ("amp", "\u{e1b4}", "Amp"),
    ("devin", "\u{e1b5}", "Devin"),
    ("qodercli", "\u{e1b6}", "Qoder"),
    ("glm", "\u{e1b7}", "GLM"),
    ("kimchi", "\u{e1b8}", "Kimchi"),
    ("muse", "\u{e1b9}", "Muse"),
    ("crush", "\u{e1ba}", "Crush"),
];
const SPACE_LOGO_VENDORS: [&str; 11] = [
    "claude", "gemini", "kimi", "deepseek", "qwen", "kiro", "cline", "kilo", "kimchi", "muse",
    "crush",
];
const SPACE_WORKING_VENDORS: &[&str] = SPACE_LOGO_VENDORS.split_at(9).0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Show {
    Blocked,
    Working,
    Done,
    IdleFresh,
    Idle,
    IdleStale,
    Unknown,
}

impl Show {
    const BY_PRIORITY: [Self; 7] = [
        Self::Blocked,
        Self::Working,
        Self::Done,
        Self::IdleFresh,
        Self::Idle,
        Self::IdleStale,
        Self::Unknown,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::Working => "working",
            Self::Done => "done",
            Self::IdleFresh => "idle_fresh",
            Self::Idle => "idle",
            Self::IdleStale => "idle_stale",
            Self::Unknown => "unknown",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::Done => "\u{e1c0}",
            Self::Blocked => "\u{e1c1}",
            Self::Working | Self::IdleFresh | Self::Idle | Self::IdleStale => "\u{e1c2}",
            Self::Unknown => "\u{e1c3}",
        }
    }

    fn lead(self, now: u64) -> Option<&'static str> {
        match self {
            Self::Working => Some(SPINNER[(now / SPIN_MS) as usize % SPINNER.len()]),
            Self::Blocked if (now / PULSE_MS) % 2 == 1 => Some(Self::Idle.glyph()),
            Self::Blocked | Self::Done | Self::Unknown => Some(self.glyph()),
            Self::IdleFresh | Self::Idle | Self::IdleStale => None,
        }
    }
}

pub struct Agent {
    pub pane: String,
    tab: String,
    pub workspace: String,
    terminal: String,
    pub status: String,
    vendor: String,
    pub title: String,
    pub focused: bool,
    hook_owned: bool,
    pub showing: Option<String>,
}

impl Agent {
    pub fn parse(agent: &Value, home: &str) -> Option<Self> {
        let text = |key: &str| agent[key].as_str().unwrap_or_default().to_owned();
        let kind = text("agent");
        let declared = text("display_agent").trim().to_lowercase();
        let said = ["terminal_title_stripped", "title", "terminal_title"]
            .iter()
            .find_map(|key| agent[key].as_str().filter(|title| !title.trim().is_empty()))
            .unwrap_or_default();
        let cwd = ["foreground_cwd", "cwd"]
            .iter()
            .find_map(|key| agent[key].as_str().filter(|cwd| !cwd.is_empty()))
            .unwrap_or_default();
        Some(Self {
            pane: agent["pane_id"].as_str()?.to_owned(),
            status: agent["agent_status"].as_str()?.to_owned(),
            tab: text("tab_id"),
            workspace: text("workspace_id"),
            terminal: text("terminal_id"),
            title: agent_title(&kind, strip_vendor_pulse(said).trim(), cwd, home),
            vendor: if vendor(&declared).is_some() {
                declared
            } else {
                kind
            },
            focused: agent["focused"] == true,
            hook_owned: agent["screen_detection_skipped"] == true,
            showing: agent["tokens"].as_object().and_then(|tokens| {
                tokens
                    .keys()
                    .find_map(|key| key.strip_prefix("state_").map(str::to_owned))
            }),
        })
    }
}

#[derive(Default)]
pub struct Spaces {
    pub labels: BTreeMap<String, String>,
    parents: HashMap<String, String>,
    worktrees: HashMap<String, Worktree>,
}

struct Worktree {
    repo: String,
    family: String,
}

impl Spaces {
    pub fn parse(list: &[Value]) -> Self {
        let mut spaces = Self::default();
        let mut main_checkouts = HashMap::new();
        for space in list {
            let Some(id) = space["workspace_id"].as_str() else {
                continue;
            };
            if let Some(label) = space["label"].as_str() {
                spaces.labels.insert(id.to_owned(), label.to_owned());
            }
            if let (Some(key), Some(false)) = repo_membership(space) {
                main_checkouts.entry(key).or_insert(id);
            }
        }
        for space in list {
            let (Some(id), (Some(key), Some(true))) =
                (space["workspace_id"].as_str(), repo_membership(space))
            else {
                continue;
            };
            if let Some(parent) = main_checkouts.get(key) {
                spaces.parents.insert(id.to_owned(), (*parent).to_owned());
            }
            if let Some(repo) = space["worktree"]["repo_name"].as_str() {
                let mut hasher = DefaultHasher::new();
                key.hash(&mut hasher);
                spaces.worktrees.insert(
                    id.to_owned(),
                    Worktree {
                        repo: repo.to_owned(),
                        family: format!("repo:{:016x}", hasher.finish()),
                    },
                );
            }
        }
        spaces
    }

    pub fn label<'a>(&'a self, id: &'a str) -> &'a str {
        self.labels.get(id).map_or(id, String::as_str)
    }
}

fn repo_membership(space: &Value) -> (Option<&str>, Option<bool>) {
    let worktree = &space["worktree"];
    (
        worktree["repo_key"].as_str(),
        worktree["is_linked_worktree"].as_bool(),
    )
}

#[derive(Default)]
struct Memory {
    terminal: String,
    previous: Option<String>,
    worked_at: Option<u64>,
    done: bool,
    asked: Option<bool>,
}

#[derive(Default)]
pub struct Frame {
    panes: HashMap<String, Memory>,
}

pub struct Drawing {
    pub panes: Picture,
    pub spaces: Picture,
    pub repaint_at: Option<u64>,
}

impl Frame {
    pub fn restore(activity: &Value) -> Self {
        let panes = activity.as_object().into_iter().flatten();
        Self {
            panes: panes
                .filter_map(|(pane, at)| {
                    let memory = Memory {
                        worked_at: Some(at.as_f64()? as u64),
                        ..Memory::default()
                    };
                    Some((pane.clone(), memory))
                })
                .collect(),
        }
    }

    pub fn activity(&self) -> Value {
        self.panes
            .iter()
            .filter_map(|(pane, memory)| Some((pane.clone(), Value::from(memory.worked_at?))))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    pub fn forget(&mut self, pane: &str) {
        self.panes.remove(pane);
    }

    /// Herdr keeps resolving the old id of a moved pane to the live one, so the
    /// returned ids must not be cleared.
    pub fn follow_moves(&mut self, agents: &[Agent]) -> Vec<String> {
        let mut abandoned = Vec::new();
        for agent in agents.iter().filter(|agent| !agent.terminal.is_empty()) {
            let old = self
                .panes
                .iter()
                .find(|(pane, memory)| memory.terminal == agent.terminal && **pane != agent.pane)
                .map(|(pane, _)| pane.clone());
            if let Some(memory) = old.as_ref().and_then(|old| self.panes.remove(old)) {
                self.panes.insert(agent.pane.clone(), memory);
            }
            abandoned.extend(old);
            self.panes.entry(agent.pane.clone()).or_default().terminal = agent.terminal.clone();
        }
        abandoned
    }

    pub fn draw(&mut self, agents: &[Agent], spaces: &Spaces, now: u64) -> Drawing {
        let shows: HashMap<&str, Show> = agents
            .iter()
            .map(|agent| {
                let memory = self.panes.entry(agent.pane.clone()).or_default();
                (agent.pane.as_str(), memory.show(agent, now))
            })
            .collect();
        let minutes: HashMap<&str, String> = agents
            .iter()
            .filter_map(|agent| {
                let at = self.panes.get(&agent.pane)?.worked_at?;
                Some((agent.pane.as_str(), format!("{:012}", at / 60_000)))
            })
            .collect();

        let tree = Tree::new(agents, spaces);
        let ws_keys = workspace_keys(agents, &tree, &minutes);
        let tab_keys = tab_keys(agents, &minutes);
        let mut ordered: Vec<&Agent> = agents.iter().collect();
        ordered.sort_by(|a, b| {
            let key = |agent: &Agent| {
                (
                    ws_keys.get(agent.workspace.as_str()),
                    tab_keys.get(agent.pane.as_str()),
                    minutes.get(agent.pane.as_str()),
                )
            };
            key(b).cmp(&key(a))
        });

        let (mut panes, mut branches) = group_tokens(&ordered, &tree, spaces, &shows);
        branches.extend(split_branches(&ordered, &tree));
        for agent in agents {
            let show = shows[agent.pane.as_str()];
            let tokens = panes.entry(agent.pane.clone()).or_default();
            row_tokens(
                tokens,
                agent,
                show,
                tree.nested(&agent.workspace),
                branches.get(agent.pane.as_str()).map(String::as_str),
                spaces
                    .labels
                    .get(&agent.workspace)
                    .map_or("", String::as_str),
                now,
            );
            let mut set = |name: &str, value: Option<&String>| {
                tokens.insert(name.to_owned(), value.cloned());
            };
            set("sort_key", minutes.get(agent.pane.as_str()));
            set("ws_key", ws_keys.get(agent.workspace.as_str()));
            set("tab_key", tab_keys.get(agent.pane.as_str()));
        }

        let next = |step: u64| (now / step + 1) * step;
        let animated = |show: Show| shows.values().any(|shown| *shown == show);
        Drawing {
            panes,
            spaces: space_tokens(agents, spaces, &shows),
            repaint_at: if animated(Show::Working) {
                Some(next(SPIN_MS))
            } else if animated(Show::Blocked) {
                Some(next(PULSE_MS))
            } else {
                None
            },
        }
    }
}

impl Memory {
    fn show(&mut self, agent: &Agent, now: u64) -> Show {
        if agent.status == "working" {
            self.worked_at = Some(now);
        }
        let since_work = self.worked_at.map(|at| now.saturating_sub(at));
        let status = self.settled_status(&agent.status, since_work);
        self.hold_question(agent, status);
        self.hold_done(agent, status);
        self.previous = Some(status.to_owned());

        match status {
            "working" => Show::Working,
            _ if self.asked.is_some() => Show::Blocked,
            _ if self.done => Show::Done,
            "done" => Show::Done,
            "idle" => idle_tier(since_work),
            _ => Show::Unknown,
        }
    }

    fn settled_status<'a>(&self, status: &'a str, since_work: Option<u64>) -> &'a str {
        let redraw_gap = is_resting(status)
            && self.previous.is_some()
            && since_work.is_some_and(|age| age < IDLE_GRACE_MS);
        if redraw_gap { "working" } else { status }
    }

    fn hold_question(&mut self, agent: &Agent, status: &str) {
        let asked_before_work = self.asked == Some(false);
        self.asked = match status {
            "blocked" => self.asked.or(Some(self.worked_at.is_some())),
            "working" => None,
            "idle" if agent.hook_owned => None,
            _ if asked_before_work => None,
            _ if agent.showing.as_deref() == Some("blocked") => Some(true),
            _ => self.asked,
        };
    }

    fn hold_done(&mut self, agent: &Agent, status: &str) {
        let finished = is_resting(status) && self.previous.as_deref() == Some("working");
        let restored = agent.showing.as_deref() == Some("done");
        let cleared = agent.focused || status == "working" || self.asked.is_some();
        self.done = !cleared && (self.done || finished || restored);
    }
}

fn is_resting(status: &str) -> bool {
    matches!(status, "idle" | "done")
}

fn idle_tier(since_work: Option<u64>) -> Show {
    match since_work {
        Some(age) if age <= FRESH_MS => Show::IdleFresh,
        Some(age) if age >= STALE_MS => Show::IdleStale,
        _ => Show::Idle,
    }
}

struct Tree<'a> {
    parents: HashMap<&'a str, &'a str>,
    orphans: HashMap<&'a str, &'a Worktree>,
}

impl<'a> Tree<'a> {
    fn new(agents: &'a [Agent], spaces: &'a Spaces) -> Self {
        let present: HashSet<&str> = agents
            .iter()
            .map(|agent| agent.workspace.as_str())
            .collect();
        let parents: HashMap<&str, &str> = spaces
            .parents
            .iter()
            .map(|(child, parent)| (child.as_str(), parent.as_str()))
            .filter(|(child, parent)| present.contains(child) && present.contains(parent))
            .collect();
        let orphans = spaces
            .worktrees
            .iter()
            .map(|(id, worktree)| (id.as_str(), worktree))
            .filter(|(id, _)| present.contains(id) && !parents.contains_key(id))
            .collect();
        Self { parents, orphans }
    }

    fn nested(&self, workspace: &str) -> bool {
        self.parents.contains_key(workspace) || self.orphans.contains_key(workspace)
    }

    fn family(&self, workspace: &'a str) -> &'a str {
        self.parents
            .get(workspace)
            .copied()
            .or_else(|| {
                self.orphans
                    .get(workspace)
                    .map(|orphan| orphan.family.as_str())
            })
            .unwrap_or(workspace)
    }
}

fn minute<'a>(minutes: &'a HashMap<&str, String>, pane: &str) -> &'a str {
    minutes.get(pane).map_or("000000000000", String::as_str)
}

fn raise<'a>(best: &mut HashMap<&'a str, &'a str>, id: &'a str, key: &'a str) {
    let best = best.entry(id).or_insert(key);
    *best = (*best).max(key);
}

fn workspace_keys<'a>(
    agents: &'a [Agent],
    tree: &Tree<'a>,
    minutes: &'a HashMap<&str, String>,
) -> HashMap<&'a str, String> {
    let mut own = HashMap::new();
    let mut families = HashMap::new();
    for agent in agents.iter().filter(|agent| !agent.workspace.is_empty()) {
        let key = minute(minutes, &agent.pane);
        raise(&mut own, &agent.workspace, key);
        raise(&mut families, tree.family(&agent.workspace), key);
    }
    own.into_iter()
        .map(|(id, key)| {
            let family = tree.family(id);
            let root = u8::from(family == id);
            (
                id,
                format!("{}-{family}-{root}-{key}-{id}", families[family]),
            )
        })
        .collect()
}

fn tab_keys<'a>(
    agents: &'a [Agent],
    minutes: &'a HashMap<&str, String>,
) -> HashMap<&'a str, String> {
    let mut best = HashMap::new();
    let mut heads = HashMap::new();
    let tabbed = || agents.iter().filter(|agent| !agent.tab.is_empty());
    for agent in tabbed() {
        raise(&mut best, &agent.tab, minute(minutes, &agent.pane));
        heads
            .entry(agent.tab.as_str())
            .or_insert(agent.pane.as_str());
    }
    tabbed()
        .map(|agent| {
            let (pane, tab) = (agent.pane.as_str(), agent.tab.as_str());
            let head = u8::from(heads[tab] == pane);
            let own = minute(minutes, pane);
            (pane, format!("{}-{tab}-{head}-{own}", best[tab]))
        })
        .collect()
}

struct Place {
    branch: String,
    repo: Option<String>,
    continues: bool,
}

impl Place {
    fn new(tree: &Tree, ids: &[&str], index: usize) -> Self {
        let id = ids[index];
        let next = ids.get(index + 1).copied();
        let Some(orphan) = tree.orphans.get(id) else {
            let parent = tree.parents.get(id);
            let sibling_below = ids[index + 1..]
                .iter()
                .any(|other| tree.parents.get(other) == parent);
            return Self {
                branch: parent.map_or_else(String::new, |_| branch(INDENT, sibling_below)),
                repo: None,
                continues: next.is_some_and(|next| tree.parents.get(next) == Some(&id)),
            };
        };
        let same_repo = |other: &str| {
            tree.orphans
                .get(other)
                .is_some_and(|other| other.family == orphan.family)
        };
        let joined = index > 0 && same_repo(ids[index - 1]);
        let continues = next.is_some_and(same_repo);
        Self {
            branch: branch(if joined { INDENT } else { "" }, continues),
            repo: (!joined).then(|| orphan.repo.clone()),
            continues,
        }
    }
}

fn corner(sibling_below: bool) -> &'static str {
    if sibling_below { "├─ " } else { "└─ " }
}

fn branch(indent: &str, sibling_below: bool) -> String {
    format!("{indent}{}{WORKTREE_MARK}", corner(sibling_below))
}

fn split_branches<'a>(ordered: &[&'a Agent], tree: &Tree) -> HashMap<&'a str, String> {
    let shares_tab = |a: &Agent, b: &Agent| !a.tab.is_empty() && a.tab == b.tab;
    ordered
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| shares_tab(pair[0], pair[1]))
        .map(|(index, pair)| {
            let agent = pair[1];
            let below = ordered
                .get(index + 2)
                .is_some_and(|next| shares_tab(agent, next));
            let nested = tree.nested(&agent.workspace);
            let indent = if nested { NESTED_INDENT } else { "" };
            (agent.pane.as_str(), format!("{indent}{}", corner(below)))
        })
        .collect()
}

fn group_tokens<'a>(
    ordered: &[&'a Agent],
    tree: &Tree,
    spaces: &Spaces,
    shows: &HashMap<&str, Show>,
) -> (Picture, HashMap<&'a str, String>) {
    let mut ids: Vec<&str> = Vec::new();
    for agent in ordered {
        if !ids.contains(&agent.workspace.as_str()) {
            ids.push(&agent.workspace);
        }
    }

    let mut picture = Picture::new();
    let mut branches = HashMap::new();
    for (index, id) in ids.iter().enumerate() {
        let members = || ordered.iter().filter(|agent| agent.workspace == *id);
        let stale = members().all(|agent| shows[agent.pane.as_str()] == Show::IdleStale);
        let group = if stale { "group_stale" } else { "group" };
        let label = (!id.is_empty()).then(|| spaces.label(id).to_owned());
        for agent in members() {
            let names = ["group", "group_stale", "group_parent", "gap"];
            let tokens =
                names.map(|name| (name.to_owned(), label.clone().filter(|_| name == group)));
            picture.insert(agent.pane.clone(), tokens.into());
        }
        if id.is_empty() {
            continue;
        }

        let place = Place::new(tree, &ids, index);
        let mut set = |agent: Option<&&Agent>, name: &str, value: Option<String>| {
            if let Some(tokens) = agent.and_then(|agent| picture.get_mut(&agent.pane)) {
                tokens.insert(name.to_owned(), value);
            }
        };
        set(members().next(), "group_parent", place.repo);
        let gap = (!place.continues).then(|| GAP.to_owned());
        set(members().next_back(), "gap", gap);
        branches.extend(
            members()
                .next()
                .map(|first| (first.pane.as_str(), place.branch)),
        );
    }
    (picture, branches)
}

fn row_tokens(
    tokens: &mut Tokens,
    agent: &Agent,
    show: Show,
    nested: bool,
    branch: Option<&str>,
    header: &str,
    now: u64,
) {
    let indent = if nested { INDENT } else { "" };
    let logo = vendor(&agent.vendor).map(|(logo, _)| format!("{indent}{logo}"));
    let title = trim_group_prefix(&agent.title, header);
    let lead = show
        .lead(now)
        .map_or_else(String::new, |lead| format!("{lead} "));
    let prefix = branch.unwrap_or(if nested { NESTED_INDENT } else { "" });
    let title = (!title.is_empty()).then(|| format!("{prefix}{lead}{title}"));

    for state in Show::BY_PRIORITY {
        let current = state == show;
        let name = state.name();
        tokens.insert(
            format!("state_{name}"),
            current.then(|| show.glyph().to_owned()),
        );
        tokens.insert(format!("title_{name}"), title.clone().filter(|_| current));
    }
    let logo_slot = match show {
        Show::Working => "logo_working",
        Show::IdleStale => "logo_stale",
        _ => "logo",
    };
    for slot in ["logo", "logo_working", "logo_stale"] {
        tokens.insert(slot.to_owned(), logo.clone().filter(|_| slot == logo_slot));
    }
}

fn space_tokens(agents: &[Agent], spaces: &Spaces, shows: &HashMap<&str, Show>) -> Picture {
    let ids: BTreeSet<&str> = spaces
        .labels
        .keys()
        .chain(agents.iter().map(|agent| &agent.workspace))
        .map(String::as_str)
        .filter(|id| !id.is_empty())
        .collect();
    ids.into_iter()
        .map(|id| {
            let members: Vec<&Agent> = agents
                .iter()
                .filter(|agent| agent.workspace == id)
                .collect();
            let lead = Show::BY_PRIORITY.into_iter().find_map(|show| {
                let agent = members
                    .iter()
                    .find(|agent| shows[agent.pane.as_str()] == show)?;
                Some((show, agent.vendor.as_str()))
            });

            let mut tokens: Tokens = [
                "blocked",
                "done",
                "idle",
                "unknown",
                "none",
                "working_other",
            ]
            .iter()
            .map(|name| format!("space_{name}"))
            .chain(
                SPACE_WORKING_VENDORS
                    .iter()
                    .map(|name| format!("space_working_{name}")),
            )
            .chain(
                SPACE_LOGO_VENDORS
                    .iter()
                    .map(|name| format!("space_logo_{name}")),
            )
            .map(|name| (name, None))
            .collect();
            let (mark, glyph) = match lead {
                None => ("none".to_owned(), "◦"),
                Some((Show::Working, vendor)) if SPACE_WORKING_VENDORS.contains(&vendor) => {
                    (format!("working_{vendor}"), Show::Working.glyph())
                }
                Some((Show::Working, _)) => ("working_other".to_owned(), Show::Working.glyph()),
                Some((show @ (Show::IdleFresh | Show::IdleStale), _)) => {
                    ("idle".to_owned(), show.glyph())
                }
                Some((show, _)) => (show.name().to_owned(), show.glyph()),
            };
            tokens.insert(format!("space_{mark}"), Some(glyph.to_owned()));
            tokens.insert("space_label".to_owned(), Some(spaces.label(id).to_owned()));

            let mut seen = HashSet::new();
            let mut others = Vec::new();
            for name in members.iter().map(|agent| agent.vendor.as_str()) {
                if name.is_empty() || !seen.insert(name) {
                    continue;
                }
                let label = vendor(name)
                    .map_or_else(|| name.to_owned(), |(logo, _)| format!("{logo} {name}"));
                if SPACE_LOGO_VENDORS.contains(&name) {
                    tokens.insert(format!("space_logo_{name}"), Some(label));
                } else {
                    others.push(label);
                }
            }
            tokens.insert(
                "space_logo_other".to_owned(),
                (!others.is_empty()).then(|| others.join(" ")),
            );
            (id.to_owned(), tokens)
        })
        .collect()
}

fn vendor(agent: &str) -> Option<(&'static str, &'static str)> {
    VENDORS
        .iter()
        .find(|(name, ..)| *name == agent)
        .map(|(_, logo, display)| (*logo, *display))
}

fn strip_vendor_pulse(title: &str) -> &str {
    let pulse = || {
        let rest = title.strip_prefix('[')?.trim_start();
        let rest = rest.strip_prefix(['!', '.', '·'])?.trim_start();
        Some(rest.strip_prefix(']')?.trim_start())
    };
    pulse().unwrap_or(title)
}

fn agent_title(kind: &str, title: &str, cwd: &str, home: &str) -> String {
    let writes_own_title = matches!(kind, "claude" | "grok");
    if title.is_empty() || location_only(title, cwd, home, !writes_own_title) {
        return vendor(kind)
            .map_or(title, |(_, display)| display)
            .to_owned();
    }
    title.to_owned()
}

fn location_only(title: &str, cwd: &str, home: &str, allow_basename: bool) -> bool {
    if cwd.is_empty() {
        return false;
    }
    let names_directory = |text: &str| {
        text == cwd
            || cwd.strip_prefix(home).is_some_and(|rest| {
                !home.is_empty()
                    && (rest.is_empty() || rest.starts_with('/'))
                    && text.strip_prefix('~') == Some(rest)
            })
    };
    names_directory(title)
        || (allow_basename && cwd.rsplit('/').next() == Some(title))
        || title
            .split_once(": ")
            .is_some_and(|(place, _)| names_directory(place))
}

fn trim_group_prefix<'a>(title: &'a str, label: &str) -> &'a str {
    let rest = || {
        let rest = title.strip_prefix(label).filter(|_| !label.is_empty())?;
        let mark = rest.trim_start();
        if let Some(rest) = mark.strip_prefix(['·', '・', '‧', '|', '»']) {
            return Some(rest);
        }
        let after = mark.strip_prefix(':').or_else(|| {
            mark.strip_prefix(['-', '—', '–'])
                .filter(|_| rest.starts_with(char::is_whitespace))
        })?;
        after.starts_with(char::is_whitespace).then_some(after)
    };
    rest()
        .map(str::trim)
        .filter(|rest| !rest.is_empty())
        .unwrap_or(title)
}

#[cfg(test)]
mod tests {
    use super::{Agent, Drawing, Frame, Spaces, trim_group_prefix};
    use serde_json::{Value, json};

    const MIN: u64 = 60_000;

    fn agent(pane: &str, workspace: &str, status: &str) -> Value {
        json!({
            "agent": "claude", "pane_id": pane, "workspace_id": workspace, "tab_id": pane,
            "terminal_id": format!("t-{pane}"), "agent_status": status, "title": "fix it",
            "cwd": "/x",
        })
    }

    fn draw(frame: &mut Frame, agents: &[Value], spaces: &[Value], now: u64) -> Drawing {
        let agents: Vec<Agent> = agents
            .iter()
            .filter_map(|agent| Agent::parse(agent, "/home/u"))
            .collect();
        frame.follow_moves(&agents);
        frame.draw(&agents, &Spaces::parse(spaces), now)
    }

    fn state(drawing: &Drawing, pane: &str) -> String {
        let shown = drawing.panes[pane]
            .iter()
            .find(|(name, value)| name.starts_with("state_") && value.is_some());
        shown.unwrap().0["state_".len()..].to_owned()
    }

    #[test]
    fn finished_turn_stays_marked_until_looked_at() {
        let mut frame = Frame::default();
        let mut at = |status: &str, focused: bool, now: u64| {
            let mut agent = agent("p", "w", status);
            agent["focused"] = focused.into();
            state(&draw(&mut frame, &[agent], &[], now), "p")
        };
        assert_eq!(at("working", false, 10_000), "working");
        assert_eq!(at("idle", false, 11_000), "working");
        assert_eq!(at("idle", false, 13_000), "done");
        assert_eq!(at("idle", false, 60 * MIN), "done");
        assert_eq!(at("idle", true, 60 * MIN), "idle");
        assert_eq!(at("idle", false, 200 * MIN), "idle_stale");
    }

    #[test]
    fn question_is_held_unless_it_came_before_any_work() {
        let mut frame = Frame::default();
        let mut at = |status: &str, now: u64| {
            state(&draw(&mut frame, &[agent("p", "w", status)], &[], now), "p")
        };
        assert_eq!(at("blocked", 1000), "blocked");
        assert_eq!(at("idle", 2000), "idle");
        assert_eq!(at("working", 3000), "working");
        assert_eq!(at("blocked", 4000), "blocked");
        assert_eq!(at("idle", 9000), "blocked");
        assert_eq!(at("working", 10_000), "working");
    }

    #[test]
    fn marks_outlive_the_daemon() {
        let mut waiting = agent("p", "w", "idle");
        waiting["tokens"] = json!({"state_blocked": "x"});
        let drawing = draw(&mut Frame::default(), &[waiting], &[], 1000);
        assert_eq!(state(&drawing, "p"), "blocked");
    }

    #[test]
    fn worktrees_hang_off_their_repo() {
        let space = |id: &str, repo: &str, linked: bool| {
            json!({"workspace_id": id, "label": format!("L{id}"), "worktree": {
                "repo_key": repo, "repo_name": repo, "is_linked_worktree": linked,
            }})
        };
        let spaces = [
            space("main", "r", false),
            space("w1", "r", true),
            space("w2", "r", true),
            space("o1", "gone", true),
            space("o2", "gone", true),
        ];
        let agents = ["o1", "w1", "main", "w2", "o2"].map(|id| agent(id, id, "idle"));
        let activity = json!({"main": 50 * MIN, "w1": 90 * MIN, "w2": 80 * MIN, "o1": 20 * MIN});
        let drawing = draw(&mut Frame::restore(&activity), &agents, &spaces, 100 * MIN);
        let token = |pane: &str, name: &str| drawing.panes[pane][name].clone().unwrap_or_default();

        assert_eq!(token("main", "group"), "Lmain");
        assert_eq!(token("w1", "group"), "Lw1");
        assert_eq!(token("main", "title_idle"), "fix it");
        assert_eq!(
            token("w1", "title_idle_fresh"),
            "\u{200b}  ├─ \u{f418} fix it"
        );
        assert_eq!(token("w2", "title_idle"), "\u{200b}  └─ \u{f418} fix it");
        assert_eq!(token("o1", "title_idle"), "├─ \u{f418} fix it");
        assert_eq!(token("o1", "group_parent"), "gone");
        assert_eq!(token("o2", "group_parent"), "");
        assert_eq!(token("main", "gap"), "");
        assert_eq!(token("w2", "gap"), "\u{200b}");
        assert!(token("main", "ws_key") > token("w1", "ws_key"));
        assert!(token("w2", "ws_key") > token("o1", "ws_key"));
    }

    #[test]
    fn every_agent_names_its_space() {
        let agents = ["a", "b"].map(|pane| agent(pane, "w", "idle"));
        let spaces = [json!({"workspace_id": "w", "label": "api"})];
        let drawing = draw(&mut Frame::default(), &agents, &spaces, 1000);
        for pane in ["a", "b"] {
            assert_eq!(drawing.panes[pane]["group"].as_deref(), Some("api"));
            assert_eq!(drawing.panes[pane]["title_idle"].as_deref(), Some("fix it"));
        }
    }

    #[test]
    fn panes_of_one_tab_hang_off_the_first() {
        let agents = [("a", "t"), ("b", "t"), ("c", "t"), ("d", "other")].map(|(pane, tab)| {
            let mut agent = agent(pane, "w", "idle");
            agent["tab_id"] = tab.into();
            agent
        });
        let activity = json!({"a": 9 * MIN, "b": 8 * MIN, "c": 7 * MIN});
        let drawing = draw(&mut Frame::restore(&activity), &agents, &[], 100 * MIN);
        let title = |pane: &str| drawing.panes[pane]["title_idle"].clone().unwrap();
        assert_eq!(title("a"), "fix it");
        assert_eq!(title("b"), "├─ fix it");
        assert_eq!(title("c"), "└─ fix it");
        assert_eq!(title("d"), "fix it");
    }

    #[test]
    fn moved_pane_keeps_its_memory() {
        let mut frame = Frame::default();
        draw(&mut frame, &[agent("old", "w", "working")], &[], 1000);
        let mut moved = agent("new", "v", "idle");
        moved["terminal_id"] = "t-old".into();
        let drawing = draw(&mut frame, &[moved], &[], 9000);
        assert_eq!(state(&drawing, "new"), "done");
    }

    #[test]
    fn title_does_not_repeat_its_group() {
        assert_eq!(trim_group_prefix("api - fix login", "api"), "fix login");
        assert_eq!(trim_group_prefix("api: fix login", "api"), "fix login");
        assert_eq!(trim_group_prefix("api-v2 rollout", "api"), "api-v2 rollout");
        assert_eq!(trim_group_prefix("api · ", "api"), "api · ");
    }
}
