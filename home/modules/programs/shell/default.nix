{host, ...}: {
  imports = [
    ./man.nix
    ./nao.nix
    ./translate.nix
    ./tty.nix
  ];

  programs.zsh.initContent = builtins.readFile ./.zshrc;

  shared = {
    bat.enable = true;
    btop.enable = true;
    direnv.enable = true;
    eza.enable = true;
    fzf.enable = true;
    less.enable = true;
    macchina = {
      enable = true;
      ascii = host.banner;
      interface = "wlo1";
    };
    magic-wormhole.enable = true;
    starship.enable = true;
    tmux = {
      enable = true;
      autoStart = {
        enable = true;
        skipEnv = ["HERDR_ENV" "HC_TERMINAL_ID" "REX_BLOCK" "SSH_CONNECTION"];
        ignoreSessions = ["drop"];
      };
      status = {
        ssh.enable = true;
        gpg.enable = true;
        lsyncd = {
          enable = true;
          hideOnRemoteSsh = true;
        };
        git.enable = true;
      };
    };
    zoxide.enable = true;
    zsh.enable = true;
  };
}
