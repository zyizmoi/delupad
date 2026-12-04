"""Runs `keys.sh --service SERVICE set NAME` on a pseudo-terminal and types VALUE at its prompts.

Test helper for scripts/test-dev-keys.sh: `security` reads a hidden key from the terminal, so a
test needs a terminal to type into. The value is a fake one. Usage:

    python3 -I scripts/tests/pty_set.py SERVICE NAME VALUE /path/to/keys.sh
"""
import os
import pty
import select
import sys
import time

service, name, value, script = sys.argv[1:5]
pid, fd = pty.fork()
if pid == 0:
    os.execv(script, [script, "--service", service, "set", name])

seen = b""
typed = 0
deadline = time.time() + 30
while time.time() < deadline:
    ready, _, _ = select.select([fd], [], [], 0.5)
    if not ready:
        continue
    try:
        data = os.read(fd, 1024)
    except OSError:
        break
    if not data:
        break
    seen += data
    low = seen.lower()
    # macOS asks twice ("password data" then "retype"); the Linux script asks "Key for" then "Again".
    want = sum(1 for p in (b"password data", b"retype", b"key for", b"again") if p in low)
    while typed < want:
        os.write(fd, (value + "\n").encode())
        typed += 1

_, status = os.waitpid(pid, 0)
code = os.waitstatus_to_exitcode(status)
# Never echo what was typed; the terminal does not either.
print(seen.decode(errors="replace").replace(value, "<value>"))
sys.exit(code)
