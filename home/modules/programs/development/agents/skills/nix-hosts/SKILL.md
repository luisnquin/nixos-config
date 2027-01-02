---
name: nix-hosts
description: The user's Nix repos and hosts (nyx, chimera, rose), how each deploys and what breaks. Read with ship, nix-layout, nix-rebuild, nix-upgrade or cleanup-disk.
---

# Nix hosts

| Host | Repo | Layout | Deploy |
|---|---|---|---|
| nyx (local, NixOS, nvidia) | `~/.dotfiles` (`luisnquin/nixos-config`) | split config | system and home separately |
| chimera (rpi5, aarch64) | rpi5-config | dendritic | remote NixOS, builds on the Pi |
| rose (Mac) | darwin-config | dendritic | remote darwin, builds on rose |

Other dendritic repos: jetson-config, mobile-config. Project flakes go in their own repo.

## nyx

- Not a template for other repos. `flake.toml` holds user and host metadata.
- `pkgs/` and `overlays/` are flakes consumed by darwin-config as
  `nixos-config-pkgs` and `nixos-config-overlays`. Never copy an overlay patch
  into darwin-config.
- `nyx update` runs both switches, for the user. Agents run them one at a time:
  ```sh
  nix flake archive .     # after an input bump; root has no key for private git+ssh inputs
  printf '%s\n' "$SUDO_PASSWORD" | sudo -S -p '' nixos-rebuild switch --flake .#nyx > /tmp/sys.log 2>&1; echo "sys:$?"
  home-manager switch --flake . > /tmp/hm.log 2>&1; echo "hm:$?"
  ```
- A watcher auto-commits `flake.lock` seconds after `nix flake update`.
- Never change the HDMI mode live; it oopses nvidia-modeset. Config-only reloads.

## chimera

```sh
printf '%s\n' "$CHIMERA_SUDO_PASSWORD" | nixos-rebuild switch --flake .#chimera \
  --build-host chimera --target-host chimera --sudo --ask-sudo-password \
  > /tmp/chimera.log 2>&1; echo "chimera:$?"
```

Never build its aarch64 closure on nyx.

## rose

- Builds from `~/.dotfiles` on rose, a mirror of darwin-config. lsyncd rarely runs:
  ```sh
  pgrep lsyncd || rsync -az --delete --no-owner --no-group \
    --exclude='.claude/' --exclude='.direnv/' --exclude='orbit/' \
    --exclude='result' --exclude='result-*' \
    ~/Projects/github.com/luisnquin/darwin-config/ rose:.dotfiles/
  ```
- A nyx `pkgs/` change is invisible to rose until pushed and
  `nix flake update nixos-config-pkgs`. To iterate without that:
  ```sh
  rsync -a --delete --exclude target --exclude result ~/.dotfiles/pkgs/ rose:build/nixos-pkgs/
  ssh rose 'cd ~/build/nixos-pkgs && nix build --no-link --print-out-paths ".#<pkg>"; echo "b:$?"'
  ```
- Switch with `darwin-rebuild switch --flake .#rose`, detached. A changed
  tailscaled plist drops rose off the network: the user switches at the console.

## Pins

Read with ship. "Bump" or "bump my dotfiles" means `~/.dotfiles`, commit included.

- Find every consumer of a repo:
  `rg -n '<owner>/<repo>' ~/.dotfiles/flake.nix ~/Projects/github.com/*/*/flake.nix`.
- `0xc000022070/skills` is not a flake input. Its `rev` and `sha256` are in
  `home/modules/programs/development/agents/skills.nix`; a new skill also goes in
  that `plugins` list. Hash:
  `nix run nixpkgs#nix-prefetch-github -- 0xc000022070 skills --rev <rev>`.
  A skills change needs only the home-manager switch.

## Disk

Read with cleanup-disk. `all` means nyx, rose and chimera. Skip rose-rex,
thompson, turing and phones unless named.

- nyx: `/nix`, `/home` and `/tmp` share the disk at `/persist`. Measure
  with the cleanup-disk snippet.
  - Usual wins: `~/.local/share/target`, `~/.gradle/caches`, `~/.cache/*-target`.
  - Emulators run on rose only, so AVDs and system images here are dead weight.
    Gradle still uses the SDK.
  - Keep `/persist/tmp/nix-builds` and `~/.local/state/dandelion/gcroots`.
  - Not `nyx clean`: it drops all rollback, docker volumes and every project's
    build output. Persisting less of `/home` was measured and rejected.
- rose: `roomy-cleanup` acts under 40G free on either disk; logs in
  `~/Library/Logs/roomy-cleanup.log` and `/var/log/roomy-gc.log`. For the store use
  `sudo roomy-gc`; plain GC aborts on dead `.app` bundles.
  - Caches and projects are on `/ext` (USB), so clearing them does not help the
    internal disk. DerivedData: `/ext/cache/xcode/derived-data`.
  - `~/android-staged`, `~/Projects`, `~/squad` and `~/qa` lead to `/ext`.
  - Check devices with `phone` before touching simulators or the base AVD.
- chimera: `nix-gc` daily, 10% used. Nothing to do.

## Upgrades

- Darwin: bump `nixpkgs nix-darwin home-manager`, then `nixos-config-overlays
  nixos-config-pkgs`. Upgrade nyx first.
- Switch disruptions: NVIDIA driver (reboot), Hyprland monitor rules (reload
  oops), pinentry (restart gpg-agent), tailscaled plist (rose drops off). The
  clipboard watcher keeps its old binary until restarted.
- Known breakages:
  - patch no longer applies: codex, lazygit, tmux;
  - removed options: `preservation` initrd, zen `enableGnomeExtensions`, avahi `settings.*`;
  - override drift: waybar meson flags, codex OpenSSL, rusqlite under `cargoUseSystemLibs`;
  - darwin: the qh3 pin for pymobiledevice3, the minisim swiftpm2nix and Swift SDK, `/bin/ps` denied in the sandbox;
  - `stdenv.isLinux is deprecated` comes from inputs; ignore it.
