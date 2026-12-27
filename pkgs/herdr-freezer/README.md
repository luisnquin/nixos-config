# herdr-freezer

Freezes [herdr](https://github.com/ogulcancelik/herdr) agents for later and thaws
them where they left off. It also remembers what every pane was running, so
restarting the server does not cost you the thread.

A restart restores panes and their directories, but not what was in them. For an
agent pane herdr can do better — it persists the agent session id and replays
`claude --resume <uuid>` on restore — but only for sessions an agent integration
reported. Everything else, and every plain shell, is gone.

`herdr-freezer show` prints one line per pane: the resume invocation for an agent,
the last command line for a shell.

```
sample-app
  w2F:p4     ~/Projects/github.com/acme/sample-app
    codex resume 019a3f7c-2b41-7a10-9c55-2f0a1d8e4b33

.dotfiles (w2K)
  w2K:p1     ~/.dotfiles
    nix build .#nixosConfigurations.nyx.config.system.build.toplevel  (exit 1)
```

Pane ids survive a restart because herdr persists workspace ids and public pane
numbers, so the sheet still lines up with the panes you are looking at. A leading
`-` marks a pane herdr no longer has.

## Behaviour

- Agent panes are swept from the socket API on every pane and space event, and
  once on startup. The sweep records the agent and, when one was reported, the
  `agent_session` herdr itself resumes from.
- A resume line is only written for a session herdr vouched for: the source has
  to be `herdr:<agent>`, matching `agent_resume::plan` upstream. A session
  reported by a plugin under its own source is recorded but not turned into a
  command.
- An agent pane whose session was never reported still gets a line, marked
  `(no session recorded)` — knowing the pane held claude beats dropping it for
  want of an id. That marker means the agent's herdr integration is not
  installed, or its hook never fired.
- Agent wins over shell: a pane where you ran a shell and then launched claude
  comes back as claude.
- Shell commands come from `shell/hook.zsh`, because herdr has no "foreground
  command changed" event. Only zsh is covered.
- The finished command is reported back as a `$last` metadata token, so a sidebar
  row can show it. Nothing is reported while the command is still running — the
  tab name already tracks that, and for agent panes nothing is reported at all.
- Entries for panes herdr no longer knows about are kept for 7 days, then swept
  on the next event. That is what makes the sheet useful after a crash.

## Commands

| command | meaning |
| --- | --- |
| `herdr-freezer show` | print the sheet |
| `herdr-freezer show --json` | the same entries, unformatted |
| `herdr-freezer sync` | refresh from the socket API; also the event hook |
| `herdr-freezer thaw` | thaw the agents herdr restored but left typed, newest first |
| `herdr-freezer pick` | freeze some of the running agents for later, or thaw frozen ones |

`thaw` is the welcome screen the hub terminal opens once per boot. With
`session.resume_agents_on_restore`, herdr types each agent's resume line into
its pane but does not run it. The screen lists those spaces the way the sidebar
does, with each conversation's title. An agent in color thaws on Enter; one in
ice blue with a snowflake stays frozen, its line still typed. All of them start
in color, so Enter brings everything back; Space flips one and `a` flips all.
Thawing sends no prompt and focuses the first thawed space in herdr. Esc thaws
nothing. A pane whose prompt no longer shows its resume line is left alone.

`pick` (prefix+p in herdr) is the same screen for a session already underway. It
lists the spaces with running agents first, then the frozen ones. Each agent
shows its state, and what Enter will do once it is flipped, such as
`working → freeze`. Enter applies only what was flipped. To freeze an agent it
sends Ctrl+C, records the session and closes the pane, so a space that held
nothing else leaves the sidebar. Thawing opens a new space in the same folder and
resumes the conversation there. An agent that will not exit is left running, and
one herdr cannot resume is not listed.

A frozen agent stays listed until it runs again, however it was resumed. It is
not on the `thaw` screen, so a boot does not bring it back.

Freezing cuts a working agent off mid-step and drops text typed but not sent, so
those turn red when flipped. The `unsent draft` check only reads Claude's prompt.

Agents are picked one by one in both screens, including those that share a
space. If one could not be frozen or thawed, the screen says which and why, and
waits for Enter.

`preexec` and `precmd` are for the shell hook.

State lives in `$XDG_STATE_HOME/herdr-freezer/panes`, one JSON file per pane, so
concurrent writers never clobber each other. Frozen agents are in `frozen` beside
it, one file per session, and the 7-day sweep does not touch them.

## Sidebar

Rendering `$last` needs the token in herdr's own config, since the sidebar rows
are opt-in:

```toml
[ui.sidebar.agents]
rows = [["state_icon", "state_text"], ["terminal_title_stripped"], ["$last"]]
```

## Shell hook

`shell/hook.zsh` registers `preexec` and `precmd` from the installed plugin
directory. It prepends its `precmd` rather than appending: `$?` inside a precmd
function is the status of whatever ran before it, so an earlier hook would mask
the real exit code.
