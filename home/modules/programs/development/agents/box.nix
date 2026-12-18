{
  config,
  lib,
  ...
}: let
  home = lib.removeSuffix "/" config.home.homeDirectory;
  claudeDir = config.programs.claude-code.configDir;
  codexDir = "${config.xdg.configHome}/codex";
  piDir = "${home}/.pi/agent";
  common = map (f: "${config.xdg.configHome}/git/${f}") ["config" "ignore" "attributes"] ++ ["${home}/.agents/skills"];
  shared = dir: map (e: "${dir}/${e}");
in {
  programs.kennel = {
    enable = true;
    agents = {
      claude = rec {
        command = [(lib.getExe config.programs.claude-code.finalPackage) "--dangerously-skip-permissions"];
        allow = credentialHosts;
        credentialHosts = ["api.anthropic.com" "platform.claude.com" "claude.ai"];
        tokenPaths = ["/v1/oauth/token" "/api/oauth/claude_cli/create_api_key"];
        credentialFiles = ["${claudeDir}/.credentials.json"];
        secretEnv = ["ANTHROPIC_API_KEY"];
        copy = ["${claudeDir}/.claude.json"];
        env.CLAUDE_CONFIG_DIR = claudeDir;
        mic = true;
        ro =
          common
          ++ shared claudeDir ["settings.json" "CLAUDE.md" "skills" "plugins" "hooks" "agents" "commands" "rules"]
          ++ [
            {
              src = lib.getExe config.services.upgraded.package;
              dst = "${home}/.local/bin/upgraded";
            }
          ];
      };
      codex = rec {
        command = [(lib.getExe config.programs.codex.package) "--dangerously-bypass-approvals-and-sandbox"];
        allow = credentialHosts;
        credentialHosts = ["chatgpt.com" "auth.openai.com" "api.openai.com"];
        tokenPaths = ["/oauth/token"];
        credentialFiles = ["${codexDir}/auth.json"];
        secretEnv = ["OPENAI_API_KEY"];
        env.CODEX_HOME = codexDir;
        ro = common ++ shared codexDir ["config.toml" "coding.config.toml" "creative.config.toml" "AGENTS.md" "hooks.json" "skills" "plugins" "rules"];
      };
      pi = rec {
        allow = credentialHosts;
        credentialHosts = ["chatgpt.com" "auth.openai.com" "api.openai.com"];
        tokenPaths = ["/oauth/token" "/api/accounts/oauth/token"];
        credentialFiles = ["${piDir}/auth.json"];
        ro = common ++ shared piDir ["settings.json" "AGENTS.md" "extensions" "themes" "models-store.json" "trust.json" "npm"];
      };
    };
  };
}
