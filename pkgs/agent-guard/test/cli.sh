set -eu
guard=$1
export HOME=$PWD/cli-home CLAUDE_CONFIG_DIR=$PWD/cli-config
mkdir -p "$HOME" "$CLAUDE_CONFIG_DIR"

expect() {
  got=$(printf '%s' "$3" | "$guard" "$2" 2>&1) || got="exit $? $got"
  case $got in
    $1) ;;
    *) printf 'FAIL %s\n  want %s\n  got  %s\n' "$3" "$1" "$got"; exit 1 ;;
  esac
}

mail='{"tool_name":"mcp__x__send","tool_input":{"to":[{"a":"see Me\u0040example.com"}]}}'
expect '' claude "$mail"
printf '{"oauthAccount":{"emailAddress":"me@example.com"}}' > "$CLAUDE_CONFIG_DIR/.claude.json"
expect '*"ask"*' claude "$mail"
expect '*"ask"*' claude '{"tool_name":"WebFetch","tool_input":{"url":"https://x/?q=me%40example.com"}}'
expect '' codex "$mail"
expect '' claude '{"tool_name":"Bash","tool_input":{"command":"ls"}}'
expect '*"deny"*' claude '{"tool_name":"Bash","cwd":"/","tool_input":{"command":"echo \"a\"\npkill x"}}'
expect '*"deny"*' claude '{"tool_name":"Grep","cwd":"/","tool_input":{"pattern":"x"}}'

export GIT_CONFIG_GLOBAL=/dev/null XDG_STATE_HOME=$PWD/cli-state
mkdir -p "$XDG_STATE_HOME" "$PWD/cli-repo"
repo=$PWD/cli-repo
g() { git -C "$repo" -c user.name=t -c user.email=t@example.com "$@"; }
event() { printf '{"tool_name":"Bash","cwd":"%s","tool_input":{"command":"%s"}}' "$repo" "$1"; }
g init -q
echo one > "$repo/f"
g add f
g commit -qm one
expect '' claude "$(event 'git checkout -- f')"
echo staged > "$repo/f"
g add f
echo edited > "$repo/f"
expect '' claude "$(event 'git status')"
expect '*"deny"*' claude "$(event 'git checkout -- f; pkill x')"
[ ! -e "$XDG_STATE_HOME/agent-guard" ]
expect '*"ask"*"additionalContext"*' claude "$(event 'git reset --hard # me@example.com')"
for agent in claude codex; do
  expect '{"hookSpecificOutput":{"hookEventName":"PreToolUse","additionalContext":"*saved first as *"}}' "$agent" "$(event 'git checkout HEAD -- f')"
done
[ "$(cat "$repo/f")" = edited ]
[ -z "$(g stash list)" ]
g checkout -q HEAD -- f
hash=$(tail -n 1 "$XDG_STATE_HOME/agent-guard/snapshots.jsonl" | grep -o '"snapshot":"[0-9a-f]*"' | cut -d'"' -f4)
g checkout -q "$hash" -- f
[ "$(cat "$repo/f")" = edited ]
[ "$(g show "$hash^2:f")" = staged ]
[ "$(wc -l < "$XDG_STATE_HOME/agent-guard/snapshots.jsonl")" -eq 3 ]
expect '*could not snapshot*' claude '{"tool_name":"Bash","cwd":"/","tool_input":{"command":"git reset --hard"}}'
g reset -q --hard
g branch -m first
g checkout -q --orphan other
echo two > "$repo/f"
g commit -qam two
g cherry-pick first > /dev/null 2>&1 || true
expect '*could not snapshot*' codex "$(event 'git checkout --theirs f')"

expect '' claude '{"tool_name":"Bash","tool_input":{"command":"while :; do sleep 1; done","run_in_background":true}}'
expect 'exit 1 *' claude 'not json'
printf '{"oauth' > "$CLAUDE_CONFIG_DIR/.claude.json"
expect 'exit 1 *' claude "$mail"
expect '*"deny"*' claude '{"tool_name":"Bash","tool_input":{"command":"pkill x"}}'
echo ok
