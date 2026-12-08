{pkgs, ...}: {
  environment.systemPackages = [pkgs.systemctl-tui];

  systemd.services.debug-shell.enable = false;

  systemd.settings.Manager = {
    DefaultTimeoutStopSec = "15s";
  };

  services.journald.settings.Journal = {
    Storage = "persistent";
    SystemMaxUse = "500M";
  };
}
