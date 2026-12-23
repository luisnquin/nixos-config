set -eu
bin=$1
t=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -rf "$t"' EXIT
export HOME="$t/home/" XDG_STATE_HOME="$t/state" CLAUDE_CONFIG_DIR="$t/claude" CODEX_HOME="$t/codex" STUB="$t"
here="$t/home/it's"
state="$XDG_STATE_HOME/agent-picker/recent"
mkdir -p "$here" "$t/home/a b" "$t/bin" "$CODEX_HOME"

cat >"$t/bin/winnow" <<'EOF'
#!/bin/sh
cat >"$STUB/rows"
reply=$(head -n 1 "$STUB/replies")
sed -i 1d "$STUB/replies"
[ "$reply" != abort ] || exit 130
key=$(echo "$reply" | cut -d'|' -f1) row=$(echo "$reply" | cut -d'|' -f2) query=$(echo "$reply" | cut -d'|' -f3)
case "$*" in *--print-query*) printf '%s\n%s\n' "$query" "$key" ;; esac
[ -n "$row" ] || exit 1
grep -m 1 -e "$row" "$STUB/rows"
EOF
printf '#!/bin/sh\n' | tee "$t/bin/claude" "$t/bin/codex" "$t/bin/pi" >"$t/bin/zoxide"
chmod +x "$t"/bin/*
export PATH="$t/bin:$PATH"

check() {
  want=$1
  shift
  printf '%s\n' "$@" >"$t/replies"
  got=$(cd "$here" && "$bin") || got="exit $?"
  [ "$got" = "$want" ] || { echo "replies: $*"; echo "want: $want"; echo "got:  $got"; cat "$t/rows"; exit 1; }
}

project="$CLAUDE_CONFIG_DIR/projects/$(printf %s "$here" | sed 's/[^a-zA-Z0-9]/-/g')"
mkdir -p "$project"
echo '{"type":"ai-title","aiTitle":"old \u001b[31mtitle"}' >"$project/one.jsonl"
printf '%s\n' '{"cut' '{"lastPrompt":"prompt"}' '{"aiTitle":"ai"}' '{"customTitle":"renamed"}' >"$project/two.jsonl"
echo '{"entrypoint":"sdk-cli","lastPrompt":"headless"}' >"$project/three.jsonl"
touch -d '2020-01-01' "$project/one.jsonl"
sqlite3 "$CODEX_HOME/state_9.sqlite" 'CREATE TABLE threads(id)'
sqlite3 "$CODEX_HOME/state_10.sqlite" "
  CREATE TABLE threads(id, name, preview, cwd, archived, source, attached_thread_parent_id, recency_at_ms);
  INSERT INTO threads VALUES
    ('cx', '', 'from codex', '$(printf %s "$here" | sed "s/'/''/g")', 0, 'cli', NULL, 1),
    ('elsewhere', '', 'other cwd', '/', 0, 'cli', NULL, 2);"

check pi '|^pi'
check 'exit 1' abort
check 'exit 1' '|^claude$' abort
check 'claude --resume two' '|^claude$' '|^↻ renamed'
[ "$(head -n 1 "$t/rows")" = new ]
check 'claude --resume one' '|^claude$' '|^↻ old'
if grep -e headless -e codex -e "$(printf '\033')\[31m" "$t/rows"; then exit 1; fi
check 'codex resume cx' '|^codex$' '|^↻'
[ "$(grep -c '^↻' "$t/rows")" = 1 ]
[ ! -e "$state" ]

check claude '|^claude$' '|^new$' '|◎'
if grep '^↻' "$t/rows"; then exit 1; fi
check "claude --add-dir ~/'a b'" '|^claude$' '|^new$' '||~/a b' '|a b'
check "claude --add-dir ~/'a b'" '|^claude$' '|^new$' 'ctrl-r|a b' '|^.*+ a b'
grep -q "	2:1	$t/home/a b\$" "$state"
check 'exit 1' '|^claude$' '|^new$' 'ctrl-d|a b' abort
[ "$(cat "$state")" = "$here	1" ]
rm "$project"/*
check claude '|^claude$' '|◎'
echo ok
