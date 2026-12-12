#!/bin/zsh
# The library a dev run opens, shared by scripts/mac-dev.sh and scripts/mac-hot.sh so the two cannot drift.
#
# A dev run never opens the owner's notes: the chosen folder must be under target/, this checkout or $TMPDIR.
# The default is the show-off demo (platforms/web/delu-demo, staged by platforms/web/demo_library.py --native:
# margin notes, tensions, proposals and pins) in target/demo-home/Umbrella Notes. That is the same library the
# web page opens with no ?lib= and the one the desktop and Android first launches unpack.
#
# Sourced by a zsh script that has set LIB, RESET and DRY_RUN from its environment (all optional):
#   dev_library_path "$root"
#       Sets $dev_demo_home and $dev_library_home: LIB (a leading ~ is expanded, and a relative path is taken
#       from the repo root, so LIB=target/dev-library means the scratch folder) or the demo. Refuses any path
#       outside target, the checkout and $TMPDIR (a real library may be there), exiting 2.
#   dev_library_seed "$root"
#       Stages that library unless it already has files. The demo is copied from platforms/web/delu-demo, and
#       again on RESET=1; any other folder gets the scratch filler library (platforms/web/delu-library plus
#       demo_filler.py --native), seeded only when it is missing or empty. DRY_RUN=1 prints DELU_HOME and the
#       choice, and writes nothing.
#   dev_library_scratch_or_owner "$root" <path> <who>
#       Returns 0 when <path> resolves under target, the checkout or $TMPDIR, or when the owner set
#       DELU_OWNER_REAL_LIBRARY=1 for a hand run on a real library. Otherwise prints why <who> refuses
#       and exits 2 (AGENTS.md: never run the app against a real library). preview.sh and mac-app.sh use it.
#
# LIB=target/dev-library still opens the old scratch filler library.

# The demo's folder under target/: a dev run's default library.
dev_library_path() {
  local root=${1:A}
  dev_demo_home="$root/target/demo-home/Umbrella Notes"
  dev_library_home=${LIB:-$dev_demo_home}
  dev_library_home=${dev_library_home/#\~/$HOME}
  # A relative LIB is read from the repo root, as its docs show it (LIB=target/dev-library).
  case "$dev_library_home" in
    /*) ;;
    *) dev_library_home="$root/$dev_library_home" ;;
  esac
  # .. and symlinks are resolved first: a LIB that climbs out of the repo must not pass the check below unrefused.
  dev_library_home=${dev_library_home:A}
  # Only a scratch library: under target, this checkout, or the temp folder. Never a real library.
  case "$dev_library_home" in
    "$root"/target/*|"$root"/*|"${TMPDIR:-/tmp}"/*|/tmp/*|/private/tmp/*|/private/var/folders/*) ;;
    *) echo "refusing: $dev_library_home is outside target, the repo and \$TMPDIR (it may be a real library)" >&2; exit 2 ;;
  esac
}

dev_library_scratch_or_owner() {
  local root=${1:A} path=$2 who=$3
  [ "${DELU_OWNER_REAL_LIBRARY:-0}" = 1 ] && return 0
  if [ -n "$path" ]; then
    path=${path/#\~/$HOME}
    case "$path" in /*) ;; *) path="$root/$path" ;; esac
    path=${path:A}
    case "$path" in
      "$root"/*|"${TMPDIR:-/tmp}"/*|/tmp/*|/private/tmp/*|/private/var/folders/*) return 0 ;;
    esac
  fi
  echo "$who: refusing: library '${path:-the app default}' is not under target, the repo or \$TMPDIR (it may be a real library)." >&2
  echo "$who: set DELU_HOME to a scratch library, or DELU_OWNER_REAL_LIBRARY=1 for an owner's hand run on a real one." >&2
  exit 2
}

# True when the demo copy is missing, empty, or RESET=1 asks for it again.
dev_demo_is_fresh() {
  [ "${RESET:-0}" = 1 ] || [ ! -d "$dev_library_home" ] || [ -z "$(ls -A "$dev_library_home" 2>/dev/null)" ]
}

# Stages dev_library_home, or (DRY_RUN=1) prints what a run would open.
dev_library_seed() {
  local root=$1 demo=0 keep=0
  if [ "$dev_library_home" = "$dev_demo_home" ]; then
    demo=1
    dev_demo_is_fresh || keep=1
  elif [ -d "$dev_library_home" ] && [ -n "$(ls -A "$dev_library_home" 2>/dev/null)" ]; then
    keep=1
  fi
  if [ "${DRY_RUN:-0}" = 1 ]; then
    if (( keep )); then
      echo "DELU_HOME=$dev_library_home (kept as you left it)"
    elif (( demo )); then
      echo "DELU_HOME=$dev_library_home (would seed it from platforms/web/delu-demo)"
    else
      echo "DELU_HOME=$dev_library_home (would seed it from platforms/web/delu-library)"
    fi
    return 0
  fi
  if (( keep )); then
    if (( demo )); then
      echo "keeping $dev_library_home as you left it (RESET=1 copies platforms/web/delu-demo again)"
    else
      echo "keeping $dev_library_home as you left it"
    fi
  elif (( demo )); then
    # The demo with its margin notes, tensions, proposals and pins; RESET=1 rereads the notes and refreshes the times.
    rm -rf "$root/target/demo-home"
    echo "seeding $dev_library_home from platforms/web/delu-demo"
    python3 "$root/platforms/web/demo_library.py" "$dev_library_home" --native
  else
    echo "seeding $dev_library_home from platforms/web/delu-library"
    mkdir -p "$dev_library_home"
    cp -R "$root/platforms/web/delu-library/." "$dev_library_home"
    python3 "$root/platforms/web/demo_filler.py" "$dev_library_home" --native
  fi
}
