{
  pkgs,
  lib,
  inputs,
  system,
  ...
}: let
  encore = inputs.encore.packages.${system}.encore;
  resolve = pkgs.davinci-resolve.davinci;
  resolveLibraries = lib.makeLibraryPath [
    pkgs.util-linux.lib
    pkgs.libxkbcommon
    pkgs.libx11
  ];
in {
  home.packages = [pkgs.codebase-memory-mcp pkgs.llm-agents.rea];

  xdg.configFile."rea/rea.json".text = builtins.toJSON {
    GHIDRA_INSTALL_DIR = "${pkgs.ghidra}/lib/ghidra";
  };

  services.mcp-gateway = {
    enable = true;
    servers = [
      {
        name = "encore";
        package = encore;
        command = lib.getExe' encore "encore";
        args = ["mcp" "run"];
        scope = "workspace";
        requires.anyFileExists = ["encore.app"];
        disabledTools = [
          "query_database"
          "get_secrets"
        ];
      }
      {
        name = "codebase-memory-mcp";
        package = pkgs.codebase-memory-mcp;
        scope = "workspace";
      }
      {
        name = "davinci-resolve";
        package = pkgs.davinci-resolve-mcp;
        environment = {
          LD_LIBRARY_PATH = "${resolve}/libs:${resolveLibraries}";
          RESOLVE_SCRIPT_API = "${resolve}/Developer/Scripting";
          RESOLVE_SCRIPT_LIB = "${resolve}/libs/Fusion/fusionscript.so";
        };
        reapWhenIdle = true;
      }
      {
        name = "chrome-devtools";
        package = pkgs.chrome-devtools-mcp;
        args = [
          "--executablePath"
          (lib.getExe pkgs.helium)
          "--isolated"
        ];
        idleSeconds = 3600;
        reapWhenIdle = true;
      }
      {
        package = pkgs.llm-agents.rea;
        args = ["mcp"];
        reapWhenIdle = true;
      }
    ];
  };

  systemd.user.services.mcp-gateway.Service.ExecStartPre = "-${lib.getExe pkgs.codebase-memory-mcp} config set auto_index true";

  programs.mcp = {
    enable = true;
    servers = {
      context7.url = "https://mcp.context7.com/mcp";

      linear.url = "https://mcp.linear.app/mcp";

      chi.url = "https://chi.nshard.com/mcp";
    };
  };
}
