{
  config,
  pkgs,
  lib,
  ...
}: let
  inherit (lib) mkEnableOption mkIf mkOption types;
  inherit (lib.generators) mkLuaInline;
  toLua = lib.generators.toLua {};

  cfg = config.programs.hyprdrop;

  drops = lib.attrValues cfg.drops;

  classRegex = drop: "^${lib.escapeRegex drop.class}$";

  command = drop:
    lib.concatStringsSep " " (
      [(lib.getExe config.programs.ghostty.package) "--class=${drop.class}"]
      ++ drop.ghosttyFlags
      ++ ["-e" "${drop.session}"]
    );

  # Window rules only fire on map. Replay the geometry while the drop is stowed,
  # so one dragged around while out comes back centered on the next toggle.
  toggle = drop: let
    selector = toLua "class:${classRegex drop}";
    toggleCommand = "${lib.getExe pkgs.hyprdrop} --solo --solo-scope monitor -i ${drop.class} ${lib.escapeShellArg (command drop)}";
  in
    mkLuaInline ''
      function()
        local win = hl.get_window(${selector})

        if win ~= nil and win.workspace ~= nil and win.workspace.special then
          if not win.floating then
            hl.dispatch(hl.dsp.window.float({ window = ${selector} }))
          end

          hl.dispatch(hl.dsp.window.resize({ window = ${selector}, x = 1280, y = 720, relative = false }))
          hl.dispatch(hl.dsp.window.center({ window = ${selector} }))
        end

        hl.exec_cmd(${toLua toggleCommand})
      end
    '';
in {
  options.programs.hyprdrop = {
    enable = mkEnableOption "hyprdrop scratchpads";

    drops = mkOption {
      type = types.attrsOf (types.submodule ({name, ...}: {
        options = {
          key = mkOption {
            type = types.str;
            description = "Hyprland key combination that toggles the drop.";
          };

          class = mkOption {
            type = types.str;
            default = "ghostty.${name}";
            description = "Window class given to the ghostty window.";
          };

          ghosttyFlags = mkOption {
            type = types.listOf types.str;
            default = [];
            description = "Extra flags passed to ghostty.";
          };

          session = mkOption {
            type = types.package;
            description = "Script ghostty runs inside the drop.";
          };
        };
      }));
      default = {};
      description = "Ghostty scratchpads toggled with hyprdrop.";
    };
  };

  config.wayland.windowManager.hyprland.settings = mkIf cfg.enable {
    window_rule =
      lib.mapAttrsToList (name: drop: {
        name = "ghostty-${name}";
        match = {class = classRegex drop;};
        float = true;
        size = "1280 720";
        center = true;
      })
      cfg.drops;

    bind = map (drop: {_args = [drop.key (toggle drop)];}) drops;

    on =
      map (drop: {
        _args = [
          "hyprland.start"
          (mkLuaInline "function() hl.exec_cmd(${toLua "[workspace special:hyprdrop silent] ${command drop}"}) end")
        ];
      })
      drops;
  };
}
