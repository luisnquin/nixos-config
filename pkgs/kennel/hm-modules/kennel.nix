{
  config,
  lib,
  pkgs,
  ...
}: let
  inherit (lib) mkEnableOption mkIf mkOption mkPackageOption types;
  cfg = config.programs.kennel;
  home = lib.removeSuffix "/" config.home.homeDirectory;
  strs = types.listOf types.str;
  list = description:
    mkOption {
      type = strs;
      default = [];
      inherit description;
    };
  binds = description:
    mkOption {
      type = types.listOf (types.either types.str (types.submodule {
        options = {
          src = mkOption {type = types.str;};
          dst = mkOption {type = types.str;};
        };
      }));
      default = [];
      inherit description;
    };

  profile = types.submodule {
    options = {
      command = mkOption {
        type = strs;
        description = "Command run inside the sandbox; caller arguments are appended.";
      };
      allow = list "Hosts reachable on top of programs.kennel.allow. `*.example.com` matches subdomains, `host:port` pins a port.";
      deny = list "Hosts refused even when allowed.";
      ro = binds "Paths bound read-only, as a path or {src, dst}.";
      rw = binds "Paths bound read-write, as a path or {src, dst}.";
      copy = list "Files copied into the ephemeral home; changes are discarded.";
      env = mkOption {
        type = types.attrsOf types.str;
        default = {};
        description = "Environment set inside the sandbox.";
      };
      passEnv = list "Variables passed through from the caller.";
      secretEnv = list "Variables passed through masked; the proxy swaps the real value back in on credential hosts.";
      credentialFiles = list "JSON files whose secrets are masked inside and synced back when the agent rewrites them.";
      credentialHosts = list "Hosts whose TLS is terminated so masked secrets are replaced with real ones.";
      tokenPaths = list "Request paths on credential hosts whose request and response bodies carry tokens.";
      tmpSize = mkOption {
        type = types.ints.positive;
        default = 4 * 1024 * 1024 * 1024;
        description = "Size of the sandbox /tmp in bytes.";
      };
    };
  };

  policy = name: p:
    pkgs.writeText "kennel-${name}.json" (builtins.toJSON {
      bwrap = lib.getExe pkgs.bubblewrap;
      inherit (p) command deny rw copy secretEnv credentialFiles credentialHosts tokenPaths tmpSize;
      inherit (cfg) maskKeys;
      allow = cfg.allow ++ p.allow;
      ro =
        [
          "/nix/store"
          "/etc"
          "/run/current-system"
          "/bin"
          "/usr"
          "${home}/.nix-profile"
          "${home}/.local/state/nix/profiles"
        ]
        ++ p.ro;
      env =
        {
          PATH = "${home}/.local/bin:${home}/.nix-profile/bin:/etc/profiles/per-user/${config.home.username}/bin:/run/current-system/sw/bin";
          SHELL = lib.getExe pkgs.bashInteractive;
          __NIXOS_SET_ENVIRONMENT_DONE = "1";
          TERMINFO_DIRS = "${home}/.nix-profile/share/terminfo:/run/current-system/sw/share/terminfo";
          LOCALE_ARCHIVE = "/run/current-system/sw/lib/locale/locale-archive";
        }
        // p.env;
      passEnv = ["TERM" "COLORTERM" "TERM_PROGRAM" "LANG" "USER"] ++ p.passEnv;
      log = "${config.xdg.stateHome}/kennel/${name}.log";
    });
in {
  options.programs.kennel = {
    enable = mkEnableOption "kennel agent sandboxes";
    package = mkPackageOption pkgs "kennel" {};
    allow = mkOption {
      type = strs;
      default = [
        "github.com"
        "*.github.com"
        "*.githubusercontent.com"
        "registry.npmjs.org"
        "crates.io"
        "*.crates.io"
        "pypi.org"
        "files.pythonhosted.org"
        "proxy.golang.org"
        "sum.golang.org"
        "cache.nixos.org"
      ];
      description = "Hosts every profile may reach.";
    };
    maskKeys = mkOption {
      type = strs;
      default = ["accessToken" "refreshToken" "idToken" "apiKey" "openaiApiKey" "rawKey" "clientSecret"];
      description = "JSON keys whose string values are masked; case, `_` and `-` are ignored.";
    };
    profiles = mkOption {
      type = types.attrsOf profile;
      default = {};
      description = "Each profile installs a command of the same name.";
    };
  };

  config = mkIf cfg.enable {
    home.packages =
      lib.mapAttrsToList (name: p:
        pkgs.writeShellScriptBin name ''
          exec ${lib.getExe cfg.package} --policy ${policy name p} -- "$@"
        '')
      cfg.profiles;
  };
}
