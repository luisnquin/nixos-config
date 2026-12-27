{pkgs, ...}: {
  home.packages = [pkgs.rtk];

  xdg.configFile."rtk/config.toml".source = (pkgs.formats.toml {}).generate "rtk-config.toml" {
    hooks.exclude_commands = ["git log" "git show" "git blame"];
  };
}
