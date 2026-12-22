# Hyprland 0.55+ reads hyprland.lua; bump wayland.windowManager.hyprland.package if yours is older.
{
  imports = [
    ./appearance.nix
    ./apps
    ./binds.nix
    ./hypridle.nix
    ./monitors.nix
    ./options
    ./permissions.nix
    ./portal.nix
  ];

  home.sessionVariables = {
    GRIMBLAST_HIDE_CURSOR = 0;
    NIXOS_OZONE_WL = "1";
  };

  programs.hyprdrop.enable = true;

  services.hyprpolkitagent.enable = true;

  wayland.windowManager.hyprland = {
    enable = true;
    configType = "lua";
    portalPackage = null;

    settings = {
      config = {
        general = {
          layout = "dwindle";
        };

        debug = {
          disable_logs = false;
        };

        input = {
          numlock_by_default = true;
          sensitivity = 0.2;
          kb_layout = "latam";
          follow_mouse = 1;
          touchpad = {
            natural_scroll = false;
            disable_while_typing = false;
          };
        };

        cursor = {
          # Warps keep the cursor on the focused monitor; without them a
          # cross-monitor focus change (SUPER+N, hyprdrop) splits keyboard and cursor.
          no_warps = false;
        };

        misc = {
          disable_autoreload = true;
          disable_hyprland_logo = true;
          focus_on_activate = false;
          initial_workspace_tracking = 0;
          middle_click_paste = false;
          vrr = 3;
        };

        render = {
          direct_scanout = 2;
        };

        dwindle = {
          preserve_split = true;
        };

        master = {
          new_status = "master";
        };

        scrolling = {
          column_width = 0.5;
          fullscreen_on_one_column = true;
          focus_fit_method = 1;
          explicit_column_widths = "0.333, 0.5, 0.667, 1.0";
          direction = "right";
        };

        ecosystem = {
          no_update_news = true;
          enforce_permissions = true;
        };
      };

      workspace_rule = map (workspace: {
        inherit workspace;
        layout = "scrolling";
      }) ["2" "3" "10" "name:~"];
    };
  };
}
