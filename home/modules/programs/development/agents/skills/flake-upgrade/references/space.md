# Space

- Dry run first: `nix-collect-garbage --delete-older-than <N>d --dry-run` prunes nothing, generations included.
- Two collectors. Root's gc walks only `/nix/var/nix/profiles`; home-manager generations live in `~/.local/state/nix/profiles` and need the user's gc. Count both before blaming either.
- Find what pins the store: `nix-store --gc --print-roots | grep -v -e '^/proc' -e censored`. Look for stale `result` links, `.direnv` dirs and old out-links.
- Biggest closures: `nix path-info -S <root>`.
- Mac: `sudo roomy-gc`.
- Deleting generations removes rollback targets. Ask before.
