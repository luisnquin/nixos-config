{inputs, ...}: {
  imports = [inputs.rex.homeModules.default];

  programs.rex.sshGuard = false;

  services.rex = {
    enable = true;
    environment = {
      WAYLAND_DISPLAY = "wayland-1";
      DISPLAY = ":0";
    };
  };
}
