{
  config,
  pkgs,
  lib,
  ...
}: let
  # Stopgap: own plugins.json declaratively until the herdr module exposes a
  # native `plugins` option. importTOML reads each manifest at eval time (IFD).
  plugins = [
    pkgs.herdr-autoname
    pkgs.herdr-freezer
    pkgs.herdr-pluck
    pkgs.herdr-radar
    pkgs.herdr-sesh
    pkgs.herdr-tmux-bridge
  ];

  pluginEntry = pkg: let
    manifest = builtins.fromTOML (builtins.unsafeDiscardStringContext (builtins.readFile "${pkg}/herdr-plugin.toml"));
  in {
    plugin_id = manifest.id;
    name = manifest.name;
    version = manifest.version;
    min_herdr_version = manifest.min_herdr_version or "";
    manifest_path = "${pkg}/herdr-plugin.toml";
    plugin_root = "${pkg}";
    enabled = true;
    source.kind = "local";
  };

  pluginRegistry = pkgs.writeText "herdr-plugins.json" (
    builtins.toJSON (map pluginEntry plugins)
  );

  radar = (lib.importTOML "${pkgs.herdr-radar}/share/herdr-radar/managed.toml").ui;

  ownerCell = {
    token = "$owner";
    fg = "#6aa84f";
    bold = false;
    dim = false;
  };
  nameCells =
    map (token: {
      inherit token;
      fg = "#8b8e9c";
      bold = false;
      dim = false;
    }) ["$group" "$group_stale"];
  titleFirst = lib.concatMap (row: let
    has = prefix: cell: builtins.isAttrs cell && lib.hasPrefix prefix cell.token;
    split = lib.partition (has "$title_") row;
    withTech = lib.concatMap (cell: [cell] ++ lib.optional (has "$logo_stale" cell) (iconCell // {token = "$tech";}));
  in
    if lib.any (has "$group_stale") row
    then []
    else if split.right == []
    then [row]
    else [
      (map (cell: cell // {bold = true;}) split.right)
      (withTech split.wrong ++ nameCells ++ [ownerCell])
    ]);

  glyph = hex: builtins.fromJSON ''"\u${hex}"'';
  techColors = {
    expo = ["e7ba" "#e9e9f0"];
    encore = ["f233" "#a78bfa"];
    docker = ["f308" "#2496ed"];
    rust = ["e7a8" "#dea584"];
    go = ["e627" "#00add8"];
    zig = ["e6a9" "#f7a41d"];
    python = ["e73c" "#ffd43b"];
    php = ["e73d" "#777bb4"];
    swift = ["e755" "#f05138"];
    kotlin = ["e634" "#7f52ff"];
    lua = ["e620" "#51a0cf"];
    cpp = ["e646" "#659ad2"];
    typescript = ["e628" "#3178c6"];
    node = ["e718" "#5fa04e"];
    nix = ["f313" "#7ebae4"];
    git = ["e702" "#f1502f"];
  };
  iconCell = {
    token = "$icon";
    fg = "#9a9eb3";
    bold = false;
    dim = false;
    rules = assert lib.assertMsg (builtins.length (builtins.attrNames techColors) <= 16) "herdr drops the whole config past 16 rules per token";
      lib.mapAttrsToList (_: tech: {
        contains = glyph (builtins.elemAt tech 0);
        fg = builtins.elemAt tech 1;
      })
      techColors;
  };
  withIcon = map (row: let
    out =
      lib.concatMap (cell:
        if !builtins.isAttrs cell
        then [cell]
        else if cell.token == "$space_label"
        then [iconCell cell]
        else lib.optional (cell.token != "$space_working_kimchi") cell)
      row;
  in
    assert lib.assertMsg (builtins.length out <= 16) "herdr drops the whole config past 16 tokens per row"; out);

  sidebar = lib.recursiveUpdate radar.sidebar {
    agents.rows = titleFirst radar.sidebar.agents.rows;
    agents.rows_by_agent = lib.mapAttrs (_: titleFirst) radar.sidebar.agents.rows_by_agent;
    spaces.rows = withIcon radar.sidebar.spaces.rows;
  };

  fork = pkgs.writeShellApplication {
    name = "herdr-fork";
    runtimeInputs = [pkgs.herdr pkgs.jq];
    text = ''
      pane=$(herdr pane get "$HERDR_ACTIVE_PANE_ID" | jq -c .result.pane)
      id=$(jq -r 'select(.agent == "claude") | .agent_session.value // empty' <<<"$pane")
      if [ -z "$id" ]; then
        herdr notification show "fork" --body "focused pane has no claude session"
        exit 0
      fi
      new=$(herdr pane split "$HERDR_ACTIVE_PANE_ID" --direction right --cwd "$(jq -r .cwd <<<"$pane")" --focus | jq -r .result.pane.pane_id)
      herdr pane run "$new" "CLAUDE_CODE_RESUME_INTERRUPTED_TURN=0 claude --resume $id --fork-session"
    '';
  };

  hubUp = pkgs.writeShellScript "herdr-hub-up" ''
    ${lib.getExe pkgs.herdr} --session hub status server | ${lib.getExe pkgs.gnugrep} -q '^status: running'
  '';

  hubReady = pkgs.writeShellScript "herdr-hub-ready" ''
    for _ in $(seq 100); do
      ${hubUp} && exit 0
      sleep 0.1
    done
    exit 1
  '';
in {
  systemd.user.services.herdr-hub = {
    Unit = {
      Description = "herdr hub server";
      X-SwitchMethod = "keep-old";
    };

    Service = {
      ExecCondition = "${pkgs.runtimeShell} -c '! ${hubUp}'";
      ExecStart = "${lib.getExe pkgs.herdr} server";
      ExecStartPost = "${hubReady}";
      WorkingDirectory = "%h";
      Environment = [
        "HERDR_SESSION=hub"
        "ZDOTDIR=${config.programs.zsh.dotDir}"
        "WAYLAND_DISPLAY=wayland-1"
        "DISPLAY=:0"
        "TMUX_TMPDIR=%t"
      ];
      Restart = "on-failure";
      RestartSec = 2;
    };

    Install.WantedBy = ["default.target"];
  };

  programs.herdr = {
    enable = true;

    core.package = pkgs.llm-agents.herdr-core;

    desktop = {
      enable = true;
      package = pkgs.llm-agents.herdr-app;
      mutableSettings = true;
      settings.telemetry = false;
    };

    settings = {
      onboarding = false;
      update.version_check = false;

      # "terminal" keeps every background at Reset, which is what makes the
      # sidebar translucent — a named theme would paint panel_bg opaque. It also
      # collapses mauve, subtext0 and overlay0 onto the same ANSI gray, so the
      # branch, the space name and the muted rows all read alike. Pin the
      # foreground tokens to rose-pine and leave the backgrounds untouched.
      theme = {
        name = "terminal";

        custom = {
          active_row_bg = "#2f2b45";
          accent = "#9ccfd8";
          overlay0 = "#6e6a86";
          overlay1 = "#908caa";
          subtext0 = "#908caa";
          mauve = "#c4a7e7";
          red = "#eb6f92";
          yellow = "#f6c177";
          green = "#31748f";
          teal = "#9ccfd8";
          blue = "#3e8fb0";
          peach = "#ebbcba";
        };
      };

      terminal.new_cwd = "follow";
      worktrees.directory = "~/.herdr/worktrees";
      session.resume_agents_on_restore = true;

      ui = {
        hide_tab_bar_when_single_tab = true;
        agent_panel_sort = "spaces";
        sound.enabled = true;

        toast = {
          delivery = "system";
          delay_seconds = 1;
        };

        inherit sidebar;

        tab_bar_right_separator = " · ";
        tab_bar_right = [
          {
            type = "command";
            command = ''cat "${config.xdg.stateHome}/herdr/plugins/hhdebb.herdr-radar/tabbar''${HERDR_SESSION:+-$HERDR_SESSION}.txt"'';
            interval_seconds = 6;
            timeout_seconds = 2;
          }
        ];
      };

      keys = {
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
          {
            key = "prefix+f";
            type = "shell";
            command = lib.getExe fork;
            description = "fork the focused claude conversation into a split";
          }
        ];
      };
    };
  };

  # Real file, not a symlink: herdr rewrites plugins.json under a lock.
  home.activation.herdrPluginRegistry = lib.hm.dag.entryAfter ["writeBoundary"] ''
    run install -Dm644 ${pluginRegistry} "$HOME/.config/herdr/plugins.json"
  '';

  # An override replaces the whole manifest; extend the bundled one so it
  # follows herdr bumps.
  xdg.configFile."herdr/agent-detection/claude.toml".text =
    builtins.readFile "${pkgs.herdr.src}/src/detect/manifests/claude.toml"
    + ''

      [[rules]]
      id = "blindfold_secret_prompt"
      state = "blocked"
      priority = 960
      region = "whole_recent"
      visible_blocker = true
      line_regex = [
        '(?i)the agent asks for [a-z_][a-z0-9_]*[\s│┃]*$',
        '(?i)\bfrom clipboard[\s│┃]*$',
      ]
    '';

  xdg.dataFile.fonts = {
    source = "${pkgs.herdr-radar}/share/fonts/truetype";
    recursive = true;
  };

  home.packages = [pkgs.herdr-freezer];

  programs.zsh.initContent = lib.mkAfter ''
    source ${pkgs.herdr-autoname}/shell/hook.zsh
    source ${pkgs.herdr-freezer}/shell/hook.zsh

    # herdr relays kitty graphics (placeholders, shm) but answers XTVERSION as
    # itself, and Claude Code only trusts kitty or ghostty there.
    [[ -n "''${HERDR_ENV:-}" ]] && export CLAUDE_CODE_FORCE_TERMINAL_IMAGES=1

    [[ -n "''${HERDR_ENV:-}" ]] && export CLAUDE_CODE_RESUME_INTERRUPTED_TURN=1
  '';
}
