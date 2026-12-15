{
  lib,
  pkgs,
  widgets,
  ...
}: {
  programs.waybar = {
    enable = true;
    systemd = {
      enable = true;
      targets = ["graphical-session.target"];
    };
    style = builtins.readFile ./waybar.css + import ./widgets/battery/icon.nix {inherit lib pkgs;} + import ./widgets/heft/icon.nix {inherit lib pkgs;} + import ./widgets/phone/icon.nix {inherit lib pkgs;} + import ./ssh-icon.nix {inherit lib pkgs;};
    settings = [
      ({
          "position" = "top";
          "layer" = "top";

          "output" = ["eDP-1"];

          modules-left = [
            "custom/launcher"
            "hyprland/workspaces"
            "tray"
          ];

          modules-center = [
            "clock"
          ];

          modules-right = [
            "custom/pile"
            "custom/heft"
            "custom/phone"
            "custom/tailscale"
            "group/ssh"
            "group/sysmon"
            "network"
            "custom/battery"
          ];

          # Exactly one of ssh-solo and ssh-sessions carries text at any time.
          "group/ssh" = {
            orientation = "horizontal";
            modules = ["custom/ssh-solo" "group/ssh-sessions"];
          };

          "group/ssh-sessions" = {
            orientation = "vertical";
            modules = ["custom/ssh-in" "custom/ssh-out"];
          };

          "hyprland/workspaces" = {
            "format" = "{icon}";
            "format-icons" = {
              "1" = "一";
              "2" = "二";
              "3" = "三";
              "4" = "四";
              "5" = "五";
              "6" = "六";
              "7" = "七";
              "8" = "八";
              "9" = "九";
              "10" = "十";
            };
          };

          "custom/ssh-solo" = {
            exec = "${lib.getExe pkgs.barfeed.ssh}";
            return-type = "json";
            escape = false;
            restart-interval = 5;
            tooltip = true;
            hide-empty-text = true;
          };

          "custom/ssh-in" = {
            exec = "cat $XDG_RUNTIME_DIR/waybar-ssh-in.json";
            return-type = "json";
            escape = false;
            interval = "once";
            signal = pkgs.barfeed.sshSignal;
            tooltip = true;
            hide-empty-text = true;
          };

          "custom/ssh-out" = {
            exec = "cat $XDG_RUNTIME_DIR/waybar-ssh-out.json";
            return-type = "json";
            escape = false;
            interval = "once";
            signal = pkgs.barfeed.sshSignal;
            tooltip = true;
            hide-empty-text = true;
          };

          "tray" = {
            "icon-size" = 15;
            "spacing" = 10;
          };
        }
        // lib.mergeAttrsList (map (w: w.bar) widgets))
    ];
  };
}
