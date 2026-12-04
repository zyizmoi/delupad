#!/bin/sh
# Port guard for every dev server (docs/development/ports.md). Usage: port=$(scripts/port-check.sh <port> [label])
# Prints the port to use on stdout. If <port> is free, that is it. If it is taken, it fails with exit 1 and a message
# on stderr naming the PID and its cwd, plus a free port to try, unless AUTO_PORT=1: then it prints the next free
# port above it (skipping the reserved ones) and says so on stderr. It never shares or steals a port.
port=${1:?usage: port-check.sh <port> [label]}
label=${2:-server}
case $port in (*[!0-9]*|'') echo "port-check: '$port' is not a port number" >&2; exit 2;; esac
reserved=" 8791 8792 8830 8099 8819 "

listener() { lsof -nP -tiTCP:"$1" -sTCP:LISTEN 2>/dev/null | head -n 1; }
busy() {
  [ -n "$(listener "$1")" ] && return 0
  # Also catches a listener lsof cannot see (another user's process).
  python3 - "$1" <<'PY' 2>/dev/null
import socket, sys
s = socket.socket()
try:
    s.bind(("127.0.0.1", int(sys.argv[1])))
except OSError:
    sys.exit(0)
sys.exit(1)
PY
}
next_free() {
  p=$1
  while [ "$p" -lt 65535 ]; do
    p=$((p + 1))
    case "$reserved" in (*" $p "*) continue;; esac
    busy "$p" || { echo "$p"; return 0; }
  done
  return 1
}

if ! busy "$port"; then echo "$port"; exit 0; fi

pid=$(listener "$port")
if [ -n "$pid" ]; then
  cwd=$(lsof -a -p "$pid" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p' | head -n 1)
  cmd=$(ps -o command= -p "$pid" 2>/dev/null | cut -c1-100)
  who="PID $pid (cwd ${cwd:-unknown}): $cmd"
else
  who="a process lsof cannot see"
fi
free=$(next_free "$port") || { echo "port-check: no free port above $port" >&2; exit 1; }
if [ "${AUTO_PORT:-0}" = 1 ]; then
  echo "port-check: $label: port $port is in use by $who; using $free instead" >&2
  echo "$free"
  exit 0
fi
echo "port-check: $label: port $port is already in use by $who" >&2
echo "port-check: pick a free port, for example PORT=$free (or AUTO_PORT=1 to take the next free one). Ports: docs/development/ports.md" >&2
exit 1
