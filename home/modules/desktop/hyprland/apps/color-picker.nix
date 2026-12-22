{
  wayland.windowManager.hyprland.settings.window_rule = [
    {
      name = "color-picker-float";
      match = {
        class = "^(zenity|org\\.gnome\\.Zenity)$";
        title = "^Copy color to Clipboard$";
      };
      float = true;
      center = true;
    }
  ];
}
