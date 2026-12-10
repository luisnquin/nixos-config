{
  writeShellApplication,
  git,
  jq,
  coreutils,
  less,
}:
writeShellApplication {
  name = "herdr-turn";
  runtimeInputs = [git jq coreutils less];
  text = builtins.readFile ./herdr-turn.sh;
}
