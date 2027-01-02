{
  pkgs,
  lib,
  ...
}: {
  programs.herdr.settings.keys = {
    split_vertical = ["prefix+v" "prefix+percent" "prefix+|" "prefix+backtick"];
    split_horizontal = ["prefix+s" "prefix+double_quote" "prefix+minus" "prefix+slash"];
    settings = "prefix+shift+s";
    rename_tab = "prefix+comma";

    next_workspace = "prefix+tab";
    previous_workspace = "prefix+shift+tab";

    command = [
      {
        key = "prefix+alt+g";
        type = "pane";
        command = "lazygit";
        description = "lazygit";
      }
      {
        key = "prefix+alt+r";
        type = "popup";
        width = "80%";
        height = "60%";
        command = "${lib.getExe pkgs.herdr-freezer} show | ${lib.getExe' pkgs.less "less"} -R";
        description = "what each pane was running";
      }
      {
        key = "prefix+p";
        type = "popup";
        width = "80%";
        height = "80%";
        command = "${lib.getExe pkgs.herdr-freezer} pick";
        description = "freeze or thaw spaces";
      }
      {
        key = "prefix+d";
        type = "popup";
        width = "90%";
        height = "85%";
        command = "${lib.getExe pkgs.herdr-turn} show";
        description = "what the focused agent changed since your last prompt";
      }
    ];
  };
}
