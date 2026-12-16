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
expect '' claude '{"tool_name":"Bash","tool_input":{"command":"while :; do sleep 1; done","run_in_background":true}}'
expect 'exit 1 *' claude 'not json'
printf '{"oauth' > "$CLAUDE_CONFIG_DIR/.claude.json"
expect 'exit 1 *' claude "$mail"
expect '*"deny"*' claude '{"tool_name":"Bash","tool_input":{"command":"pkill x"}}'
echo ok
