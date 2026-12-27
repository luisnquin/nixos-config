{
  config,
  lib,
  pkgs,
  ...
}: let
  sweep = pkgs.writeShellApplication {
    name = "cargo-target-sweep";
    runtimeInputs = with pkgs; [coreutils findutils gawk util-linux];
    text = builtins.readFile ./cargo-target-sweep.sh;
  };
in {
  systemd.user = {
    services.cargo-target-sweep = {
      Unit.Description = "Delete Cargo build output unused for five days";
      Service = {
        Type = "oneshot";
        ExecStart = "${lib.getExe sweep} ${config.xdg.dataHome}/target 5";
      };
    };

    timers.cargo-target-sweep = {
      Unit.Description = "Sweep the shared Cargo target directory daily";
      Timer = {
        OnCalendar = "daily";
        Persistent = true;
      };
      Install.WantedBy = ["timers.target"];
    };
  };

  home = {
    packages = with pkgs; [
      rust-analyzer
      rustfmt
      clippy

      rustc
    ];

    # sessionPath managed by home/modules/path.nix
    # sessionPath = ["$HOME/.cargo/bin"];
  };

  programs.cargo = {
    enable = true;
    cargoHome = "${config.xdg.dataHome}/.cargo";

    settings = {
      net = {
        git-fetch-with-cli = true;
      };

      build = {
        jobs = 4;
        incremental = true;
        target-dir = "target";
      };

      profile = {
        dev = {
          incremental = true;
          codegen-units = 256;
          debug = "line-tables-only";
        };

        release = {
          incremental = true;
          codegen-units = 64;
          lto = false;
          debug = 0;
          strip = "debuginfo";
        };
      };

      future-incompat-report = {
        frequency = "always";
      };

      cache = {
        auto-clean-frequency = "1 day";
      };

      term = {
        quiet = false;
        verbose = false;
        color = "auto";
        hyperlinks = true;
        unicode = true;
      };
    };
  };
}
