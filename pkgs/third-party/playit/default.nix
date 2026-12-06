{
  fetchFromGitHub,
  rustPlatform,
}:
rustPlatform.buildRustPackage rec {
  pname = "playit";
  version = "2.1.0";

  src = fetchFromGitHub {
    owner = "playit-cloud";
    repo = "playit-agent";
    tag = "v${version}";
    hash = "sha256-6MOeXcgpbu72e9Banx/uPAXame9Vv4UA5S19Nq0Zaj8=";
  };

  cargoHash = "sha256-OYRF9ManXidmV3qntz0I3zTHb3W2obwLSydZ5MlytEU=";

  # The workspace also holds the egui window and the Windows/macOS tray; only the daemon and its CLI matter here.
  cargoBuildFlags = ["--package" "playitd" "--package" "playit-cli"];
  cargoTestFlags = cargoBuildFlags;

  meta.mainProgram = "playitd";
}
