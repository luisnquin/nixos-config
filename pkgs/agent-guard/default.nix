{
  lib,
  stdenv,
  gitMinimal,
}:
stdenv.mkDerivation {
  pname = "agent-guard";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [./src ./test];
  };

  env.NIX_CFLAGS_COMPILE = "-std=c11 -D_DEFAULT_SOURCE -Wall -Wextra -Wshadow -Werror";

  buildPhase = ''
    runHook preBuild
    $CC -O2 src/*.c -o agent-guard
    runHook postBuild
  '';

  doCheck = true;
  nativeCheckInputs = [gitMinimal];
  checkPhase = ''
    runHook preCheck
    $CC -g test/rules.c src/rules.c src/shell.c src/util.c -o test-rules
    ./test-rules
    sh test/cli.sh "$PWD/agent-guard"
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    install -Dm755 agent-guard -t $out/bin
    runHook postInstall
  '';

  meta = {
    description = "PreToolUse hook that refuses risky shell commands and asks before the account email leaves";
    mainProgram = "agent-guard";
    platforms = lib.platforms.unix;
  };
}
