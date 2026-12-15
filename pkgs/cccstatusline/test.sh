set -euo pipefail

bin=$(realpath "$1")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME=$tmp GIT_CONFIG_GLOBAL=/dev/null GIT_CEILING_DIRECTORIES=$tmp
unset XDG_CACHE_HOME
git init -q -b feature/long-branch-name "$tmp/repo"
git -C "$tmp/repo" -c user.name=t -c user.email=t commit -q --allow-empty -m x
printf 'a\nb\n' >"$tmp/repo/f"
git -C "$tmp/repo" add f

check() {
  local payload actual
  payload='{"cwd":"'$tmp/$2'","model":{"display_name":"Opus 5.5 (1M context)"},"context_window":{"context_window_size":200000,"used_percentage":38,"current_usage":{"input_tokens":5000,"output_tokens":9,"cache_creation_input_tokens":0,"cache_read_input_tokens":70000}},"rate_limits":{"five_hour":{"used_percentage":24.25},"seven_day":{"used_percentage":41}}}'
  actual=$(COLUMNS=$1 "$bin" <<<"$payload" | sed 's/\xc2\xa0/ /g; s/\x1b\[[0-9]*m//g')
  [[ $actual == "$3" ]] || {
    printf 'width %s in %s\nexpected:\n%s\nactual:\n%s\n' "$1" "$2" "$3" "$actual" >&2
    exit 1
  }
}

check 160 repo 'Model: Opus 5.5 | Context: [██████░░░░░░░░░░] 75k/200k (38%)                                                           ⎇ feature/long-branch-name | (+2,-0)
5h: 24.3% | Weekly: 41.0%'
check 90 repo 'Opus 5.5 | 38.0%                                             feature/lon... | (+2,-0)
5h: 24.3% | Weekly: 41.0%'
check 90 . 'Opus 5.5 | 38.0%                                                  ⎇ no git | (no git)
5h: 24.3% | Weekly: 41.0%'
check 30 repo 'Opus 5.5 | 38.0%featur...
5h: 24.3% | Weekly: 41.0%'
if "$bin" <<<'[]' 2>/dev/null; then exit 1; fi

usage() {
  "$bin" <<<"$1" | sed 's/\xc2\xa0/ /g; s/\x1b\[[0-9]*m//g; 1d'
}

expect() {
  [[ $2 == "$1" ]] || {
    printf 'expected: %s\nactual: %s\n' "$1" "$2" >&2
    exit 1
  }
}

reset=$(($(date +%s) + 3600))
limits() {
  printf '{"transcript_path":"%s","rate_limits":{"five_hour":{"used_percentage":%s,"resets_at":%s},"seven_day":{"used_percentage":7,"resets_at":%s}}}' "$tmp/$1" "$2" "$reset" "$reset"
}
replied() {
  printf '{"type":"assistant","timestamp":"%s","message":{"stop_reason":"end_turn","usage":{"input_tokens":1}}}\n' "$(date -u -d "$2" +%FT%T.000Z)" >"$tmp/$1"
}
replied active now
replied idle '1 hour ago'

expect '' "$(usage '{}')"
expect '5h: 33.0% | Weekly: 7.0%' "$(usage "$(limits active 33)")"
expect '5h: 33.0% | Weekly: 7.0%' "$(usage '{}')"
expect '5h: 33.0% | Weekly: 7.0%' "$(usage "$(limits idle 20)")"
expect '5h: 33.0% | Weekly: 7.0%' "$(usage '{}')"
reset=$(($(date +%s) - 1))
usage "$(limits active 90)" >/dev/null
expect '' "$(usage '{}')"
