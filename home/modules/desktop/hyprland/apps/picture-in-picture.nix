{
  wayland.windowManager.hyprland.settings.window_rule = [
    {
      name = "pip";
      match = {title = "^(Picture in picture|Picture-in-Picture)";};
      size = "640 360";
      float = true;
      pin = true;
    }
  ];
}
