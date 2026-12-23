{
  lib,
  stdenv,
  sqlite,
}:
stdenv.mkDerivation {
  pname = "agent-picker";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./agent-picker.c
      ./test.sh
    ];
  };

  strictDeps = true;
  buildInputs = [sqlite];

  buildPhase = ''
    runHook preBuild
    $CC -std=gnu17 -O2 -Wall -Wextra -Werror -o agent-picker agent-picker.c -lsqlite3
    runHook postBuild
  '';

  doCheck = true;
  nativeCheckInputs = [sqlite];
  checkPhase = ''
    runHook preCheck
    bash test.sh "$PWD/agent-picker"
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    install -Dm755 -t $out/bin agent-picker
    runHook postInstall
  '';

  meta = {
    description = "pick a coding agent with its directories or a past conversation, and print the command";
    mainProgram = "agent-picker";
    license = lib.licenses.mit;
  };
}
