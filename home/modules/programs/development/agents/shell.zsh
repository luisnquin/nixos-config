#!/usr/bin/env zsh

agent-picker() {
  emulate -L zsh

  local cmd
  if ! cmd="$(command agent-picker)"; then
    zle reset-prompt
    return 0
  fi

  BUFFER="$cmd"
  zle accept-line
}

zle -N agent-picker
bindkey '^A' agent-picker
