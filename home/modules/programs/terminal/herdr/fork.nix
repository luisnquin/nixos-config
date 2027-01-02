{
  pkgs,
  lib,
  ...
}: let
  paneVariables.CLAUDE_CODE_RESUME_INTERRUPTED_TURN = "0";

  fork = pkgs.writeShellApplication {
    name = "herdr-fork";
    runtimeInputs = with pkgs; [herdr jq];
    text = ''
      parent=$(herdr pane get "$HERDR_ACTIVE_PANE_ID" | jq -c .result.pane)
      session=$(jq -r 'select(.agent == "claude") | .agent_session.value // empty' <<<"$parent")
      if [ -z "$session" ]; then
        herdr notification show "fork" --body "focused pane has no claude session"
        exit 0
      fi

      split=(
        --direction right
        --cwd "$(jq -r .cwd <<<"$parent")"
        ${lib.concatMapAttrsStringSep " " (name: value: "--env ${lib.escapeShellArg "${name}=${value}"}") paneVariables}
        --focus
      )
      pane=$(herdr pane split "$HERDR_ACTIVE_PANE_ID" "''${split[@]}" | jq -r .result.pane.pane_id)
      herdr pane run "$pane" "claude --resume $session --fork-session"
    '';
  };
in {
  programs.herdr.settings.keys.command = [
    {
      key = "prefix+f";
      type = "shell";
      command = lib.getExe fork;
      description = "fork the focused claude conversation into a split";
    }
  ];
}
