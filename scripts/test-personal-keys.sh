#!/usr/bin/env bash
# Proves the personal build's keychain entry is separate from the dev entry: a key stored for the
# dev service is never picked up when reading the personal service, and the other way round.
# Uses two throwaway "delu-pad-test-*" services, so the real delu-pad-dev and delu-pad-personal
# entries are never touched. macOS only (it uses the login keychain); no network, no build.
#
#   scripts/test-personal-keys.sh
set -euo pipefail
cd "$(dirname "$0")/.."

[ "$(uname -s)" = "Darwin" ] || { echo "test-personal-keys.sh: macOS only; skipped"; exit 0; }
KEYS="$PWD/scripts/keys.sh"

dev_svc="delu-pad-test-dev-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"
per_svc="delu-pad-test-personal-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"
dev_key="sk-ant-fake-dev-personal-test-$(od -An -N4 -tx1 /dev/urandom | tr -d ' \n')"
per_key="sk-ant-fake-only-personal-test-$(od -An -N4 -tx1 /dev/urandom | tr -d ' \n')"
work=$(mktemp -d)
fail=0

cleanup() {
  "$KEYS" --service "$dev_svc" rm opencode-go >/dev/null 2>&1 || true
  "$KEYS" --service "$per_svc" rm opencode-go >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

check() { # check <description> <command...>
  local what="$1"; shift
  if "$@"; then echo "ok   $what"; else echo "FAIL $what"; fail=1; fi
}

echo "== two throwaway services"
check "the dev test service starts without a key" \
  bash -c '! "$0" --service "$1" has opencode-go' "$KEYS" "$dev_svc"
check "the personal test service starts without a key" \
  bash -c '! "$0" --service "$1" has opencode-go' "$KEYS" "$per_svc"

echo "== a dev-only key is not visible to the personal service"
python3 -I scripts/tests/pty_set.py "$dev_svc" opencode-go "$dev_key" "$KEYS" >"$work/set.out"
check "the dev test service has the key" \
  bash -c '"$0" --service "$1" has opencode-go' "$KEYS" "$dev_svc"
check "the personal test service still has none" \
  bash -c '! "$0" --service "$1" has opencode-go' "$KEYS" "$per_svc"
check "personal get returns nothing for the dev-only key" \
  bash -c '! "$0" --service "$1" get opencode-go >/dev/null 2>&1' "$KEYS" "$per_svc"
check "the set output never held the key" \
  bash -c '! grep -q "$0" "$1"' "$dev_key" "$work/set.out"

echo "== the personal service's own key is independent"
python3 -I scripts/tests/pty_set.py "$per_svc" opencode-go "$per_key" "$KEYS" >"$work/set-per.out"
got_dev=$("$KEYS" --service "$dev_svc" get opencode-go)
got_per=$("$KEYS" --service "$per_svc" get opencode-go)
check "dev get returns the dev key" test "$got_dev" = "$dev_key"
check "personal get returns the personal key" test "$got_per" = "$per_key"
check "the two values differ" test "$got_dev" != "$got_per"

echo "== removing the personal key leaves the dev key"
"$KEYS" --service "$per_svc" rm opencode-go >/dev/null
check "personal has no key again" \
  bash -c '! "$0" --service "$1" has opencode-go' "$KEYS" "$per_svc"
check "the dev key is still there" \
  bash -c '"$0" --service "$1" has opencode-go' "$KEYS" "$dev_svc"

[ "$fail" -eq 0 ] && echo "all personal key checks passed"
exit "$fail"
