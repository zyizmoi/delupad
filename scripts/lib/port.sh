# shellcheck shell=sh
# Sourced by the dev-server scripts. require_free_port <port> <what> prints the port when nothing listens on it, and
# otherwise one plain line on stderr and a failing status.
require_free_port() {
  if python3 - "$1" 2> /dev/null << 'PY'
import socket, sys
s = socket.socket()
try:
    s.bind(("127.0.0.1", int(sys.argv[1])))
except (OSError, ValueError):
    sys.exit(1)
PY
  then
    printf '%s\n' "$1"
  else
    echo "$2: port $1 is already in use; set PORT=<a free port>" >&2
    return 1
  fi
}
