{
  programs.github-tools = {
    enable = true;
    act = true;
    cli = true; # gh
    tui = true; # ght
  };

  programs.gh.settings = {
    git_protocol = "https";
    aliases.co = "pr checkout";
  };
}
