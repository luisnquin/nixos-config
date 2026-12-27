{
  config,
  lib,
  pkgs,
  ...
}: {
  programs.hyprdrop.drops.herdr = {
    key = "SUPER + J";
    ghosttyFlags = [
      "--keybind=clear"
      "--keybind=ctrl+shift+c=copy_to_clipboard"
      "--keybind=ctrl+shift+v=paste_from_clipboard"
    ];
    session = pkgs.writeShellScript "herdr-scratchpad-session" ''
      export ZDOTDIR=${lib.escapeShellArg config.programs.zsh.dotDir}
      systemctl --user start herdr-hub.service || true
      # The runtime dir is a tmpfs, so the welcome menu shows once per boot.
      welcomed="$XDG_RUNTIME_DIR/herdr-freezer-welcomed"
      if [ ! -e "$welcomed" ]; then
        touch "$welcomed"
        HERDR_SESSION=hub ${lib.getExe pkgs.herdr-freezer} thaw || true
      fi
      exec ${lib.getExe pkgs.herdr} --session hub
    '';
  };
}
