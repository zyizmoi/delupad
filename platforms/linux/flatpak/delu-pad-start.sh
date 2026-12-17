#!/bin/sh
# The Flatpak's /app/bin/delu-pad. It looks after notes the sandbox holds where their writer
# would not look for them (keep-sandbox-notes.py), then starts the app. A normal start skips
# Python: it is needed once, and again only while the sandbox has a Documents folder of its own.
if [ ! -e "$XDG_DATA_HOME/delu-pad/earlier-flatpak-kept" ] \
  || [ -d "$HOME/.var/app/$FLATPAK_ID/Documents/Delupad" ]; then
  python3 /app/share/delu-pad/keep-sandbox-notes.py \
    || echo "delu-pad: could not copy the sandbox's notes to Documents; they are untouched" >&2
fi
exec /app/bin/delu-pad-bin "$@"
