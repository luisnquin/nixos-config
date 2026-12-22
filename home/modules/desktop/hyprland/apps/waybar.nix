{lib, ...}: {
  wayland.windowManager.hyprland.settings = {
    window_rule = [
      {
        name = "waybar-nmtui";
        match = {class = "^waybar\\.nmtui$";};
        float = true;
        size = "1050 720";
        center = true;
      }
      {
        name = "waybar-btop";
        match = {class = "^waybar\\.btop$";};
        float = true;
        size = "1280 720";
        center = true;
      }
    ];

    on = [
      {
        _args = [
          "config.reloaded"
          (lib.generators.mkLuaInline ''function() hl.exec_cmd("systemctl --user try-restart waybar.service") end'')
        ];
      }
    ];
  };
}
