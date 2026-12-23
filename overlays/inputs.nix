{
  inputs,
  system,
  ...
}:
with inputs; [
  (_final: _prev: {
    home-manager = home-manager.packages.${system}.home-manager.overrideAttrs (old: {
      buildCommand =
        old.buildCommand
        + ''
          substituteInPlace $out/bin/home-manager \
            --replace-fail "    presentNews" "    :"
        '';
    });
  })
  llm-agents.overlays.shared-nixpkgs
  bun2nix.overlays.default
  (_final: prev: {
    pythonPackagesExtensions =
      prev.pythonPackagesExtensions
      ++ [
        (_pythonFinal: pythonPrev: {
          nanoemoji = pythonPrev.nanoemoji.overridePythonAttrs (old: {
            src = old.src.overrideAttrs (_: {
              outputHash = "sha256-FysyKC01XBnRiur5RR9fcsTxQqE8x0JJHSoe3q6JtKc=";
            });
          });
        })
      ];
  })
  hyprdysmorphic.overlays.default
  (_final: prev: let
    hd = hyprdysmorphic.inputs;
    # Each hypr flake builds in its own nixpkgs instance, so the patched
    # toolkit has to be handed to every consumer.
    hyprtoolkit = hd.hyprtoolkit.packages.${system}.hyprtoolkit.overrideAttrs (old: {
      patches = (old.patches or []) ++ [./patches/hyprtoolkit/qualify-screencopy-pixel-buffer.patch];
    });
    libinput = prev.libinput.overrideAttrs (old: {
      patches = (old.patches or []) ++ [./patches/libinput/ignore-hovering-former-palms.patch];
    });
    aquamarine = hd.aquamarine.packages.${system}.aquamarine.override {inherit libinput;};
    hyprland-guiutils = hd.hyprland-guiutils.packages.${system}.hyprland-guiutils.override {inherit hyprtoolkit;};
    hyprtoolkit-lua = hd.hyprland.inputs.hyprtoolkit-lua.packages.${system}.hyprtoolkit-lua.override {inherit hyprtoolkit;};
  in {
    hyprland = prev.hyprland.override {inherit aquamarine libinput hyprtoolkit hyprland-guiutils hyprtoolkit-lua;};
    xdg-desktop-portal-hyprland = prev.xdg-desktop-portal-hyprland.override {inherit hyprtoolkit;};
    hyprlauncher = prev.hyprlauncher.override {inherit hyprtoolkit;};
    hyprscreenshot = prev.hyprscreenshot.override {inherit hyprtoolkit;};
  })
  nixpkgs-extra.overlays.default
  agentic-flake.overlays.default
  helium.overlays.default
]
