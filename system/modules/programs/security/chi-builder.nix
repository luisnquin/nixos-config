{
  config,
  pkgs,
  ...
}: {
  users.users.chi-builder = {
    isNormalUser = true;
    shell = pkgs.bash;
    openssh.authorizedKeys.keys = ["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAID/kzGM558PdaO3jvTQPXReanQPjAu68Oo46wvLI2Uzh chi@chimera"];
  };

  services.openssh.settings.AllowUsers = ["chi-builder"];
  nix.settings.allowed-users = ["chi-builder"];

  preservation.preserveAt."/persist".directories = [
    {
      directory = "/home/chi-builder";
      inherit (config.users.users.chi-builder) group;
      user = "chi-builder";
      mode = "0700";
    }
  ];
}
