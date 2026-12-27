{
  config,
  inputs,
  system,
  pkgs,
  user,
  lib,
  ...
}: {
  nix = {
    nixPath = [
      "nixpkgs=${inputs.nixpkgs}"
    ];

    daemonCPUSchedPolicy = "idle";
    daemonIOSchedClass = "idle";
    buildLogRetention = "30d";

    # Native aarch64 instead of binfmt emulation; port and host key come from ssh config and identity.
    distributedBuilds = true;
    buildMachines = [
      {
        hostName = "chimera";
        sshUser = user.alias;
        sshKey = "/home/${user.alias}/.ssh/id_ed25519";
        protocol = "ssh-ng";
        systems = ["aarch64-linux"];
        maxJobs = 4;
        speedFactor = 2;
        supportedFeatures = ["benchmark" "big-parallel" "kvm" "nixos-test"];
      }
    ];

    gc = {
      automatic = true;
      dates = "daily";
    };

    # Nix store
    optimise = {
      automatic = true;
      dates = ["Mon..Fri 13:00"]; # I normally lunch at this hour
      persistent = false;
    };

    # https://nixos.org/manual/nix/stable/command-ref/conf-file.html
    settings = rec {
      keep-outputs = true;
      warn-dirty = false;
      download-attempts = 3;
      experimental-features = ["nix-command" "flakes"];
      trusted-users = ["root"];
      allowed-users = ["root" "${user.alias}"];
      # Defines the maximum number of jobs that Nix will try to build in parallel.
      max-jobs = 6;
      cores = 4;
      # When free disk space in /nix/store drops below min-free during a build, Nix performs a garbage-collection.
      min-free = 10000000000; # 10GB
      # Number of seconds between checking free disk space.
      min-free-check-interval = 30;
      # large builds scratch on disk instead of the tmpfs /tmp
      build-dir = "/persist/tmp/nix-builds";
      # https://nix.dev/recipes/faq#what-to-do-if-a-binary-cache-is-down-or-unreachable

      builders-use-substitutes = true;
      trusted-substituters = [
        "https://cache.nixos.org"
      ];
      substituters = [
        "https://cache.nixos.org"
        "https://nixos-raspberrypi.cachix.org"
        "https://cache.numtide.com"
      ];
      trusted-public-keys = [
        "nixos-raspberrypi.cachix.org-1:4iMO9LXa8BqhU+Rpg6LQKiGa2lsNh/j2oiYLNOQ5sPI="
        "niks3.numtide.com-1:DTx8wZduET09hRmMtKdQDxNNthLQETkc/yaX7M4qK0g="
      ];
    };
  };

  systemd.services.nix-gc.preStart = "${config.nix.package}/bin/nix-env --profile /nix/var/nix/profiles/system --delete-generations +${toString config.boot.lanzaboote.configurationLimit}";

  # nix refuses a build-dir with a world-writable ancestor, and /persist/tmp
  # is the old root's 1777 /tmp
  systemd.tmpfiles.rules = [
    "d /persist/tmp 0755 root root -"
    "d /persist/tmp/nix-builds 0755 root root 7d"
  ];

  programs.command-not-found = {
    enable = true;
    dbPath = lib.mkForce inputs.flake-programs-sqlite.packages.${system}.programs-sqlite;
  };

  environment = {
    systemPackages = with pkgs; [
      nix-output-monitor
      nix-prefetch-git
      cached-nix-shell
      deadnix
      statix
      nurl
      nil # lsp
      nvd # package diff
      nixgrep

      nixpkgs-review
      nixpkgs-lint

      # Formatters
      nixpkgs-fmt
      alejandra
    ];

    shellAliases = {
      nix-shell = "cached-nix-shell";
      ns = "nix-shell";
    };

    variables.NIXPKGS_ALLOW_UNFREE = "1";
  };
}
