{
  mkAgentKit,
  config,
  pkgs,
  lib,
  ...
}: let
  kit = mkAgentKit {};
  sources = builtins.mapAttrs (_: pkgs.fetchFromGitHub) (lib.importJSON ./plugins-sources.json);

  chatClean = pkgs.applyPatches {
    name = "chat-clean";
    src = sources.chat-clean;
    postPatch = ''
      substituteInPlace hooks/register.tsx \
        --replace-fail 'clock.every(70,' 'clock.every(560,' \
        --replace-fail 'sweepRef)) ?? 0) >> 3) % 4' 'sweepRef)) ?? 0)) % 4' \
        --replace-fail 'clock.every(120,' 'clock.every(240,'
    '';
  };

  dawdleAlert = pkgs.writeShellApplication {
    name = "dawdle-alert";
    runtimeInputs = [pkgs.dawdle pkgs.libnotify];
    text = ''
      slower=$(dawdle slower)
      [ -z "$slower" ] || notify-send -a dawdle "Slower tool calls this week" "$slower"
    '';
  };
in {
  imports = [
    ./hooks.nix
  ];

  home.packages = [pkgs.llm-agents.claude-agent-acp pkgs.dawdle];

  systemd.user = {
    services.dawdle-alert = {
      Unit.Description = "Notify when agent tool calls got slower";
      Service = {
        Type = "oneshot";
        ExecStart = lib.getExe dawdleAlert;
      };
    };

    timers.dawdle-alert = {
      Unit.Description = "Compare agent tool call durations weekly";
      Timer = {
        OnCalendar = "weekly";
        Persistent = true;
      };
      Install.WantedBy = ["timers.target"];
    };
  };

  # not `programs.claude-code.plugins`: its per-entry links put mod files
  # outside the plugin directory, which claude refuses. Copied, not linked:
  # claude reloads a mod whenever a watched file's ctime moves, and with
  # auto-optimise-store every dirty-tree flake copy hardlinks the same inodes
  home.activation.claudeMods = let
    skills = "${config.programs.claude-code.configDir}/skills";
    stamps = "${config.xdg.stateHome}/claude-mods";
  in
    lib.hm.dag.entryAfter ["linkGeneration"] ''
      claudeMod() {
        local dst="${skills}/$1" stamp="${stamps}/$1"
        [ "$(cat "$stamp" 2>/dev/null)" = "$2" ] && [ -d "$dst" ] && [ ! -L "$dst" ] && return
        run rm -rf "$dst.new"
        run cp -rL --no-preserve=mode,ownership "$2" "$dst.new"
        run rm -rf "$dst"
        run mv "$dst.new" "$dst"
        [[ -v DRY_RUN ]] || printf '%s\n' "$2" > "$stamp"
      }
      run mkdir -p "${skills}" "${stamps}"
      claudeMod phone ${pkgs.phone.claudePlugin}
      claudeMod chat-clean ${chatClean}
    '';

  programs.claude-code = {
    enable = true;
    mutableSettings = false;
    package = pkgs.llm-agents.claude-code;
    enableMcpIntegration = true;
    mcpServers = kit.mkMcpServers {};

    hooks = {
      "rtk-rewrite.sh" = let
        upstream = builtins.readFile "${pkgs.rtk}/share/rtk/hooks/claude/rtk-rewrite.sh";
        autoAllow = lib.concatMapStrings (line: "        ${line}\n") [
          ''"permissionDecision": "allow",''
          ''"permissionDecisionReason": "RTK auto-rewrite",''
        ];
        rewritten = "EXIT_CODE=$?\n";
        # a worktree-isolated agent's git calls are refused once rtk wraps them
        isolatedGit = ''
          case "$(jq -r '.cwd // empty' <<<"$INPUT")" in
            */.claude/worktrees/*) case "$REWRITTEN" in *"rtk git"*) exit 0 ;; esac ;;
          esac
        '';
      in
        assert lib.assertMsg (lib.hasInfix autoAllow upstream) "rtk-rewrite.sh changed; re-check its auto-allow branch";
        assert lib.assertMsg (lib.hasInfix rewritten upstream) "rtk-rewrite.sh changed; re-check where EXIT_CODE is read";
          builtins.replaceStrings [autoAllow rewritten] ["" (rewritten + isolatedGit)] upstream;
    };

    marketplaces = {
      inherit (sources) better-claude claude-plugins-official claude-blindfold oikon48;
    };

    context = ''
      ${kit.memories}

      ${kit.claudeMemories}
    '';

    # https://code.claude.com/docs/en/settings#available-settings
    settings = {
      enabledPlugins = {
        "blindfold@claude-blindfold" = true;
        "image-preview@better-claude" = true;
        "prompt-rail@oikon48" = true;
        "rust-analyzer-lsp@claude-plugins-official" = true;
        "swift-lsp@claude-plugins-official" = true;
        "typescript-lsp@claude-plugins-official" = true;
      };

      model = "opus";
      effortLevel = "high";
      language = "english";
      cleanupPeriodDays = 180;
      tui = "fullscreen";
      showThinkingSummaries = true;
      autoCompactWindow = 200000;
      voice = {
        enabled = true;
        mode = "hold";
      };

      env = {
        "CLAUDE_CODE_SHELL_PREFIX" = lib.getExe pkgs.redact-secrets;
        "CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS" = "1";
        "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE" = "on";
        "DISABLE_AUTOUPDATER" = "1";
        "PINENTRY_USER_DATA" = "gui";
      };

      companyAnnouncements = [
        "Reminder: you're in solo mode"
      ];

      attribution = false;
      skipDangerousModePermissionPrompt = true;

      statusLine = {
        "type" = "command";
        "command" = "upgraded statusline ${lib.escapeShellArg (lib.getExe pkgs.cccstatusline)}";
        "padding" = 0;
        "refreshInterval" = 5;
      };

      permissions = kit.mkAgentPermissions "claude" {};
    };
  };
}
