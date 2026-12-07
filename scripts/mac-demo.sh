#!/bin/zsh
# The Mac dev app on the show-off library: kept as an alias for the default of scripts/mac-dev.sh. The library choice
# and seeding live in scripts/lib/dev-library.sh, shared with scripts/mac-hot.sh: it copies platforms/web/delu-demo
# (staged by platforms/web/demo_library.py --native, with its margin notes, tensions, proposals and pins) into
# target/demo-home/Umbrella Notes.
#   scripts/mac-demo.sh            same as scripts/mac-dev.sh with no LIB= (copy if missing or empty, then run once)
#   RESET=1 scripts/mac-demo.sh    throw target/demo-home away and copy the library again (the times are new too)
#   WATCH=1 scripts/mac-demo.sh    rebuild and relaunch on changes, as 'just dev' does
# Its own RUN_NAME keeps the alias's pid file and log apart from a `just dev` run on the same checkout.
set -e
root=${0:A:h:h}
exec env LIB="$root/target/demo-home/Umbrella Notes" RUN_NAME=mac-demo "$root/scripts/mac-dev.sh" "$@"
