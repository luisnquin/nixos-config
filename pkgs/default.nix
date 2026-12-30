# Everything this repo defines itself, reachable as `pkgs.<name>` through the
# overlay in overlays/nixpkgs.nix. First-party packages keep their source
# vendored in-tree; ./third-party holds derivations over fetched upstreams.
pkgs:
{
  agent-guard = pkgs.callPackage ./agent-guard {};
  agent-picker = pkgs.callPackage ./agent-picker {};
  cccstatusline = pkgs.callPackage ./cccstatusline {};
  chat-clean = pkgs.callPackage ./chat-clean {};
  pile = pkgs.callPackage ./pile {};
  dawdle = pkgs.callPackage ./dawdle {};
  drift = pkgs.callPackage ./drift {};
  herdr-autoname = pkgs.callPackage ./herdr-autoname {};
  herdr-freezer = pkgs.callPackage ./herdr-freezer {};
  herdr-radar = pkgs.callPackage ./herdr-radar {};
  herdr-tmux-bridge = pkgs.callPackage ./herdr-tmux-bridge {};
  herdr-turn = pkgs.callPackage ./herdr-turn {};
  kennel = pkgs.callPackage ./kennel {};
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
