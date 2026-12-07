{
  imports = [
    ./gnupg-sshcontrol.nix
    ./keyring.nix
    ./password-store.nix
  ];

  programs.gpg = {
    enable = true;
    package = null;
  };
}
