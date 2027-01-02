{
  config,
  pkgs,
  lib,
  ...
}: {
  imports = [
    ./options.nix
    ./fork.nix
    ./hub.nix
    ./keys.nix
    ./sidebar.nix
    ./theme.nix
  ];

  programs.herdr = {
    enable = true;

    core.package = pkgs.llm-agents.herdr-core;

    desktop = {
      enable = true;
      package = pkgs.llm-agents.herdr-app;
      mutableSettings = true;
      settings.telemetry = false;
    };

    plugins = with pkgs; [
      herdr-autoname
      herdr-freezer
      herdr-pluck
      herdr-radar
      herdr-sesh
      herdr-tmux-bridge
    ];

    sessionVariables = {
      # herdr relays kitty graphics (placeholders, shm) but answers XTVERSION as
      # itself, and Claude Code only trusts kitty or ghostty there.
      CLAUDE_CODE_FORCE_TERMINAL_IMAGES = "1";
      CLAUDE_CODE_RESUME_INTERRUPTED_TURN = "1";
    };

    settings = {
      onboarding = false;
      update.version_check = false;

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
    };
  };

  # An override replaces the whole manifest; extend the bundled one so it
  # follows herdr bumps.
  xdg.configFile."herdr/agent-detection/claude.toml".text = lib.concatMapStringsSep "\n" builtins.readFile [
    "${pkgs.herdr.src}/src/detect/manifests/claude.toml"
    ./claude-detection.toml
  ];

  xdg.dataFile.fonts = {
    source = "${pkgs.herdr-radar}/share/fonts/truetype";
    recursive = true;
  };

  home.packages = [pkgs.herdr-freezer];

  programs.zsh.initContent = lib.mkAfter ''
    source ${pkgs.herdr-autoname}/shell/hook.zsh
    source ${pkgs.herdr-freezer}/shell/hook.zsh
  '';
}
