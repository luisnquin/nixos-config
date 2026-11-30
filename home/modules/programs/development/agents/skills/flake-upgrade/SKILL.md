---
name: flake-upgrade
description: Upgrade nixpkgs, home-manager and nix-darwin in the current flake and deploy it on NixOS or nix-darwin. Covers pre-bump considerations, the build, bump breakages, the switch, a security audit and a news report against the user's config. Use when asked to upgrade or bump nixpkgs, home-manager or the system.
---

# Flake upgrade

## Preferences

Bleeding edge: newest rev of every input. Fix forward. Never pin back for a green build without asking.

## Detect

```
uname -s; hostname
for c in nixos darwin home; do nix eval --json ".#${c}Configurations" --apply builtins.attrNames 2>/dev/null; done
```

- The `nixosConfigurations` attr equal to `hostname` gets [NixOS](#nixos). A `darwinConfigurations` attr gets `references/darwin.md`.
- No match or several: ask.
- Darwin flake on a Linux machine: the attr is the ssh target.
  - `ssh <host> 'uname -s; hostname'` must print `Darwin` and the attr name.
  - The Mac's `~/.dotfiles` must have the same git origin as the local checkout.
- A darwin flake with `nixos-config-*` inputs consumes the NixOS repo: upgrade that one first.

## Before

Tell the user, then proceed. Stop only if a disruption applies.

- Uncommitted changes in this repo and in any consumed repo. Name the ones that are not yours.
- Pins, patches and local packages the bump may obsolete.
- Switch disruptions: NVIDIA driver change (reboot), Hyprland monitor rules (reload oops), pinentry change (gpg cache dropped), tailscaled plist change (a remote Mac drops off).
- Which inputs move, that sudo is needed, and that aarch64-darwin builds from source.
- Free space: `df -h /nix`. The build needs room for a second closure. Short on it: read `references/space.md` first.
- Stale inputs, by commit count (a lock date says nothing): `bash scripts/stale-inputs.sh`.
  - Skip plumbing inputs (`systems`, `flake-utils`, `flake-parts`).
  - Offer to refresh app inputs (ghostty, llm-agents, hyprdysmorphic, ...) that are at least 2 weeks or 50 commits behind, with the numbers. Ask, then bump only the ones picked.

## Rules

- `nix flake update <inputs...>`. `--update-input` is gone.
- Record the old revs from `flake.lock` first. A watcher may commit the new lock within seconds.
- Sudo passwords come from blindfold.
- Long commands go to a log with an in-band `echo "x:$?"`.
- Never pipe a running build into `| head` (it kills the build), and never `pkill -f "nix build"` over ssh (it matches its own shell).
- `ssh` to the Mac always exits 0 and has no Homebrew on PATH.
- Build with `--keep-going`. Fix breakages at their cause using `nix-triage` and `nix-patch`.

## NixOS

1. `nix flake update nixpkgs home-manager`, then `nix flake archive .` as the user. Root has no GitHub key for private `git+ssh` inputs.
2. Build. Keep the out-link: `--no-link` results were GC'd before the switch.
   ```
   nix build --keep-going --out-link /tmp/flake-up .#nixosConfigurations.<host>.config.system.build.toplevel \
     .#homeConfigurations.<user>.activationPackage > /tmp/flake-up.log 2>&1; echo "build:$?"
   ```
3. Switch system, then home, one at a time. The system switch does not deploy a standalone home config. `--sudo` and `sudo -v` fail without a TTY.
   ```
   sudo -S -p '' nixos-rebuild switch --flake .#<host> <<<"$SUDO_PASSWORD" > /tmp/flake-sys.log 2>&1; echo "sys:$?"
   home-manager switch --flake . > /tmp/flake-hm.log 2>&1; echo "hm:$?"
   ```
4. Verify and restart:
   - Check `readlink /run/current-system`, `home-manager generations | head -1`, and `systemctl [--user] --failed`.
   - Restart gpg-agent if pinentry changed.
   - Restart the daemons the compositor spawned (the clipboard watcher).
   - An NVIDIA bump needs a reboot.
   - `rm /tmp/flake-up`. It is a GC root until removed.

## After

Do the overlay review and the news report in `references/after.md`. A build failure: check `references/known-breakages.md` first.

## Rollback

- Edit only `rev`, `narHash` and `lastModified` in `flake.lock`. Get the hash from `nix flake metadata github:NixOS/nixpkgs/<rev> --json`.
- Or undo the config change and switch again.
