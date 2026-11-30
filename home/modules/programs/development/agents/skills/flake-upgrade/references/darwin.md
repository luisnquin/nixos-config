# Darwin

Bump locally; build and switch on the Mac. Darwin closures do not evaluate on Linux.

1. Update `nixpkgs nix-darwin home-manager` together, then `nixos-config-overlays nixos-config-pkgs`. The `nixos-config-*` inputs only see the remote.
2. `nix eval --raw .#darwinConfigurations.<host>.config.system.build.toplevel.drvPath` catches removed options.
3. Sync the Mac's `~/.dotfiles` with rsync. lsyncd is usually dead, and a stale tree builds the old config and still succeeds.
   - md5 the changed files on both sides.
   - `git add` new files.
   - For a local NixOS-repo fix, `--override-input nixos-config-overlays path:...` works. The `?dir=pkgs` override hung, so edit `flake.nix` on the Mac instead.
4. `ssh <host> 'cd ~/.dotfiles && darwin-rebuild build --flake .#<host> > /tmp/flake-up.log 2>&1; echo "build:$?"'`
5. Check whether the switch is safe remotely: `diff -rq /run/current-system/Library/LaunchDaemons result/Library/LaunchDaemons`. A changed tailscaled plist means the user switches at the console.
6. Switch detached, piping the password into the detached sudo. Sudo timestamps are per-tty, and a foreground switch has cut the Mac off.
   ```
   printf '%s\n' "$SUDO_PASSWORD" | ssh <host> 'cd ~/.dotfiles && (sudo -S -p "" nohup darwin-rebuild switch --flake .#<host> > /tmp/switch.log 2>&1 < /dev/stdin &)'
   ```
   Poll `pgrep -f "darwin-rebuild switch"`, then grep the log for `error`.
7. Verify the changed thing, not the generation number. An interrupted activation leaves the old launchd daemons, and a reboot does not re-run it.
   - Finish it with `sudo /nix/var/nix/profiles/system/activate`.
   - Menu bar apps that misbehave: `pkill -x`, then `open -n -a`.
   - Low disk: `sudo roomy-gc`.
   - `rm ~/.dotfiles/result` on the Mac; the build link is a GC root.
