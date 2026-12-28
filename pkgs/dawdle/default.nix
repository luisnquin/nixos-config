{
  lib,
  rustPlatform,
}:
rustPlatform.buildRustPackage {
  pname = "dawdle";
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

  meta = {
    description = "Records how long each agent tool call took and ranks where the time goes";
    mainProgram = "dawdle";
    license = lib.licenses.mit;
    platforms = lib.platforms.unix;
  };
}
