{
  config,
  lib,
  pkgs,
  ...
}: {
  # https://nixos.wiki/wiki/Nvidia"
  services.xserver.videoDrivers = ["nvidia"];
  services.switcherooControl.enable = true;

  # boot.blacklistedKernelModules = ["nouveau"];
  # boot.initrd.kernelModules = ["nvidia" "nvidia_modeset" "nvidia-uvm" "nvidia_drm" "kvm-intel"];

  # nvidia autoloads from its PCI modalias; nvidia_drm follows via udev.
  environment.etc."modules-load.d/nixos.conf".source = lib.mkForce (pkgs.writeText "nixos.conf" (
    lib.concatLines (lib.subtractLists ["nvidia" "nvidia_modeset" "nvidia_drm"] config.boot.kernelModules)
  ));
  services.udev.extraRules = ''
    ACTION=="add", SUBSYSTEM=="module", KERNEL=="nvidia", RUN+="${pkgs.kmod}/bin/modprobe nvidia_drm"
  '';

  hardware = {
    # renamed from `hardware.opengl`
    graphics = {
      enable = true;
      enable32Bit = true;
      extraPackages = [pkgs.intel-media-driver];
    };

    nvidia = {
      modesetting.enable = true;
      # nvidia open kernel modules, not nouveau
      open = false;
      nvidiaSettings = true; # `$ nvidia-settings`

      powerManagement = {
        enable = true;
        finegrained = true;
      };

      prime = {
        allowExternalGpu = false;

        # Values below differ from laptop to laptop
        nvidiaBusId = "PCI:1:0:0";
        intelBusId = "PCI:0:2:0";

        # recommended by nvidia
        offload = {
          enable = true;
          enableOffloadCmd = true;
        };
      };

      package = let
        inherit (config.boot.kernelPackages) nvidiaPackages;
      in
        # Avoids NVIDIA/open-gpu-kernel-modules#1540 in 620. Return to production
        # once a release there has the fix from PR 1542.
        # Risk: CVE-2026-65152 (local privilege escalation) is fixed in 620.73.04;
        # NVIDIA does not say whether 615 is affected, so assume it is.
        nvidiaPackages.new_feature;
    };
  };
}
