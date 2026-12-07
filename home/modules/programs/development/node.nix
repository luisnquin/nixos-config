{
  config,
  pkgs,
  lib,
  ...
}: let
  NPM_GLOBAL_DIR = "${config.home.homeDirectory}/.npm-global";
  BUN_GLOBAL_DIR = "${config.home.homeDirectory}/.bun-global";
in {
  home = {
    packages = with pkgs; [
      npkill # remove node_modules from child directories
      biome
      typescript-language-server
    ];

    # sessionPath managed by home/modules/path.nix
    # sessionPath = ["${NPM_GLOBAL_DIR}/bin" "${BUN_GLOBAL_DIR}/bin"];

    activation.init = lib.hm.dag.entryAfter ["writeBoundary"] ''
      mkdir -p {${NPM_GLOBAL_DIR},${BUN_GLOBAL_DIR}}/{bin,lib}
    '';
  };

  programs.pnpm = {
    enable = true;
    settings = {
      minimumReleaseAge = 4320;
      saveExact = true;
      engineStrict = true;
      trustPolicy = "no-downgrade";
      updateNotifier = false;
    };
  };

  programs.npm = {
    enable = true;
    package = pkgs.nodejs_26;
    settings = {
      audit = true;
      audit-level = "critical";
      fund = false;
      ignore-scripts = true;
      min-release-age = 3;
      allow-git = "none";
      init-private = true;
      init-version = "0.0.1";
      init-author-email = config.programs.git.settings.user.email;
      init-author-name = config.programs.git.settings.user.name;
      init-license = "MIT";
      prefix = NPM_GLOBAL_DIR;
    };
  };

  programs.bun = {
    enable = true;
    settings = {
      runtime = {
        logLevel = "debug";
        telemetry = false;
      };

      install = {
        optional = true;
        dev = true;
        peer = true;
        production = false;
        exact = true;
        minimumReleaseAge = 259200;
        globalBinDir = "${BUN_GLOBAL_DIR}/bin";
        cache = "${BUN_GLOBAL_DIR}/cache";
      };

      console = {
        depth = 3;
      };

      auto = "fallback";
    };
  };
}
