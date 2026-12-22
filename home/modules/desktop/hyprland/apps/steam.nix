{
  wayland.windowManager.hyprland.settings.window_rule = [
    {
      name = "steam-xwayland-fake-fullscreen";
      match = {
        class = "^steam_app_[0-9]+$";
        xwayland = true;
        fullscreen_state_client = 2;
      };
      fullscreen_state = "2 0";
      suppress_event = "fullscreen fullscreenoutput";
      content = "game";
      idle_inhibit = "fullscreen";
    }
  ];
}
