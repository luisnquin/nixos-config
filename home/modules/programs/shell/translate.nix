{
  programs.translate-shell = {
    enable = true;
    settings.join-sentence = true;
  };

  home.shellAliases = {
    es = "noglob trans en:es";
    en = "noglob trans es:en";
  };
}
