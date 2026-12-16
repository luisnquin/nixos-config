# Upstream programs packaged here instead of pulled from a shared package flake:
# each one is a derivation over a fetched source, so a bump is a version and a
# hash in a single file. First-party packages sit one level up.
pkgs: {
  bambu = pkgs.callPackage ./bambu {};
  chrome-devtools-mcp = pkgs.callPackage ./chrome-devtools-mcp {};
  davinci-resolve-mcp = pkgs.callPackage ./davinci-resolve-mcp {};
  herdr-pluck = pkgs.callPackage ./herdr-pluck {};
  herdr-sesh = pkgs.callPackage ./herdr-sesh {};
  knots = pkgs.callPackage ./knots {};
  linear-tui = pkgs.callPackage ./linear-tui {};
  pen-dev = pkgs.callPackage ./pen-dev {};
  inherit (pkgs.callPackages ./pi-packages {}) pi-diff-review pi-subagents;
  px0 = pkgs.callPackage ./px0 {};
  text-to-cad = pkgs.callPackage ./text-to-cad {};
  vimix-gtk-themes = pkgs.callPackage ./vimix-gtk-themes {};
}
