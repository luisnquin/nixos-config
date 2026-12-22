{
  wayland.windowManager.hyprland.settings.window_rule = [
    {
      name = "emulator-opacity";
      match = {class = "^Emulator$";};
      opacity = "1.0 override 1.0 override 1.0 override";
    }
    {
      name = "android-emulator-float";
      match = {title = "^(Android Emulator -)";};
      float = true;
    }
    {
      name = "emulator-title-float";
      match = {title = "^(Emulator)$";};
      float = true;
    }
  ];
}
