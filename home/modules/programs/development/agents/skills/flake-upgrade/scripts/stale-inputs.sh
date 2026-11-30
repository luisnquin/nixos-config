#!/usr/bin/env bash
# Prints: input, commits behind, date of the oldest missing commit.
set -euo pipefail
jq -r '.nodes as $n | $n.root.inputs | to_entries[] | .value as $k
  | $n[if ($k|type)=="array" then $k[-1] else $k end] as $x | select($x.locked.type=="github")
  | [.key, $x.locked.owner, $x.locked.repo, $x.locked.rev, ($x.original.ref // "HEAD")] | @tsv' "${1:-flake.lock}" |
while IFS=$'\t' read -r name owner repo rev ref; do
  gh api "repos/$owner/$repo/compare/$rev...$ref" \
    --jq "[\"$name\", .ahead_by, (.commits[0].commit.committer.date // \"-\")[:10]] | @tsv"
done | sort -t$'\t' -k2 -nr
