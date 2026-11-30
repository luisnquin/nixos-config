# Known breakages

- **Patch no longer applies** (codex, lazygit, tmux): rebase it or gate it on the version.
- **Removed options** (`preservation` initrd, zen `enableGnomeExtensions`, avahi `settings.*`): bump the owning input first.
- **Override drift** (waybar meson flags, codex OpenSSL, rusqlite under `cargoUseSystemLibs`): re-check every override against the new upstream expression.
- **Darwin:** the qh3 pin for pymobiledevice3, the minisim swiftpm2nix and Swift SDK, `/bin/ps` denied in the sandbox.
- `stdenv.isLinux is deprecated` comes from inputs; ignore it.
