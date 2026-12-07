{
  inputs,
  system,
  ...
}: {
  shared.ghostty = {
    enable = true;
    # GTK 4.20 stopped falling back to built-in dead-key/compose handling on
    # Wayland when no input method framework is present, which breaks accents
    # (´ ^ ¨ ~) in GTK4 terminals. Force the legacy "simple" IM module so dead
    # keys compose again. See https://github.com/ghostty-org/ghostty/discussions/8899
    package = inputs.ghostty.packages.${system}.default.overrideAttrs (old: {
      patches =
        (old.patches or [])
        ++ [
          ./patches/tmux-osc7-passthrough.patch
        ];

      preFixup =
        (old.preFixup or "")
        + ''
          gappsWrapperArgs+=(--set-default GTK_IM_MODULE simple)
        '';
    });
    settings = {
      font-size = "10.8";
      gtk-titlebar = "false";
      window-show-tab-bar = "never";
      font-codepoint-map = "U+E1A0-U+E1BA,U+E1C0-U+E1C5=Herdr Agent Icons Max";
    };
  };
}
