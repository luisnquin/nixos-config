{
  lib,
  rustPlatform,
  pkg-config,
  aws-lc,
  alsa-lib,
}:
rustPlatform.buildRustPackage {
  pname = "kennel";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [./Cargo.toml ./Cargo.lock ./src ./alsa];
  };

  cargoLock.lockFile = ./Cargo.lock;
  nativeBuildInputs = [pkg-config];
  buildInputs = [aws-lc alsa-lib];

  postInstall = ''
    mkdir -p $out/lib
    $CC -shared -fPIC -DPIC -O2 -Wall -o $out/lib/libasound_module_pcm_kennel.so alsa/kennel.c -lasound
  '';

  meta = {
    description = "Sandbox for coding agents: bwrap, allowlist proxy and credential masking";
    mainProgram = "kennel";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
  };
}
