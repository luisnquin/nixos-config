{
  lib,
  buildGoModule,
  fetchFromGitHub,
}:
buildGoModule rec {
  pname = "bambu";
  version = "0.3.0-unstable-2026-12-14";

  src = fetchFromGitHub {
    owner = "voska";
    repo = "bambu";
    rev = "42470bc104b4f5ce64480594f2f0a340c28b4e80";
    hash = "sha256-CU/0OFTdQH5GdH14KMwa0m0HPPS6S0sKFr7Ta4uFwL8=";
  };

  patches = [
    ./access-code-from-file.patch
    ./run-flatpak-studio-sandboxed.patch
  ];

  vendorHash = "sha256-Bw65j9owt64ljvmaCQhJ5uMxqtfabf+78adyk1KLLz4=";

  subPackages = ["cmd/bambu"];

  env.CGO_ENABLED = 0;

  ldflags = [
    "-s"
    "-w"
    "-X=main.version=${version}"
  ];

  meta = {
    description = "Slice, check and monitor Bambu Lab prints over LAN";
    homepage = "https://github.com/voska/bambu";
    license = lib.licenses.mit;
    mainProgram = "bambu";
  };
}
