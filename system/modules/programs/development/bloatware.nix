{pkgs, ...}: {
  programs.java = {
    enable = true;
    package = pkgs.jdk25;
  };

  # 30 min, for every user; overrides any gradle.properties.
  environment.sessionVariables.GRADLE_OPTS = "-Dorg.gradle.daemon.idletimeout=1800000";
}
