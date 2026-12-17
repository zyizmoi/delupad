#!/usr/bin/env bash
# Inside the container of scripts/linux-flatpak-notes-proof.sh; never on the host.
set -u
[ -f /proof/delu ] || { echo "run scripts/linux-flatpak-notes-proof.sh" >&2; exit 2; }
failed=0
ok() { echo "  ok: $*"; }
fail() { echo "  FAIL: $*"; failed=1; }

id u >/dev/null 2>&1 || useradd -m u
mkdir -p /run/dbus && dbus-daemon --system --fork
as_u() { su u -c "cd /home/u && dbus-run-session -- $*" 2>&1 | grep -v -e '^dbus-daemon' -e '^Installing' -e '^Updating' || true; }

# build <repo> <wrapper: yes|no> <finish-args...>: an app.delu.pad with the real delu CLI.
build() {
  local repo=$1 wrapper=$2 dir=/tmp/build-$1
  shift 2
  rm -rf "$dir" "/tmp/$repo"
  flatpak build-init "$dir" app.delu.pad org.freedesktop.Sdk org.freedesktop.Platform 25.08 >/dev/null
  install -Dm755 /proof/delu "$dir/files/bin/delu"
  # A stand-in that starts and quits: only the last section launches the real app.
  if [ "$repo" = app ]; then
    install -Dm755 /proof/delu-pad "$dir/files/bin/delu-pad-bin"
  else
    install -Dm755 /dev/stdin "$dir/files/bin/delu-pad-bin" <<<'#!/bin/sh'
  fi
  # write-note TITLE TEXT: a note in the default place, resolved by the app's rule
  # (XDG_DOCUMENTS_DIR, else ~/Documents, then Delupad/notes), written by the real delu CLI.
  # The GUI is not needed for the file view; --app adds it.
  install -Dm755 /dev/stdin "$dir/files/bin/write-note" <<'EOF'
#!/bin/sh
XDG_DOCUMENTS_DIR=
[ -f "$XDG_CONFIG_HOME/user-dirs.dirs" ] && . "$XDG_CONFIG_HOME/user-dirs.dirs"
notes="${XDG_DOCUMENTS_DIR:-$HOME/Documents}/Delupad/notes"
mkdir -p "$notes"
delu folders list 2>/dev/null | grep -qF "$notes" || delu folders add "$notes" >/dev/null || exit 1
delu new "$1" --md "$2" >/dev/null && delu ls -r >/dev/null
EOF
  if [ "$wrapper" = yes ]; then
    install -Dm755 /proof/delu-pad-start.sh "$dir/files/bin/delu-pad"
    install -Dm755 /proof/keep-sandbox-notes.py "$dir/files/share/delu-pad/keep-sandbox-notes.py"
  else
    cp "$dir/files/bin/delu-pad-bin" "$dir/files/bin/delu-pad"
  fi
  flatpak build-finish --command=delu-pad "$@" "$dir" >/dev/null
  flatpak build-export "/tmp/$repo" "$dir" >/dev/null
  chmod -R a+rX "/tmp/$repo"
}
# shellcheck disable=SC2086 # the finish-args are separate words
build new yes $DELU_FINISH_ARGS
# The manifest of the bundles built before 17 Dec 2026.
build old no --share=ipc --share=network --socket=wayland --socket=fallback-x11 --device=dri \
  --talk-name=org.freedesktop.secrets

install_from() {
  as_u "flatpak remote-add --user --no-gpg-verify --if-not-exists $1 file:///tmp/$1" >/dev/null
  as_u "flatpak install --user -y --reinstall $1 app.delu.pad" >/dev/null
}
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
# The default place, as the app resolves it inside the sandbox, holds the note's text.
written() { grep -rls -e "$1" /home/u/Documents /home/u/Dokumente /home/u/.var/app/app.delu.pad/Documents 2>/dev/null; }

for desktop in english german no-xdg-dirs no-documents; do
  case $desktop in
    english | no-xdg-dirs) want=/home/u/Documents/Delupad/notes ;;
    german) want=/home/u/Dokumente/Delupad/notes ;;
    no-documents) want=/home/u/.var/app/app.delu.pad/Documents/Delupad/notes ;;
  esac
  echo "== $desktop desktop"
  reset_home $desktop
  install_from new
  run delu-pad >/dev/null # the app's first start, which makes nothing to keep yet
  run write-note Kept PROOF-$desktop
  file=$(written PROOF-$desktop | head -1)
  case $file in
    "$want"/*) ok "after quitting, the note is on disk at $file" ;;
    *) fail "the note should be under $want, found '${file:-nothing}'" ;;
  esac
  if run delu ls -r | grep -q Kept; then ok "the next run lists it"; else fail "the next run does not list it"; fi
done

for desktop in english german; do
  echo "== $desktop desktop, a bundle from before the grant, then this one"
  reset_home $desktop
  install_from old
  run write-note Lost OLD-$desktop
  if [ -z "$(written OLD-$desktop)" ]; then ok "old manifest: the note is gone at quit"; else fail "old manifest kept it"; fi
  if run delu ls -r | grep -q Lost; then fail "old manifest still lists it"; else ok "old manifest: the next run does not have it"; fi
  install_from new
  run delu-pad >/dev/null
  run delu-pad >/dev/null # a second start recovers nothing twice
  found=$(written OLD-$desktop)
  if [ "$(printf '%s\n' "$found" | grep -c .)" = 1 ]; then
    ok "new bundle: its text is in $found"
  else
    fail "new bundle: expected one recovered copy, found '${found:-nothing}'"
  fi
  if grep -rqs "OLD-$desktop" /home/u/.var/app/app.delu.pad/data/delu-pad/earlier-flatpak-cache; then
    ok "and the old cache is kept aside"
  else
    fail "the old cache was not kept"
  fi
done

echo "== no Documents folder, one made later"
reset_home no-documents
install_from new
run write-note Kept LATER
su u -c 'mkdir -p /home/u/Documents'
run delu-pad >/dev/null
if grep -rqs LATER /home/u/Documents; then ok "the sandbox's notes were copied into the new folder"; else fail "not copied"; fi
if grep -rqs LATER /home/u/.var/app/app.delu.pad/Documents; then ok "and the originals are still there"; else fail "originals gone"; fi
rm -rf "/home/u/Documents/Delupad/Kept inside Flatpak"
run delu-pad >/dev/null
if [ -e "/home/u/Documents/Delupad/Kept inside Flatpak" ]; then fail "the deleted copy came back"; else ok "a deleted copy stays deleted"; fi
if find /home/u/Documents \( -name '.delu-pad-*' -o -name '*.part' \) | grep -q .; then fail "a temporary file was left in Documents"; else ok "no temporary file is left in Documents"; fi

if [ -f /proof/delu-pad ]; then
  echo "== the real app under Xvfb, started and quit twice"
  apt-get update -qq >/dev/null && apt-get install -y -qq --no-install-recommends xvfb x11-utils >/dev/null 2>&1
  # shellcheck disable=SC2086 # the finish-args are separate words
  build app yes $DELU_FINISH_ARGS
  reset_home english
  install_from app
  Xvfb :99 -screen 0 1280x800x24 -nolisten tcp >/tmp/xvfb.log 2>&1 &
  sleep 2
  for n in 1 2; do
    su u -c 'cd /home/u && DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- timeout 45 flatpak run app.delu.pad' >/tmp/app-$n.log 2>&1 &
    pid=$!
    window=0
    for _ in $(seq 1 40); do
      if DISPLAY=:99 xwininfo -root -tree 2>/dev/null | grep -q -i delu; then window=1; break; fi
      sleep 1
    done
    sleep 5
    flatpak_instances=$(as_u 'flatpak ps --columns=application')
    as_u 'flatpak kill app.delu.pad' >/dev/null
    wait $pid 2>/dev/null
    if [ $window = 1 ]; then ok "start $n: a window opened"; else fail "start $n: no window ($flatpak_instances)"; tail -20 /tmp/app-$n.log; fi
    if grep -qE 'panicked at|PANIC ' /tmp/app-$n.log; then fail "start $n: panic"; tail -20 /tmp/app-$n.log; fi
    count=$(find /home/u/Documents -name '*.md' 2>/dev/null | wc -l | tr -d ' ')
    if [ "$count" -gt 0 ]; then ok "after quit $n, $count notes are in ~/Documents"; else fail "after quit $n, ~/Documents has no note"; fi
  done
  find /home/u/Documents -maxdepth 3 | head -12
fi

[ $failed = 0 ] && echo "PROOF-OK" || { echo "PROOF-FAIL"; exit 1; }
