{
  lib,
  rustPlatform,
  pkg-config,
  aws-lc,
}:
rustPlatform.buildRustPackage {
  pname = "kennel";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [./Cargo.toml ./Cargo.lock ./src];
  };

  cargoLock.lockFile = ./Cargo.lock;
  nativeBuildInputs = [pkg-config];
  buildInputs = [aws-lc];

  meta = {
    description = "Sandbox for coding agents: bwrap, allowlist proxy and credential masking";
    mainProgram = "kennel";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
  };
}
