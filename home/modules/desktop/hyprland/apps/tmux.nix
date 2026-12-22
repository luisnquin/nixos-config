{
  pkgs,
  lib,
  ...
}: {
  programs.hyprdrop.drops.tmux = {
    key = "SUPER + K";
    session = pkgs.writeShellScript "tmux-drop-session" ''
      export TMUX_TMPDIR="$XDG_RUNTIME_DIR"
      systemctl --user start tmux.service || true
      exec ${lib.getExe pkgs.tmux} new-session -A -s drop
    '';
  };
}
