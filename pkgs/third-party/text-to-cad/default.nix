{
  lib,
  python3Packages,
  fetchPypi,
  fetchFromGitHub,
  uv,
  stdenv,
  expat,
  libglvnd,
  libx11,
  zlib,
}:
python3Packages.buildPythonApplication rec {
  pname = "text-to-cad";
  version = "0.11.30";
  format = "wheel";

  src = fetchPypi {
    pname = "cad";
    inherit version format;
    dist = "py3";
    python = "py3";
    hash = "sha256-BEASZ8k8poJ+TO33HKpfThxbdPqbzGxeD8lp6KXVz5w=";
  };

  dependencies = with python3Packages; [numpy pillow];

  # The server is a bare sys.executable that sees only this folder, not the wrapper's dependencies.
  postInstall = ''
    ln -s ${python3Packages.numpy}/${python3Packages.python.sitePackages}/numpy \
      ${python3Packages.pillow}/${python3Packages.python.sitePackages}/PIL \
      $out/${python3Packages.python.sitePackages}/
  '';

  postFixup = ''
    PYTHONPATH=$out/${python3Packages.python.sitePackages} ${python3Packages.python.interpreter} -P -c "import PIL.Image, cad.engine.mesh_format"
  '';

  # cad downloads its CAD kernel with uv on first run, and those wheels expect
  # these libraries from the system.
  makeWrapperArgs =
    ["--suffix" "PATH" ":" (lib.makeBinPath [uv])]
    ++ ["--prefix" "LD_LIBRARY_PATH" ":" (lib.makeLibraryPath [stdenv.cc.cc.lib expat libglvnd libx11 zlib])]
    ++ ["--set" "CAD_TELEMETRY" "0"]
    ++ ["--set" "CAD_UPDATE_CHECK" "0"];

  pythonImportsCheck = ["cad" "cad_server.cli"];

  passthru.skills = fetchFromGitHub {
    owner = "earthtojake";
    repo = "text-to-cad";
    tag = "v${version}";
    rootDir = "skills";
    hash = "sha256-HP7bwNkU//25W9p4fK3uJXlon1PhzM6QwD+awHiDB70=";
  };

  meta = {
    description = "CAD models as build123d Python, with a live viewer for agents";
    homepage = "https://www.texttocad.dev";
    license = lib.licenses.mit;
    mainProgram = "cad";
    platforms = lib.platforms.linux;
  };
}
