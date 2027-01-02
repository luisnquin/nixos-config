{
  config,
  pkgs,
  lib,
  ...
}: let
  hubUp = pkgs.writeShellApplication {
    name = "herdr-hub-up";
    runtimeInputs = with pkgs; [herdr gnugrep];
    text = ''
      status=$(herdr --session hub status server)
      grep -q '^status: running' <<<"$status"
    '';
  };

  hubReady = pkgs.writeShellApplication {
    name = "herdr-hub-ready";
    runtimeInputs = [hubUp pkgs.coreutils];
    text = ''
      for _ in $(seq 100); do
        herdr-hub-up && exit 0
        sleep 0.1
      done
      exit 1
    '';
  };
in {
  systemd.user.services.herdr-hub = {
    Unit = {
      Description = "herdr hub server";
      X-SwitchMethod = "keep-old";
    };

    Service = {
      ExecCondition = "${pkgs.runtimeShell} -c '! ${lib.getExe hubUp}'";
      ExecStart = "${lib.getExe pkgs.herdr} server";
      ExecStartPost = lib.getExe hubReady;
      WorkingDirectory = "%h";
      Environment = [
        "HERDR_SESSION=hub"
        "ZDOTDIR=${config.programs.zsh.dotDir}"
        "WAYLAND_DISPLAY=wayland-1"
        "DISPLAY=:0"
        "TMUX_TMPDIR=%t"
      ];
      Restart = "on-failure";
      RestartSec = 2;
    };

    Install.WantedBy = ["default.target"];
  };
}
