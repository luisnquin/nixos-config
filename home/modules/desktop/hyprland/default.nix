# Hyprland 0.55+ reads hyprland.lua; bump wayland.windowManager.hyprland.package if yours is older.
args @ {
  config,
  pkgs,
  lib,
  ...
}: let
  inherit (lib.generators) mkLuaInline;
  toLua = lib.generators.toLua {};

  tmuxDropSession = pkgs.writeShellScript "tmux-drop-session" ''
    export TMUX_TMPDIR="$XDG_RUNTIME_DIR"
    systemctl --user start tmux.service || true
    exec ${lib.getExe pkgs.tmux} new-session -A -s drop
  '';

  tmuxDrop = import ./drop.nix {inherit pkgs lib;} {
    name = "ghostty-tmux";
    class = "ghostty.tmux";
    command = "${lib.getExe config.programs.ghostty.package} --class=ghostty.tmux -e ${tmuxDropSession}";
  };

  allowExe = exe: type: {_args = [(lib.escapeRegex exe) type "allow"];};
  allowPathRegex = regex: type: {_args = [regex type "allow"];};

  primary = "eDP-1";

  # A workspace rule's `default` is resolved before monitor.added fires, so a
  # hotplugged screen has to be handed `ext` explicitly.
  extWorkspace = ''
    local function claim_ext(m, hotplug)
      if m.name == ${toLua primary} then
        return
      end

      hl.workspace_rule({ workspace = "name:ext", monitor = m.name, default = true })

      if not hotplug then
        return
      end

      if hl.get_workspace("name:ext") ~= nil then
        hl.dispatch(hl.dsp.workspace.move({ workspace = "name:ext", monitor = m.name }))
        return
      end

      local prev = hl.get_active_monitor()
      hl.dispatch(hl.dsp.focus({ workspace = "name:ext" }))
      if prev ~= nil then
        hl.dispatch(hl.dsp.focus({ monitor = prev.name }))
      end
    end

    for _, m in ipairs(hl.get_monitors()) do
      claim_ext(m, false)
    end

    hl.on("monitor.added", function(m)
      claim_ext(m, true)
    end)
  '';

  primaryMonitor = {
    output = primary;
    mode = "1920x1080@144";
    position = "0x0";
    scale = 1;
  };

  primaryOnBattery = ''
    local on_ac = nil

    local function follow_ac()
      local f = io.open("/sys/class/power_supply/ACAD/online")
      if f == nil then
        return
      end

      local online = f:read("l") == "1"
      f:close()

      if online == on_ac then
        return
      end
      on_ac = online

      local monitor = ${toLua primaryMonitor}
      if not online then
        monitor.mode = "1920x1080@60"
      end
      hl.monitor(monitor)
    end

    follow_ac()
    hl.timer(follow_ac, { timeout = 2000, type = "repeat" })
  '';

  dropsAboveLittleZen = ''
    local function raise_drops(w, focus)
      if w == nil or w.initial_title ~= "Little Zen" then
        return
      end

      for _, class in ipairs({ "ghostty.tmux", "ghostty.herdr" }) do
        local drop = hl.get_window("class:^" .. class .. "$")
        if drop ~= nil and drop.workspace ~= nil and not drop.workspace.special then
          hl.dispatch(hl.dsp.window.alter_zorder({ mode = "top", window = drop }))
          if focus then
            hl.dispatch(hl.dsp.focus({ window = drop }))
          end
        end
      end
    end

    hl.on("window.open", function(w)
      raise_drops(w, true)
    end)
    hl.on("window.active", function(w)
      raise_drops(w, false)
    end)
    hl.bind("mouse:272", function()
      raise_drops(hl.get_active_window(), false)
    end, { release = true, non_consuming = true })
  '';

  pinentryClass = "ghostty.pinentry-gate";

  on = event: fn: {_args = [event (mkLuaInline fn)];};

  onPinentry = event: body:
    on event ''
      function(w)
        if w.class == ${toLua pinentryClass} then
          ${body}
        end
      end
    '';
in {
  home.sessionVariables = {
    GRIMBLAST_HIDE_CURSOR = 0;
    NIXOS_OZONE_WL = "1";
  };

  services.hyprpolkitagent.enable = true;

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

  xdg.portal = {
    enable = lib.mkForce true;
    extraPortals = with pkgs; [
      xdg-desktop-portal-hyprland
      xdg-desktop-portal-gtk
      kdePackages.xdg-desktop-portal-kde
    ];

    configPackages = [
      config.wayland.windowManager.hyprland.package
    ];

    config.hyprland = {
      default = ["hyprland" "gtk"];
      "org.freedesktop.impl.portal.FileChooser" = "kde";
      "org.freedesktop.impl.portal.Print" = "kde";
    };
  };

  wayland.windowManager.hyprland = {
    enable = true;
    configType = "lua";
    extraConfig = extWorkspace + primaryOnBattery + dropsAboveLittleZen;
    portalPackage = null;

    settings = {
      monitor = [
        primaryMonitor
        {
          output = "";
          mode = "1920x1080@60";
          position = "auto-right";
          scale = 1;
        }
      ];

      config = {
        general = {
          layout = "dwindle";
          gaps_in = 4;
          gaps_out = 20;
          border_size = 1;
          col = {
            active_border = "rgba(595959aa)";
            inactive_border = "rgba(595959aa)";
          };
        };

        decoration = {
          rounding = 4;
          blur = {
            enabled = true;
            size = 3;
            passes = 1;
          };
          active_opacity = 0.9;
          inactive_opacity = 1.0;
          fullscreen_opacity = 1.0;
          shadow = {
            enabled = true;
            range = 4;
            render_power = 3;
            color = "rgba(1a1a1aee)";
          };
        };

        debug = {
          disable_logs = false;
        };

        animations = {
          enabled = true;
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

      curve = [
        {
          _args = [
            "myBezier"
            {
              type = "bezier";
              points = [
                [0.05 0.9]
                [0.1 1.05]
              ];
            }
          ];
        }
      ];

      animation = [
        {
          leaf = "windows";
          enabled = true;
          speed = 7;
          bezier = "myBezier";
        }
        {
          leaf = "windowsOut";
          enabled = true;
          speed = 7;
          bezier = "default";
          style = "popin 80%";
        }
        {
          leaf = "border";
          enabled = true;
          speed = 10;
          bezier = "default";
        }
        {
          leaf = "borderangle";
          enabled = true;
          speed = 8;
          bezier = "default";
        }
        {
          leaf = "fade";
          enabled = true;
          speed = 7;
          bezier = "default";
        }
        {
          leaf = "workspaces";
          enabled = true;
          speed = 6;
          bezier = "default";
        }
      ];

      workspace_rule = map (workspace: {
        inherit workspace;
        layout = "scrolling";
      }) ["2" "3" "10" "name:~"];

      window_rule = [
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
        tmuxDrop.windowRule
        {
          name = "terminal-tag";
          match = {class = "^(com\\.mitchellh\\.ghostty|ghostty\\..+|Alacritty)$";};
          tag = "+terminal";
        }
        {
          name = "pinentry-gate";
          match = {class = "^${lib.escapeRegex pinentryClass}$";};
          fullscreen = true;
          stay_focused = true;
          suppress_event = "fullscreen maximize";
        }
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
        {
          name = "pip";
          match = {title = "^(Picture in picture|Picture-in-Picture)";};
          size = "640 360";
          float = true;
          pin = true;
        }
        {
          name = "little-zen-float";
          match = {
            class = "^zen-beta$";
            initial_title = "^Little Zen$";
          };
          float = true;
        }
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

      bind = import ./binds.nix (args // {inherit tmuxDrop;});

      permission = [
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

      on = [
        (on "hyprland.start" "function() ${tmuxDrop.startupBody} end")
        # Also fires on the first parse, before the display exists; try-restart is a no-op then.
        (on "config.reloaded" ''function() hl.exec_cmd("systemctl --user try-restart waybar.service") end'')
        (onPinentry "window.open" ''hl.dispatch(hl.dsp.submap("pinentry"))'')
        (onPinentry "window.close" ''hl.dispatch(hl.dsp.submap("reset"))'')
      ];

      define_submap = [
        {
          _args = [
            "pinentry"
            (mkLuaInline ''
              function()
                hl.bind("SUPER + SHIFT + W", hl.dsp.window.close())
              end
            '')
          ];
        }
      ];
    };
  };
}
