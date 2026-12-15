{
  host,
  lib,
  ...
}: {
  services.battery-notifier = {
    enable = host.isLaptop;
    settings = {
      interval_ms = 1500;
      reminder.threshold = host.batteryThreshold / 2;
      warn.threshold = 15;
      threat.threshold = 5;
    };
  };

  systemd.user.services.battery-notifier = lib.mkIf host.isLaptop {
    Service.Environment = ["RUST_LOG=battery_notifier=warn"];
  };
}
