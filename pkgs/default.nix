# Everything this repo defines itself, reachable as `pkgs.<name>` through the
# overlay in overlays/nixpkgs.nix. First-party packages keep their source
# vendored in-tree; ./third-party holds derivations over fetched upstreams.
pkgs:
{
  cccstatusline = pkgs.callPackage ./cccstatusline {};
  ee-workbench = pkgs.callPackage ./ee-workbench {};
  pile = pkgs.callPackage ./pile {};
  drift = pkgs.callPackage ./drift {};
  heft = pkgs.callPackage ./heft {};
  herdr-autoname = pkgs.callPackage ./herdr-autoname {};
  herdr-radar = pkgs.callPackage ./herdr-radar {};
  herdr-recall = pkgs.callPackage ./herdr-recall {};
  herdr-tmux-bridge = pkgs.callPackage ./herdr-tmux-bridge {};
  herdr-turn = pkgs.callPackage ./herdr-turn {};
  mcp-gateway = pkgs.callPackage ./mcp-gateway {};
  outage = pkgs.callPackage ./outage {};
  phone = pkgs.callPackage ./phone {};
  pinentry-gate = pkgs.callPackage ./pinentry-gate {};
  redact-secrets = pkgs.callPackage ./redact-secrets {};
  setup = pkgs.callPackage ./setup {};
  barfeed = pkgs.callPackage ./barfeed {};
  ttygate = pkgs.callPackage ./ttygate {};
  tripwire = pkgs.callPackage ./tripwire {};
  winnow = pkgs.callPackage ./winnow {};
}
// import ./third-party pkgs
