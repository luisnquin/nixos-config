{
  mkAgentKit,
  pkgs,
  lib,
  ...
}: let
  kit = mkAgentKit {};
  phone = lib.getExe pkgs.phone;
  rtk = lib.getExe pkgs.rtk;
  herdrSession = kit.mkHerdrSessionCmd "codex";
in {
  xdg.configFile = {
    "codex/hooks.json" = {
      source = (pkgs.formats.json {}).generate "codex-hooks" {
        hooks = {
          SessionStart = [
            (kit.mkCmdEntry {
              matcher = "startup";
              commands = [
                (kit.mkTerminalStatusCmd "clear" "codex")
                (kit.mkAudioCmd [kit.sounds.ifarm])
              ];
            })
            (kit.mkCmdEntry {commands = [herdrSession];})
          ];
          PreToolUse = [
            (kit.mkCmdEntry {
              matcher = "Bash";
              commands = [
                (kit.mkAudioCmd [kit.sounds.ifrtho])
                (lib.getExe (import ../../hooks/command-rules.nix {inherit pkgs;}).codex)
                "${phone} hook --harness codex"
                "${rtk} hook codex"
              ];
            })
          ];
          PostToolUse = [
            (kit.mkCmdEntry {
              matcher = "Bash";
              commands = [(kit.mkAudioCmd [kit.sounds.ifrtfy])];
            })
          ];
          UserPromptSubmit = [
            (kit.mkCmdEntry {
              commands = [
                (kit.mkTerminalStatusCmd "working" "codex · working")
                (kit.mkAudioCmd [kit.sounds.ifrsig])
                "${lib.getExe pkgs.herdr-turn} mark || true"
              ];
            })
          ];
          Stop = [
            (kit.mkCmdEntry {
              commands = [
                (kit.mkTerminalStatusCmd "waiting" "codex · ready")
                (kit.mkAudioCmd [kit.sounds.ifdarm])
              ];
            })
          ];
          PermissionRequest = [
            (kit.mkCmdEntry {
              commands = [
                (kit.mkTerminalStatusCmd "waiting" "codex · permission")
                (kit.mkNotificationCmd kit.images.codex "Codex" "Permission required" {context = true;})
                (kit.mkAudioCmd [kit.sounds.ifdngr kit.sounds.permission-required])
              ];
            })
          ];
        };
      };
    };
  };
}
