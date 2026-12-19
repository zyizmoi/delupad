#!/bin/bash
# Runs inside a debian:stable-slim container (scripts/test-beta-linux.sh starts it, one per arch);
# never on the host. Serves the fixture bucket on 127.0.0.1 inside the container (install.sh
# downloads over plain http only from a loopback address), runs platforms/beta-host/install.sh
# as an ordinary user, and checks what lands, upgrade, the running-app refusal and a checksum
# mismatch. Prints a transcript; exits non-zero when any check fails.
set -uo pipefail
export DEBIAN_FRONTEND=noninteractive
PORT=8852
FAILS=0
say() { printf '\n=== %s\n' "$*"; }
check() { # check <description> <command...>
  local what=$1
  shift
  if "$@"; then echo "CHECK ok: $what"; else echo "CHECK FAILED: $what"; FAILS=$((FAILS + 1)); fi
}
no_home_files() { # nothing in /home/<user> beyond the skeleton files useradd copies in
  local f
  for f in "/home/$1"/* "/home/$1"/.[!.]*; do
    [ -e "$f" ] || continue
    case ${f##*/} in .bash_logout | .bashrc | .profile) ;; *) return 1 ;; esac
  done
  return 0
}
no_leftovers() { # no staging or backup folder of the installer in ~/.local
  local f
  for f in /home/tester/.local/.delupad*; do
    [ -e "$f" ] && return 1
  done
  return 0
}
tree_hash() { (cd "$1" && find . -type f | sort | xargs sha256sum | sha256sum); }

say "container: $(uname -sm), $(. /etc/os-release; echo "$PRETTY_NAME"), glibc $(ldd --version | head -1 | awk '{print $NF}')"
apt-get update -qq >/dev/null
apt-get install -y -qq --no-install-recommends curl ca-certificates python3 desktop-file-utils >/dev/null 2>&1 || { echo "apt (base) failed"; exit 1; }
useradd -m -s /bin/sh tester
useradd -m -s /bin/sh tester2
python3 -m http.server $PORT --bind 127.0.0.1 --directory /bucket >/tmp/server.log 2>&1 &
SERVER_PID=$!
sleep 1
export DELU_BETA_URL=http://127.0.0.1:$PORT
as() { local u=$1; shift; runuser -u "$u" -- env HOME=/home/$u DELU_BETA_URL=$DELU_BETA_URL "$@"; }
INSTALL="sh /bucket/install.sh"
APP=/home/tester/.local/delupad.app

say "1. bare container, no system libraries yet: the installer refuses and changes nothing"
as tester $INSTALL; rc=$?
echo "exit status: $rc"
check "refused" [ $rc -ne 0 ]
check "nothing in the home folder" no_home_files tester

say "2. install the libraries Delupad needs (the distro matrix's Debian list), then install"
apt-get install -y -qq --no-install-recommends openssl xz-utils xvfb x11-utils mesa-vulkan-drivers libvulkan1 libxkbcommon0 libxkbcommon-x11-0 libxcb-xkb1 libxcb1 libfontconfig1 libfreetype6 libssl3 >/dev/null 2>&1 || { echo "apt (libs) failed"; exit 1; }
as tester $INSTALL; rc=$?
echo "exit status: $rc"
check "installed" [ $rc -eq 0 ]

say "3. what landed"
find /home/tester/.local \( -type f -o -type l \) | grep -v '/delupad.app/share/' | sort | sed 's#/home/tester#~#'
echo "--- links"; ls -l /home/tester/.local/bin | sed 's#/home/tester#~#g'
echo "--- menu entry"; sed 's#/home/tester#~#g' /home/tester/.local/share/applications/app.delu.pad.desktop
echo "--- ownership and modes"; stat -c '%U %A %n' $APP/bin/delu-pad $APP /home/tester/.local/share/applications/app.delu.pad.desktop | sed 's#/home/tester#~#'
check "delu-pad is executable" [ -x $APP/bin/delu-pad ]
check "delu is executable" [ -x $APP/bin/delu ]
check "links point into the app" [ "$(readlink /home/tester/.local/bin/delu-pad)" = $APP/bin/delu-pad ]
check "menu entry starts the installed copy" grep -qx "Exec=$APP/bin/delu-pad %U" /home/tester/.local/share/applications/app.delu.pad.desktop
check "desktop-file-validate" desktop-file-validate /home/tester/.local/share/applications/app.delu.pad.desktop
check "the 512x512 icon is in ~/.local/share/icons" [ -f /home/tester/.local/share/icons/hicolor/512x512/apps/app.delu.pad.png ]
check "nothing owned by root under home" [ -z "$(find /home/tester ! -user tester | head -1)" ]

say "4. the installed programs run"
as tester /home/tester/.local/bin/delu version; rc=$?
echo "exit status: $rc"
check "delu version runs through the link" [ $rc -eq 0 ]
sha256sum $APP/bin/delu-pad | awk '{print "delu-pad sha256 " $1}'
echo "--- delu-pad under a virtual display (smoke-window.sh: a mapped Delupad window and no panic)"
as tester bash /work/smoke-window.sh /home/tester/.local/bin/delu-pad "installed via install.sh"; rc=$?
echo "exit status: $rc"
check "delu-pad opens a window" [ $rc -eq 0 ]

say "5. upgrade over the existing install"
touch $APP/OLD-MARKER
as tester $INSTALL >/dev/null; rc=$?
echo "exit status: $rc"
check "upgrade succeeded" [ $rc -eq 0 ]
check "old copy's files are gone" [ ! -e $APP/OLD-MARKER ]
check "no staging or backup folders left" no_leftovers

say "6. refuses while Delupad is running (the real app, started through the ~/.local/bin link)"
Xvfb :98 -screen 0 1280x800x24 -nolisten tcp >/tmp/xvfb98.log 2>&1 &
XVFB_PID=$!
sleep 2
mkdir -p /tmp/delu-home && chown tester /tmp/delu-home
runuser -u tester -- env HOME=/home/tester DISPLAY=:98 DELU_HOME=/tmp/delu-home /home/tester/.local/bin/delu-pad >/tmp/app.log 2>&1 &
sleep 8
APP_PID=$(runuser -u tester -- sh -c 'for p in /proc/[0-9]*; do e=$(readlink $p/exe 2>/dev/null); case $e in */delupad.app/bin/delu-pad) echo ${p#/proc/}; esac; done' | head -1)
echo "app running: pid ${APP_PID:-none}, exe $(runuser -u tester -- readlink /proc/${APP_PID:-0}/exe | sed 's#/home/tester#~#') (started as ~/.local/bin/delu-pad)"
check "the app is running" [ -n "$APP_PID" ]
touch $APP/RUNNING-MARKER
as tester $INSTALL; rc=$?
echo "exit status: $rc"
check "refused while running" [ $rc -ne 0 ]
check "running copy untouched" [ -f $APP/RUNNING-MARKER ]
kill "${APP_PID:-0}"; sleep 2; kill $XVFB_PID; sleep 1
as tester $INSTALL >/dev/null; rc=$?
echo "after quitting the app, exit status: $rc"
check "installs once the app is closed" [ $rc -eq 0 ]
check "and replaced the copy" [ ! -e $APP/RUNNING-MARKER ]

say "7. checksum mismatch: SHA256SUMS served with a wrong hash"
before=$(tree_hash $APP)
kill $SERVER_PID 2>/dev/null; sleep 1
python3 -m http.server $PORT --bind 127.0.0.1 --directory /bucket-bad >/tmp/server-bad.log 2>&1 &
sleep 1
echo "--- fresh user (nothing installed):"
as tester2 $INSTALL; rc=$?
echo "exit status: $rc"
check "refused" [ $rc -ne 0 ]
check "nothing in the home folder" no_home_files tester2
echo "--- user with an existing install:"
as tester $INSTALL; rc=$?
echo "exit status: $rc"
check "refused" [ $rc -ne 0 ]
check "existing install unchanged (tree hash identical)" [ "$before" = "$(tree_hash $APP)" ]
check "no staging or backup folders left" no_leftovers

say "done: $FAILS check(s) failed"
exit $FAILS
