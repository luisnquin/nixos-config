{
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.programs.pnpm;
  yamlFormat = pkgs.formats.yaml {};
in {
  options.programs.pnpm.settings = lib.mkOption {
    inherit (yamlFormat) type;
    default = {};
    example = {
      minimumReleaseAge = 4320;
      saveExact = true;
    };
    description = ''
      Global pnpm settings written to {file}`$XDG_CONFIG_HOME/pnpm/config.yaml`.
      Project-only settings such as `nodeLinker` are ignored there by pnpm.
      See <https://pnpm.io/settings>.
    '';
  };

  config = lib.mkIf (cfg.enable && cfg.settings != {}) {
    xdg.configFile."pnpm/config.yaml".source = yamlFormat.generate "pnpm-config.yaml" cfg.settings;
  };
}
