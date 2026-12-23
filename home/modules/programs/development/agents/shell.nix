{pkgs, ...}: {
  home.packages = [pkgs.agent-picker pkgs.winnow];

  programs.zsh.initContent = builtins.readFile (builtins.path {
    name = "agents-shrc";
    path = ./shell.zsh;
  });
}
