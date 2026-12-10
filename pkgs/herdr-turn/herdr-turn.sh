state="${XDG_STATE_HOME:-$HOME/.local/state}/herdr-turn"

# A throwaway index keeps untracked files in the snapshot without touching the real one.
snapshot() {
  local idx
  idx=$(mktemp)
  cp "$(git -C "$1" rev-parse --path-format=absolute --git-path index)" "$idx" 2>/dev/null || true
  GIT_INDEX_FILE=$idx git -C "$1" add -A >/dev/null 2>&1
  GIT_INDEX_FILE=$idx git -C "$1" write-tree
  rm -f "$idx"
}

key() { printf '%s/%s-%s.json' "$state" "${HERDR_SESSION:-default}" "${1//[:\/]/_}"; }

case "${1:-}" in
mark)
  input=$(cat)
  [ -n "${HERDR_PANE_ID:-}" ] || exit 0
  cwd=$(jq -r '.cwd // empty' <<<"$input")
  root=$(git -C "${cwd:-$PWD}" rev-parse --show-toplevel 2>/dev/null) || exit 0
  tree=$(snapshot "$root")
  mkdir -p "$state"
  jq -n --arg root "$root" --arg tree "$tree" --arg at "$(date +%s)" \
    --arg prompt "$(jq -r '.prompt // ""' <<<"$input" | head -c 300)" \
    '{root: $root, tree: $tree, at: ($at | tonumber), prompt: $prompt}' >"$(key "$HERDR_PANE_ID")"
  ;;
show)
  file=$(key "${HERDR_ACTIVE_PANE_ID:?}")
  {
    if [ ! -f "$file" ]; then
      echo "no turn recorded for this pane (agent prompt in a git repo needed)"
    else
      root=$(jq -r .root "$file")
      tree=$(jq -r .tree "$file")
      at=$(jq -r .at "$file")
      now=$(snapshot "$root")
      printf '\e[1m%s\e[0m  \e[2m%s min ago\e[0m\n\e[2m> %s\e[0m\n\n' \
        "$root" "$((($(date +%s) - at) / 60))" "$(jq -r .prompt "$file" | head -n 3)"
      if [ "$tree" = "$now" ]; then
        echo "nothing changed since the last prompt"
      else
        git -C "$root" -c color.ui=always diff --stat "$tree" "$now"
        echo
        git -C "$root" -c color.ui=always diff "$tree" "$now"
      fi
    fi
  } | less -R -+F
  ;;
*)
  echo "usage: herdr-turn mark|show" >&2
  exit 2
  ;;
esac
