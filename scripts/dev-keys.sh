#!/usr/bin/env bash
# Your own provider API keys for development: debug-build tools, live tests, live evals and the dev
# proxy read them from your OS keychain. Nothing here is needed for a normal build or test run.
#
#   scripts/dev-keys.sh set <name>    add or replace a key (the value is prompted for, hidden)
#   scripts/dev-keys.sh list          the names stored, never the keys
#   scripts/dev-keys.sh rm <name>     delete a key
#
# <name> is a provider id from delu-llm: anthropic, openai, openrouter, opencode-go,
# vercel-ai-gateway (vercel-gateway is accepted), google, deepseek, and so on.
#
# macOS: Apple's /usr/bin/security, login keychain. Linux: secret-tool (libsecret-tools).
# Either way the entry has service "delu-pad-dev" and account = <name>, which is what
# crates/delu-native (dev_keys.rs, DEV_SERVICE) reads. The key is never an argument or an
# environment variable, so it stays out of shell history and process listings, and no command here
# prints it. Release builds contain no code that reads these entries.
set -euo pipefail

SERVICE="delu-pad-dev"

die() { echo "dev-keys.sh: $*" >&2; exit 1; }

usage() {
  cat >&2 <<'EOF'
usage: scripts/dev-keys.sh set <name>
       scripts/dev-keys.sh list
       scripts/dev-keys.sh rm <name>
names: anthropic, openai, openrouter, opencode-go, vercel-ai-gateway, google, deepseek, ...
EOF
  exit 2
}

[ $# -ge 1 ] || usage
cmd="$1"; shift

# One name rule for the script and for the Rust side: lowercase letters, digits, dot and dash.
canonical() {
  local n="$1"
  [[ "$n" =~ ^[a-z0-9][a-z0-9.-]{0,62}$ ]] || die "bad name '$n' (use lowercase letters, digits, '.' and '-')"
  [ "$n" = "vercel-gateway" ] && n="vercel-ai-gateway"
  printf '%s' "$n"
}

case "$(uname -s)" in
  Darwin)
    SEC=/usr/bin/security
    [ -x "$SEC" ] || die "$SEC not found"
    # With -w last and no value, security prompts for the password on the terminal (hidden).
    b_set()    { "$SEC" add-generic-password -U -s "$SERVICE" -a "$1" -l "Delupad dev key: $1" -w; }
    b_exists() { "$SEC" find-generic-password -s "$SERVICE" -a "$1" >/dev/null 2>&1; }
    b_rm()     { "$SEC" delete-generic-password -s "$SERVICE" -a "$1" >/dev/null 2>&1; }
    # Attributes only (no -w or -d), so no secret is read and nothing prompts.
    b_names()  {
      "$SEC" dump-keychain 2>/dev/null | awk -v svc="$SERVICE" '
        function flush() { if (acct != "" && svce == svc) print acct; acct = ""; svce = "" }
        /^class:/ { flush() }
        /"acct"<blob>="/ { acct = $0; sub(/^.*"acct"<blob>="/, "", acct); sub(/"[^"]*$/, "", acct) }
        /"svce"<blob>="/ { svce = $0; sub(/^.*"svce"<blob>="/, "", svce); sub(/"[^"]*$/, "", svce) }
        END { flush() }' | sort -u
    }
    ;;
  Linux)
    command -v secret-tool >/dev/null 2>&1 || die "secret-tool not found (install libsecret-tools)"
    b_set() {
      local v v2
      read -rs -p "Key for $1: " v; echo >&2
      read -rs -p "Again: " v2; echo >&2
      [ -n "$v" ] || die "empty key, nothing saved"
      [ "$v" = "$v2" ] || die "the two entries differ, nothing saved"
      # printf is a shell builtin, so the key is never in a process's arguments.
      printf '%s' "$v" | secret-tool store --label="Delupad dev key: $1" service "$SERVICE" account "$1"
    }
    b_exists() { [ -n "$(secret-tool lookup service "$SERVICE" account "$1" 2>/dev/null)" ]; }
    b_rm()     { secret-tool clear service "$SERVICE" account "$1" >/dev/null 2>&1; }
    b_names()  { secret-tool search --all service "$SERVICE" 2>/dev/null | sed -n 's/^attribute\.account = //p' | sort -u; }
    ;;
  *)
    die "dev keys need the macOS Keychain or Linux secret-tool; this system is not supported"
    ;;
esac

case "$cmd" in
  set)
    [ $# -eq 1 ] || usage
    name="$(canonical "$1")"
    b_set "$name"
    b_exists "$name" || die "the key was not saved"
    echo "saved '$name' in service '$SERVICE'"
    ;;
  list)
    [ $# -eq 0 ] || usage
    names="$(b_names)"
    if [ -n "$names" ]; then echo "$names"; else echo "no dev keys yet (scripts/dev-keys.sh set <name>)" >&2; fi
    ;;
  rm)
    [ $# -eq 1 ] || usage
    name="$(canonical "$1")"
    if b_exists "$name"; then
      b_rm "$name" || die "could not delete '$name'"
      echo "removed '$name'"
    else
      echo "no key named '$name'"
    fi
    ;;
  *) usage ;;
esac
