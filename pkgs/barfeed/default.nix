{
  coreutils,
  lib,
  procps,
  runCommand,
  rustPlatform,
}: let
  sshSignal = 11;
  package = rustPlatform.buildRustPackage {
    pname = "barfeed";
    version = "0.1.0";

    src = lib.fileset.toSource {
      root = ./.;
      fileset = lib.fileset.unions [
        ./Cargo.toml
        ./Cargo.lock
        ./src
      ];
    };

    cargoLock.lockFile = ./Cargo.lock;

    postPatch = ''
      substituteInPlace src/main.rs \
        --replace-fail '@who@' '${lib.getExe' coreutils "who"}' \
        --replace-fail '@pkill@' '${lib.getExe' procps "pkill"}' \
        --replace-fail '@signal@' '${toString sshSignal}'
    '';

    meta = {
      description = "Native status helpers for Waybar";
      license = lib.licenses.mit;
      mainProgram = "barfeed";
    };
  };

  mkTool = name:
    runCommand name {
      meta.mainProgram = name;
    } ''
      mkdir -p $out/bin
      ln -s ${package}/bin/barfeed $out/bin/${name}
    '';
in
  package.overrideAttrs (old: {
    passthru =
      (old.passthru or {})
      // {
        battery = mkTool "waybar-battery";
        ssh = mkTool "waybar-ssh";
        sshIn = mkTool "waybar-ssh-in";
        sshOut = mkTool "waybar-ssh-out";
        inherit sshSignal;
        tailscale = mkTool "waybar-tailscale";
      };
  })
