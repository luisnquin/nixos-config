{
  lib,
  stdenv,
  cjson,
  curl,
  gitMinimal,
}:
stdenv.mkDerivation {
  pname = "cccstatusline";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./cccstatusline.c
      ./test.sh
    ];
  };

  buildInputs = [cjson];

  buildPhase = ''
    runHook preBuild
    $CC -O2 -Wall -Wextra -Werror \
      -DGIT='"${lib.getExe gitMinimal}"' -DCURL='"${lib.getExe curl}"' \
      cccstatusline.c -o cccstatusline -lcjson -lm
    runHook postBuild
  '';

  doCheck = true;
  nativeCheckInputs = [gitMinimal];
  checkPhase = ''
    runHook preCheck
    bash test.sh ./cccstatusline
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    install -Dm755 cccstatusline $out/bin/cccstatusline
    runHook postInstall
  '';

  meta = {
    description = "Claude Code status line for model, context, git and usage limits";
    mainProgram = "cccstatusline";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
  };
}
