{
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.programs.ttygate;
  toml = pkgs.formats.toml {};

  colorOpt = name:
    lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Hex `#rrggbb` override for the ${name} color.";
    };

  # Drop null keys so the greeter falls back to its built-in defaults.
  prune = lib.filterAttrs (_: v: v != null);

  colors = prune {
    accent = cfg.colors.accent;
    on_accent = cfg.colors.onAccent;
    foreground = cfg.colors.foreground;
    dim = cfg.colors.dim;
    error = cfg.colors.error;
    background = cfg.colors.background;
    field_background = cfg.colors.fieldBackground;
  };

  sound = prune {
    enable = cfg.sound.enable;
    device = cfg.sound.device;
    volume = cfg.sound.volume;
  };

  settings =
    prune {
      session_cmd = cfg.sessionCmd;
      sessions =
        lib.mapNullable (map (s: {
          inherit (s) name;
          cmd = s.command;
        }))
        cfg.sessions;
      default_user = cfg.defaultUser;
      idle_status = cfg.idleStatus;
      log_cmd = cfg.logCmd;
      accent = cfg.accent;
      show_help = cfg.showHelp;
      disclaimer = cfg.disclaimer;
      disclaimer_path = cfg.disclaimerPath;
    }
    // lib.optionalAttrs (colors != {}) {inherit colors;}
    // {inherit sound;};
in {
  options.programs.ttygate = {
    enable = lib.mkEnableOption "0xc000022070's greeter";

    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.ttygate;
      defaultText = lib.literalExpression "pkgs.ttygate";
      description = "The greeter package to install.";
    };

    journalUser = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "greeter";
      description = ''
        User greetd runs the greeter as. When set, it is added to the
        `systemd-journal` group so the default `logCmd` (journalctl) can read the
        journal. The user must already exist (greetd creates `greeter`). Null
        leaves group membership untouched.
      '';
    };

    sessionCmd = lib.mkOption {
      type = lib.types.nullOr (lib.types.listOf lib.types.str);
      default = null;
      example = ["start-hyprland"];
      description = "argv greetd execs as the session after auth. Not a shell string.";
    };

    sessions = lib.mkOption {
      type = lib.types.nullOr (lib.types.listOf (lib.types.submodule {
        options = {
          name = lib.mkOption {type = lib.types.str;};
          command = lib.mkOption {type = lib.types.listOf lib.types.str;};
        };
      }));
      default = null;
      description = "Sessions cycled with left/right before login; the first is preselected. Overrides `sessionCmd`.";
    };

    defaultUser = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Prefilled username. Empty string starts the caret on the USER field.";
    };

    idleStatus = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "AWAITING IDENTIFICATION";
      description = "Standalone status-bar prompt shown before a username is typed. Once one is typed the bar switches to `LOGGING AS <user>`.";
    };

    logCmd = lib.mkOption {
      type = lib.types.nullOr (lib.types.listOf lib.types.str);
      default = null;
      example = ["journalctl" "-b" "-n" "40" "-f" "-o" "cat"];
      description = "argv whose stdout streams into the SYSTEM INIT footer.";
    };

    accent = lib.mkOption {
      type = lib.types.nullOr (lib.types.enum ["amber" "blue" "green" "mono"]);
      default = null;
      description = "Named base palette.";
    };

    showHelp = lib.mkOption {
      type = lib.types.nullOr lib.types.bool;
      default = null;
      description = "Show the idle key-hint line.";
    };

    disclaimer = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Inline blurb under the status bar.";
    };

    disclaimerPath = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "Path to a file whose contents become the disclaimer.";
    };

    sound = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = ''
          Play the synthesized soundtrack that follows the background animation.
          The greeter user gets the `audio` group so it can reach the sound
          card directly; no sound server runs for it.
        '';
      };

      device = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        example = "plughw:1";
        description = "ALSA playback device. Null tries `default`, then every card in turn.";
      };

      volume = lib.mkOption {
        type = lib.types.float;
        default = 0.4;
        description = "Master gain, 0 to 1.";
      };
    };

    colors = {
      accent = colorOpt "status bar + focused borders";
      onAccent = colorOpt "text on the status bar";
      foreground = colorOpt "typed text";
      dim = colorOpt "hints, unfocused borders, footer";
      error = colorOpt "auth-failure text";
      background = colorOpt "canvas";
      fieldBackground = colorOpt "input interiors";
    };

    configFile = lib.mkOption {
      type = lib.types.path;
      readOnly = true;
      description = ''
        The generated config, as a world-readable /nix/store path. Also installed
        to `/etc/ttygate/config.toml`, which the greeter auto-detects — so greetd
        can exec the bare binary: `services.greetd.settings.default_session.command
          = "''${lib.getExe config.programs.ttygate.package}"`. Pass `--config` only
        to override that auto-detected path.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [cfg.package];
    programs.ttygate.configFile = toml.generate "greeter.toml" settings;

    # The greeter auto-detects /etc/ttygate/config.toml, so greetd needs no
    # --config flag.
    environment.etc."ttygate/config.toml".source = cfg.configFile;

    users.users = lib.optionalAttrs (cfg.journalUser != null) {
      ${cfg.journalUser}.extraGroups = ["systemd-journal"] ++ lib.optional cfg.sound.enable "audio";
    };
  };
}
