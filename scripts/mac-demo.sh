#!/bin/zsh
# The Mac dev app on the show-off library: platforms/web/delu-demo with its margin notes, tensions, proposals and
# pins (platforms/web/demo_library.py), copied into target/demo-home/Umbrella Notes and opened with DELU_HOME set to that folder.
# Your own library is never opened: the folder is under target/, and scripts/mac-dev.sh refuses any other place.
#   scripts/mac-demo.sh            copy the library if target/demo-home is missing or empty, then build and run once
#   RESET=1 scripts/mac-demo.sh    throw target/demo-home away and copy the library again (the times are new too)
#   WATCH=1 scripts/mac-demo.sh    rebuild and relaunch on changes, as 'just dev' does
# A copy that is already there is kept as you left it, with your edits and settings, until RESET=1.
# Similar notes and Same question need "Earlier-note search" turned on in Settings (the model is fetched once);
# links, tags, sources, tensions, proposals and margin notes are there from the first launch.
set -e
root=${0:A:h:h}
# the folder's own name is what the sidebar calls the library
home="$root/target/demo-home/Umbrella Notes"
if [ "${RESET:-0}" = 1 ] || [ ! -d "$home" ] || [ -z "$(ls -A "$home" 2>/dev/null)" ]; then
  rm -rf "$root/target/demo-home"
  python3 "$root/platforms/web/demo_library.py" "$home" --native
else
  echo "keeping $home as you left it (RESET=1 copies platforms/web/delu-demo again)"
fi
exec env LIB="$home" RUN_NAME=mac-demo "$root/scripts/mac-dev.sh" "$@"
