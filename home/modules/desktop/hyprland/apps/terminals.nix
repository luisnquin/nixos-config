{
  wayland.windowManager.hyprland.settings.window_rule = [
    {
      name = "terminal-tag";
      match = {class = "^(com\\.mitchellh\\.ghostty|ghostty\\..+|Alacritty)$";};
      tag = "+terminal";
    }
  ];
}
