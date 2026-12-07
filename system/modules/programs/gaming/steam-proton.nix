{
  pkgs,
  libx,
  ...
}: {
  environment.systemPackages = [pkgs.steam-run];

  programs = {
    steam = {
      enable = true;
      package = pkgs.steam.override {extraEnv = libx.nvidia.offloadEnv;};
      gamescopeSession.enable = true;
      extraCompatPackages = [pkgs.proton-ge-bin];
    };

    gamemode.enable = true;
  };
}
