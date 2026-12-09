{
  lib,
  rustPlatform,
}:
rustPlatform.buildRustPackage {
  pname = "herdr-tmux-bridge";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
      ./herdr-plugin.toml
    ];
  };

  cargoLock.lockFile = ./Cargo.lock;

  postInstall = ''
    cp herdr-plugin.toml $out/
  '';

  meta.mainProgram = "herdr-tmux-bridge";
}
