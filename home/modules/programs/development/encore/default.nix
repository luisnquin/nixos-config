{
  inputs,
  system,
  pkgs,
  lib,
  ...
}: let
  reaper = pkgs.writeShellApplication {
    name = "encore-daemon-reaper";
    runtimeInputs = with pkgs; [curl jq findutils coreutils];
    text = builtins.readFile ./daemon-reaper.sh;
  };
in {
  programs.encore = {
    enable = true;
    settings = {
      browser = "never";
    };
  };

  home.packages = [inputs.encore.packages.${system}.encore-beta];

  systemd.user = {
    services.encore-daemon-reaper = {
      Unit.Description = "Stop the Encore daemon when nothing uses it";
      Service = {
        Type = "oneshot";
        ExecStart = lib.getExe reaper;
      };
    };

    timers.encore-daemon-reaper = {
      Unit.Description = "Check for an unused Encore daemon";
      Timer = {
        OnStartupSec = "10m";
        OnUnitActiveSec = "10m";
      };
      Install.WantedBy = ["timers.target"];
    };
  };
}
