{
  inputs,
  host,
  lib,
  pkgs,
  user,
  ...
}: {
  imports = [
    ./terminal.nix
    ./jujutsu.nix
    ./github.nix
    ./etc.nix
  ];

  home.packages = [pkgs.knots pkgs.drift];

  shared = {
    git = {
      enable = true;
      user = {
        name = user.fullName;
        email = user.gitEmail;
      };
      signing = {
        format = "ssh";
        key = inputs.identity.lib.ssh.publicKeys.${host.name};
      };
    };
    lazygit.enable = true;
  };

  programs.mergiraf = {
    enable = true;
    enableGitIntegration = true;
  };

  programs.git.settings.merge.conflictStyle = lib.mkForce "zdiff3";

  programs.git.settings.hook.knots = {
    event = "pre-commit";
    command = "${lib.getExe pkgs.knots} --staged -l rust --cognitive-threshold 15 --mccabe-threshold 15 --find-duplicates";
  };
}
