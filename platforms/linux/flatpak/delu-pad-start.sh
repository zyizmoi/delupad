#!/bin/sh
# The Flatpak's /app/bin/delu-pad. It looks after notes the sandbox holds where their writer
# would not look for them (keep-sandbox-notes.py), then starts the app. A normal start skips
# Python: it runs at the first start, and after that only while notes in the sandbox's own
# Documents folder have not been copied (on a desktop with no Documents folder, until it has one).
data=$XDG_DATA_HOME/delu-pad
if [ ! -e "$data/earlier-flatpak-kept" ] \
  || { [ ! -e "$data/kept-inside-flatpak-copied" ] \
    && [ -d "$HOME/.var/app/$FLATPAK_ID/Documents/Delupad" ]; }; then
  python3 /app/share/delu-pad/keep-sandbox-notes.py \
    || echo "delu-pad: could not copy the sandbox's notes to Documents; they are untouched" >&2
fi
exec /app/bin/delu-pad-bin "$@"
