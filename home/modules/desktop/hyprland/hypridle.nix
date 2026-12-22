{
  pkgs,
  lib,
  ...
}: {
  services.hypridle = {
    enable = true;
    settings.listener = [
      {
        timeout = 3600;
        on-timeout = "${lib.getExe pkgs.brightnessctl} -d intel_backlight -s set 10%";
        on-resume = "${lib.getExe pkgs.brightnessctl} -d intel_backlight -r";
      }
    ];
  };
}
