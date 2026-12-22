{
  pkgs,
  lib,
  ...
}: let
  allowExe = exe: type: {_args = [(lib.escapeRegex exe) type "allow"];};
  allowPathRegex = regex: type: {_args = [regex type "allow"];};
in {
  wayland.windowManager.hyprland.settings.permission = [
    (allowExe (lib.getExe pkgs.hyprpicker) "screencopy")
    (allowExe (lib.getExe pkgs.grim) "screencopy")
    (allowExe "${pkgs.hyprscreenshot}/bin/.hyprscreenshot-wrapped" "screencopy")
    (allowPathRegex "/nix/store/[^/]+-zen[^/]*/bin/(zen|zen-beta|zen-twilight)" "screencopy")
    (allowExe (lib.getExe pkgs.obs-studio) "screencopy")
    (allowExe (lib.getExe pkgs.wayvnc) "screencopy")
    (allowExe (lib.getExe pkgs.wayvnc) "cursorpos")
    (allowExe (lib.getExe pkgs.xdg-desktop-portal-hyprland) "screencopy")
    (allowExe (lib.getExe pkgs.xdg-desktop-portal-hyprland) "cursorpos")
    (allowExe (lib.getExe pkgs.discord) "screencopy")
  ];
}
