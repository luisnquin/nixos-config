target=$1
days=$2

for lock in "$target"/{,*/}*/.cargo-lock; do
  profile=${lock%/.cargo-lock}
  (
    for held in "$profile"/.cargo{,-build,-artifact}-lock; do
      [ -e "$held" ] || continue
      exec {fd}<>"$held"
      flock -n "$fd" || exit 0
    done

    # Cargo reads a unit's fingerprint on every build that needs it, so an old
    # atime means unused. .fingerprint is the layout before build/<pkg>/<hash>.
    comm -23 \
      <(find "$profile"/.fingerprint "$profile"/build -type d \
        \( -path '*/.fingerprint/*' -o -path '*/build/*/*/fingerprint' \) -prune -print 2>/dev/null | sort) \
      <(find "$profile"/.fingerprint "$profile"/build -type f -path '*fingerprint/*' \
        -atime "-$days" -printf '%h\n' 2>/dev/null | sort -u) |
      while read -r fingerprint; do
        rm -rf "$fingerprint"
        case $fingerprint in
          */.fingerprint/*)
            rm -rf "$profile/build/${fingerprint##*/}"
            echo "${fingerprint##*-}"
            ;;
          *) rm -rf "${fingerprint%/fingerprint}" ;;
        esac
      done |
      awk 'NR == FNR { stale[$0]; next }
        match($0, /-[0-9a-f]{16}(\.[^\/]*)?$/) && substr($0, RSTART + 1, 16) in stale' \
        - <(find "$profile"/deps "$profile"/examples -maxdepth 1 -type f 2>/dev/null) |
      xargs -rd '\n' rm -f

    find "$profile"/incremental -mindepth 1 -maxdepth 1 -type d \
      -mtime "+$((days - 1))" -exec rm -rf {} + 2>/dev/null || true
  )
done
