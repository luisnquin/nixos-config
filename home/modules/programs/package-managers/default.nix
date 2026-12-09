{inputs, ...}: {
  imports = [
    inputs.nix-flatpak.homeManagerModules.nix-flatpak
  ];

  services.flatpak.enable = true;
  services.flatpak.update.auto = {
    enable = true;
    onCalendar = "weekly";
  };

  nix.gc = {
    automatic = true;
    dates = ["daily"];
    options = "--delete-older-than 3d";
    persistent = true;
  };
}
