{
  pkgs,
  lib,
  ...
}: let
  radar = (lib.importTOML "${pkgs.herdr-radar}/share/herdr-radar/managed.toml").ui.sidebar;

  atMost16 = what: list:
    assert lib.assertMsg (builtins.length list <= 16) "herdr drops the whole config past 16 ${what}"; list;

  mkCell = token: fg: {
    inherit token fg;
    bold = false;
    dim = false;
  };

  has = prefix: cell: cell ? token && lib.hasPrefix prefix cell.token;

  techRule = codepoint: fg: {
    contains = builtins.fromJSON ''"\u${codepoint}"'';
    inherit fg;
  };
  techRules = {
    expo = techRule "e7ba" "#e9e9f0";
    encore = techRule "f233" "#a78bfa";
    docker = techRule "f308" "#2496ed";
    rust = techRule "e7a8" "#dea584";
    go = techRule "e627" "#00add8";
    zig = techRule "e6a9" "#f7a41d";
    python = techRule "e73c" "#ffd43b";
    php = techRule "e73d" "#777bb4";
    swift = techRule "e755" "#f05138";
    kotlin = techRule "e634" "#7f52ff";
    lua = techRule "e620" "#51a0cf";
    cpp = techRule "e646" "#659ad2";
    typescript = techRule "e628" "#3178c6";
    node = techRule "e718" "#5fa04e";
    nix = techRule "f313" "#7ebae4";
    git = techRule "e702" "#f1502f";
  };
  techCell = token:
    mkCell token "#9a9eb3"
    // {rules = atMost16 "rules per token" (builtins.attrValues techRules);};

  agentRow = row: let
    split = lib.partition (has "$title_") row;
    title = map (cell: cell // {bold = true;}) split.right;
    details =
      lib.concatMap (cell: [cell] ++ lib.optional (has "$logo_stale" cell) (techCell "$tech")) split.wrong
      ++ [
        (mkCell "$group" "#8b8e9c")
        (mkCell "$group_stale" "#8b8e9c")
        (mkCell "$owner" "#6aa84f")
      ];
  in
    if lib.any (has "$group_stale") row
    then []
    else if title == []
    then [row]
    else [title details];
  agentRows = lib.concatMap agentRow;

  spaceRow = row:
    atMost16 "tokens per row" (
      lib.concatMap (cell: lib.optional (has "$space_label" cell) (techCell "$icon") ++ [cell])
      (lib.filter (cell: !has "$space_working_kimchi" cell) row)
    );
in {
  programs.herdr.settings.ui.sidebar = lib.recursiveUpdate radar {
    agents.rows = agentRows radar.agents.rows;
    agents.rows_by_agent = lib.mapAttrs (_: agentRows) radar.agents.rows_by_agent;
    spaces.rows = map spaceRow radar.spaces.rows;
  };
}
