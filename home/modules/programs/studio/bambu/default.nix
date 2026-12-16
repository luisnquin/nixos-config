{
  config,
  pkgs,
  ...
}: {
  home.packages = [pkgs.bambu];

  xdg.configFile = {
    "bambu/access-code".source = config.lib.file.mkOutOfStoreSymlink "/run/secrets/bambu/access-code";
    "bambu/recipes/petg.json".source = ./petg.json;
  };
}
