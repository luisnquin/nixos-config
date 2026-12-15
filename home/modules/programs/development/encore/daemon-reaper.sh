cache="${XDG_CACHE_HOME:-$HOME/.cache}/encore"
socket="$cache/encore.sock"
log="$cache/daemon.log"

daemon_running() {
  [ -S "$socket" ]
}

quiet_for_30_minutes() {
  [ -n "$(find -L "$log" -mmin +30)" ]
}

daemon_reports_idle() {
  curl --silent --show-error --max-time 5 \
    --http2-prior-knowledge --unix-socket "$socket" \
    --json '{}' http://localhost/encore.daemon.v3.Host/Version |
    jq --exit-status '.idle == true' >/dev/null
}

stop_daemon() {
  rm "$socket"
}

if daemon_running && quiet_for_30_minutes && daemon_reports_idle; then
  stop_daemon
  echo "stopped the unused encore daemon"
fi
