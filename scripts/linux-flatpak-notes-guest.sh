#!/usr/bin/env bash
# Inside the container of scripts/linux-flatpak-notes-proof.sh; never on the host.
set -u
[ -f /proof/delu ] || { echo "run scripts/linux-flatpak-notes-proof.sh" >&2; exit 2; }
failed=0
ok() { echo "  ok: $*"; }
fail() { echo "  FAIL: $*"; failed=1; }

id u >/dev/null 2>&1 || useradd -m u
mkdir -p /run/dbus && dbus-daemon --system --fork
apt-get update -qq >/dev/null && apt-get install -y -qq --no-install-recommends xvfb x11-utils >/dev/null 2>&1
Xvfb :99 -screen 0 1280x800x24 -nolisten tcp >/tmp/xvfb.log 2>&1 &
as_u() { su u -c "cd /home/u && dbus-run-session -- $*" 2>&1 | grep -v -e '^dbus-daemon' -e '^Installing' -e '^Updating' || true; }

dir=/tmp/build
flatpak build-init "$dir" app.delu.pad org.freedesktop.Sdk org.freedesktop.Platform 25.08 >/dev/null
install -Dm755 -t "$dir/files/bin" /proof/delu /proof/delu-pad
# write-note TITLE TEXT: a note in the default place, resolved by the app's rule
# (XDG_DOCUMENTS_DIR, else ~/Documents, then Delupad/notes), written by the real delu CLI.
install -Dm755 /dev/stdin "$dir/files/bin/write-note" <<'EOF'
#!/bin/sh
XDG_DOCUMENTS_DIR=
[ -f "$XDG_CONFIG_HOME/user-dirs.dirs" ] && . "$XDG_CONFIG_HOME/user-dirs.dirs"
notes="${XDG_DOCUMENTS_DIR:-$HOME/Documents}/Delupad/notes"
mkdir -p "$notes"
delu folders list 2>/dev/null | grep -qF "$notes" || delu folders add "$notes" >/dev/null || exit 1
delu new "$1" --md "$2" >/dev/null && delu ls -r >/dev/null
EOF
# shellcheck disable=SC2086 # the finish-args are separate words
flatpak build-finish --command=delu-pad $DELU_FINISH_ARGS "$dir" >/dev/null
flatpak build-export /tmp/repo "$dir" >/dev/null
chmod -R a+rX /tmp/repo
as_u "flatpak remote-add --user --no-gpg-verify proof file:///tmp/repo" >/dev/null

install_app() { as_u "flatpak install --user -y --reinstall proof app.delu.pad" >/dev/null; }
reset_home() { # <desktop>
  as_u 'flatpak uninstall --user -y app.delu.pad' >/dev/null
  rm -rf /home/u/.var /home/u/Documents /home/u/Dokumente /home/u/.config/user-dirs.dirs
  su u -c 'mkdir -p /home/u/.config'
  case $1 in
    english) su u -c 'mkdir -p /home/u/Documents; echo "XDG_DOCUMENTS_DIR=\"\$HOME/Documents\"" > /home/u/.config/user-dirs.dirs' ;;
    german) su u -c 'mkdir -p /home/u/Dokumente; echo "XDG_DOCUMENTS_DIR=\"\$HOME/Dokumente\"" > /home/u/.config/user-dirs.dirs' ;;
    no-xdg-dirs) su u -c 'mkdir -p /home/u/Documents' ;;
    no-documents) ;;
  esac
}
run() { as_u "flatpak run --command=$1 app.delu.pad ${*:2}"; }
# Every file in any of the Documents folders, the library's own .delu aside, with its checksum.
notes() { find /home/u/Documents /home/u/Dokumente /home/u/.var/app/app.delu.pad/Documents -type f ! -path '*/.delu/*' -exec sha256sum {} + 2>/dev/null | sort -k2; }

start_and_quit() {
  su u -c 'cd /home/u && DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- timeout 45 flatpak run app.delu.pad' >/tmp/app.log 2>&1 &
  local pid=$! window=0
  for _ in $(seq 1 40); do
    if DISPLAY=:99 xwininfo -root -tree 2>/dev/null | grep -q -i delu; then window=1; break; fi
    sleep 1
  done
  sleep 5
  as_u 'flatpak kill app.delu.pad' >/dev/null
  wait $pid 2>/dev/null
  if [ $window = 0 ] || grep -qE 'panicked at|PANIC ' /tmp/app.log; then fail "the app did not start cleanly"; tail -20 /tmp/app.log; fi
}

for desktop in english german no-xdg-dirs no-documents; do
  case $desktop in
    english | no-xdg-dirs) want=/home/u/Documents/Delupad/notes ;;
    german) want=/home/u/Dokumente/Delupad/notes ;;
    no-documents) want=/home/u/.var/app/app.delu.pad/Documents/Delupad/notes ;;
  esac
  echo "== $desktop desktop"
  reset_home $desktop
  install_app
  run write-note Kept PROOF-$desktop
  before=$(notes)
  case $before in
    *"  $want/"*) ok "after quitting, the note is on disk under $want" ;;
    *) fail "the note should be under $want, found '${before:-nothing}'" ;;
  esac
  start_and_quit
  start_and_quit
  install_app
  start_and_quit
  after=$(notes)
  if [ "$before" = "$after" ]; then
    ok "after three starts and a reinstall: the same bytes, no note added"
  else
    fail "the notes changed:"
    diff <(echo "$before") <(echo "$after")
  fi
  if run delu ls -r | grep -q Kept; then ok "the next run lists it"; else fail "the next run does not list it"; fi
done

[ $failed = 0 ] && echo "PROOF-OK" || { echo "PROOF-FAIL"; exit 1; }
