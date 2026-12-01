{
  config,
  pkgs,
  lib,
  ...
}:
with lib; let
  cfg = config.programs.vnc;

  mkConfigFile = name: entry: {
    name = "vnc/${name}.tigervnc";
    value.text = ''
      TigerVNC Configuration file Version 1.0
      ServerName=${entry.host}::${toString entry.port}
      PreferredEncoding=${entry.encoding}
      FullScreen=${
        if entry.fullScreen
        then "1"
        else "0"
      }
    '';
  };
in {
  options.programs.vnc = {
    enable = mkEnableOption "VNC declarative entries";

    entries = mkOption {
      description = "Declarative configurations for VNC connections.";
      type = types.attrsOf (types.submodule ({...}: {
        options = {
          host = mkOption {
            type = types.str;
            description = "Host address (IP or domain) of the VNC server.";
          };

          port = mkOption {
            type = types.int;
            default = 5900;
            description = "VNC connection port.";
          };

          encoding = mkOption {
            type = types.str;
            default = "Tight";
            description = "Preferred encoding.";
          };

          fullScreen = mkOption {
            type = types.bool;
            default = false;
            description = "Start in full screen mode.";
          };
        };
      }));
      default = {};
    };
  };

  config = mkIf cfg.enable {
    xdg.configFile = mapAttrs' mkConfigFile cfg.entries;

    xdg.desktopEntries =
      mapAttrs (name: _entry: {
        name = "${name} (VNC)";
        genericName = "VNC Client";
        exec = "${getExe' pkgs.tigervnc "vncviewer"} ${config.xdg.configHome}/vnc/${name}.tigervnc";
        icon = "network-server";
        terminal = false;
        categories = ["Network" "RemoteAccess"];
        type = "Application";
      })
      cfg.entries;

    home.packages = [pkgs.tigervnc];
  };
}
