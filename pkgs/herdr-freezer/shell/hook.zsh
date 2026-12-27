_herdr_freezer_bin="${${(%):-%N}:A:h:h}/bin/herdr-freezer"

if [[ -n ${HERDR_PANE_ID:-} && -x $_herdr_freezer_bin ]]; then
  _herdr_freezer_preexec() {
    # $2 is the alias-expanded command line; $1 is what was typed.
    setopt localoptions no_monitor
    ("$_herdr_freezer_bin" preexec "${2:-$1}" &) >/dev/null 2>&1
  }
  _herdr_freezer_precmd() {
    local code=$?
    setopt localoptions no_monitor
    ("$_herdr_freezer_bin" precmd "$code" "$PWD" &) >/dev/null 2>&1
  }
  autoload -Uz add-zsh-hook
  add-zsh-hook preexec _herdr_freezer_preexec
  # Prepended rather than added: $? in a precmd function is the status of
  # whatever ran before it, so any earlier hook would mask the real exit code.
  precmd_functions=(_herdr_freezer_precmd ${precmd_functions:#_herdr_freezer_precmd})
fi
