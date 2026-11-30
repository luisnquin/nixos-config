{
  config,
  lib,
  pkgs,
  ...
}: {
  programs.jujutsu = {
    enable = true;
    package = pkgs.jujutsu;

    # Full options:
    # https://github.com/martinvonz/jj/blob/main/docs/config.md
    settings = {
      inherit (config.programs.git.settings) user;

      signing = {
        behavior = "drop";
        backend = "ssh";
        key = lib.removePrefix "key::" config.programs.git.signing.key;
        backends.ssh.allowed-signers = "${config.xdg.configHome}/git/allowed_signers";
      };
      revsets.git-sign-on-push = "~signed() & mine()";
    };
  };
}
