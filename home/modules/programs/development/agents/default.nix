{
  nixosConfig,
  config,
  pkgs,
  libx,
  lib,
  ...
}: {
  _module.args = import ./lib.nix {inherit nixosConfig pkgs lib libx config;};

  imports = [
    ./apps
    ./box.nix
    ./cli
    ./hooks
    ./mcp.nix
    ./options
    ./say
    ./shell.nix
    ./skills.nix
  ];

  services.upgraded.enable = true;
  home.file.".local/bin/upgraded".source = lib.getExe config.services.upgraded.package;
}
