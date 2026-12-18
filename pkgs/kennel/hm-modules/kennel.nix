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
      command = list "Replaces the invoked command, e.g. a store path plus flags; caller arguments are appended.";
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
      mic = mkOption {
        type = types.bool;
        default = false;
        description = "Give the box a default ALSA capture device fed only through $XDG_RUNTIME_DIR/kennel/<box>.mic; the host sound server stays out of reach.";
      };
    };
  };

  policy = name: p: {
    bwrap = lib.getExe pkgs.bubblewrap;
    inherit (p) command deny rw copy secretEnv credentialFiles credentialHosts tokenPaths;
    inherit (cfg) maskKeys;
    mic = if p.mic then "${cfg.package}/lib/libasound_module_pcm_kennel.so" else null;
      allow = cfg.allow ++ lib.optional cfg.nix "channels.nixos.org" ++ p.allow;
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
        ++ lib.optional cfg.nix "/nix/var/nix/daemon-socket"
        ++ p.ro;
      env =
        {
          PATH = "${home}/.local/bin:${home}/.nix-profile/bin:/etc/profiles/per-user/${config.home.username}/bin:/run/current-system/sw/bin";
          SHELL = lib.getExe pkgs.bashInteractive;
          __NIXOS_SET_ENVIRONMENT_DONE = "1";
          TERMINFO_DIRS = "${home}/.nix-profile/share/terminfo:/run/current-system/sw/share/terminfo";
          LOCALE_ARCHIVE = "/run/current-system/sw/lib/locale/locale-archive";
        }
        // lib.optionalAttrs cfg.nix {NIX_REMOTE = "daemon";}
        // p.env;
      passEnv = ["TERM" "COLORTERM" "TERM_PROGRAM" "LANG" "USER"] ++ p.passEnv;
      log = "${config.xdg.stateHome}/kennel/${name}.log";
  };

  bare = (lib.evalModules {modules = [{options.p = mkOption {type = profile;};} {p = {};}];}).config.p;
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
      default = ["accessToken" "refreshToken" "idToken" "apiKey" "openaiApiKey" "rawKey" "clientSecret" "access" "refresh"];
      description = "JSON keys whose string values are masked; case, `_` and `-` are ignored.";
    };
    nix = mkOption {
      type = types.bool;
      default = true;
      description = "Expose the nix daemon. Fixed-output builds then fetch outside the proxy, so the allowlist no longer bounds egress.";
    };
    agents = mkOption {
      type = types.attrsOf profile;
      default = {};
      description = "Profiles keyed by command name; `kennel <name>` uses the matching one, anything else the bare base.";
    };
  };

  config = mkIf cfg.enable {
    home.packages = [cfg.package];
    xdg.configFile."kennel/config.json".text = builtins.toJSON {
      default = policy "kennel" bare;
      agents = lib.mapAttrs policy cfg.agents;
    };
  };
}
