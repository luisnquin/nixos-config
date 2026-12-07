{
  lib,
  stdenvNoCC,
  fetchFromGitHub,
  nodejs,
  herdr,
}:
stdenvNoCC.mkDerivation {
  pname = "herdr-radar";
  version = "1.5.2";

  src = fetchFromGitHub {
    owner = "hhdebb";
    repo = "herdr-radar";
    rev = "8619655557a4d2c2852e819d424e4af4ed83e4b1";
    hash = "sha256-/9+To9UWOVlyGYelftpxwsbn/ApASoByIwjm6tYx8v4=";
  };

  nativeBuildInputs = [nodejs herdr];

  # herdr rejects the whole config over an unknown rows_by_agent key, so
  # only its bundled detectors may be named.
  buildPhase = ''
    runHook preBuild
    export XDG_CONFIG_HOME=$TMPDIR/cfg XDG_STATE_HOME=$TMPDIR/state HERDR_PLUGIN_CONFIG_DIR=$TMPDIR/pcfg
    mkdir -p $XDG_CONFIG_HOME/herdr $XDG_STATE_HOME/herdr/agent-detection $HERDR_PLUGIN_CONFIG_DIR
    ln -s ${herdr.src}/src/detect/manifests $XDG_STATE_HOME/herdr/agent-detection/remote
    printf '[theme]\nname = "catppuccin"\n\n[ui]\n' > $XDG_CONFIG_HOME/herdr/config.toml
    printf 'variant = "font"\nfollow_appearance = false\n' > $HERDR_PLUGIN_CONFIG_DIR/config.toml
    node bin/configure.js --apply
    runHook postBuild
  '';

  installPhase = ''
    runHook preInstall
    mkdir -p $out/share/herdr-radar $out/share/fonts/truetype
    cp -r assets bin dist lib shell herdr-plugin.toml package.json $out/
    cp $XDG_CONFIG_HOME/herdr/config.toml $out/share/herdr-radar/managed.toml
    hash=$(sha256sum dist/HerdrAgentIconsMax-Regular.ttf | cut -c1-8)
    cp dist/HerdrAgentIconsMax-Regular.ttf $out/share/fonts/truetype/HerdrAgentIconsMax-$hash.ttf
    substituteInPlace $out/herdr-plugin.toml --replace-fail '["node",' '["${lib.getExe nodejs}",'
    runHook postInstall
  '';

  meta.license = lib.licenses.mit;
}
