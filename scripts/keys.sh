#!/usr/bin/env bash
# Local API keys for Delu Pad: add each key once, use it in debug builds, live tests and evals.
#
#   scripts/keys.sh set <name>    add or replace a key (the value is prompted for, hidden)
#   scripts/keys.sh list          names and the last 4 characters of each key
#   scripts/keys.sh has <name>    exit status only: 0 with the key, 1 without (no output)
#   scripts/keys.sh get <name>    the key on stdout, for a build's pipe or private temp file (no newline)
#   scripts/keys.sh rm <name>     delete a key
#
# The default service is "delu-pad-dev" (debug builds, live tests, evals). Personal builds read a
# separate entry under "delu-pad-personal" (scripts/linux-personal.sh, scripts/android-build.sh
# --personal) with `--service delu-pad-personal`; there is no fallback to the dev entry.
#
# `has` and `get` are for build scripts. `get` prints the secret: never redirect it into the
# repository, an argument, an environment variable or a log. The Linux build pipes it into the
# container's stdin; the Android build writes it to a private temp file that its traps remove.
#
# Names are delu-llm's provider ids: anthropic, openai, openrouter, opencode-go,
# vercel-ai-gateway (vercel-gateway is accepted), google, deepseek, and so on.
#
# macOS: Apple's /usr/bin/security against the default (login) keychain, service "delu-pad-dev",
# account = name. Linux: secret-tool (libsecret), attributes service/account. Nothing else is
# supported. The key is never an argument or an environment variable, so it stays out of shell
# history and process listings. Debug builds read the dev entries (crates/delu-native, dev_keys.rs);
# release builds never do.
#
# --service <name> (before the command) uses another service name; the tests use it with
# throwaway "delu-pad-test-<random>" services.
set -euo pipefail

SERVICE="delu-pad-dev"

die() { echo "keys.sh: $*" >&2; exit 1; }

usage() {
  cat >&2 <<'EOF'
usage: scripts/keys.sh [--service NAME] set <name>
       scripts/keys.sh [--service NAME] list
       scripts/keys.sh [--service NAME] has <name>
       scripts/keys.sh [--service NAME] get <name>
       scripts/keys.sh [--service NAME] rm <name>
names: anthropic, openai, openrouter, opencode-go, vercel-ai-gateway, google, deepseek, ...
EOF
  exit 2
}

if [ "${1:-}" = "--service" ]; then
  [ $# -ge 2 ] || usage
  SERVICE="$2"
  shift 2
fi
[ $# -ge 1 ] || usage
cmd="$1"; shift

# One name rule for the script and for the Rust side: lowercase letters, digits, dot and dash.
canonical() {
  local n="$1"
  [[ "$n" =~ ^[a-z0-9][a-z0-9.-]{0,62}$ ]] || die "bad name '$n' (use lowercase letters, digits, '.' and '-')"
  [ "$n" = "vercel-gateway" ] && n="vercel-ai-gateway"
  printf '%s' "$n"
}

# The last 4 characters, or stars for a value too short to show any of it.
tail4() {
  local v="$1"
  if [ "${#v}" -ge 12 ]; then printf '...%s' "${v: -4}"; else printf '(short)'; fi
}

os="$(uname -s)"
case "$os" in
  Darwin)
    SEC=/usr/bin/security
    [ -x "$SEC" ] || die "$SEC not found"
    kc_default="$("$SEC" default-keychain 2>/dev/null || true)"
    case "$kc_default" in
      *login.keychain*) ;;
      *) echo "keys.sh: note: the default keychain is not the login keychain ($kc_default)" >&2 ;;
    esac
    b_set()    { "$SEC" add-generic-password -U -s "$SERVICE" -a "$1" -l "Delu Pad dev key: $1" -w; }
    b_exists() { "$SEC" find-generic-password -s "$SERVICE" -a "$1" >/dev/null 2>&1; }
    b_get()    { "$SEC" find-generic-password -s "$SERVICE" -a "$1" -w 2>/dev/null; }
    b_rm()     { "$SEC" delete-generic-password -s "$SERVICE" -a "$1" >/dev/null 2>&1; }
    # Attributes only (no -d), so no secret is read and nothing prompts.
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
      printf '%s' "$v" | secret-tool store --label="Delu Pad dev key: $1" service "$SERVICE" account "$1"
    }
    b_exists() { [ -n "$(secret-tool lookup service "$SERVICE" account "$1" 2>/dev/null)" ]; }
    b_get()    { secret-tool lookup service "$SERVICE" account "$1" 2>/dev/null; }
    b_rm()     { secret-tool clear service "$SERVICE" account "$1" >/dev/null 2>&1; }
    b_names()  { secret-tool search --all service "$SERVICE" 2>/dev/null | sed -n 's/^attribute\.account = //p' | sort -u; }
    ;;
  *)
    echo "keys.sh: dev keys need the macOS Keychain or Linux secret-tool; $os is not supported." >&2
    echo "keys.sh: on this system use the app's own key field (Settings > Delu) instead." >&2
    exit 2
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
    n=0
    while IFS= read -r name; do
      [ -n "$name" ] || continue
      v="$(b_get "$name" || true)"
      printf '%-20s %s\n' "$name" "$(tail4 "$v")"
      v=""
      n=$((n + 1))
    done < <(b_names)
    [ "$n" -gt 0 ] || echo "no dev keys yet (scripts/keys.sh set <name>)" >&2
    ;;
  has)
    [ $# -eq 1 ] || usage
    if b_exists "$(canonical "$1")"; then exit 0; else exit 1; fi
    ;;
  get)
    [ $# -eq 1 ] || usage
    name="$(canonical "$1")"
    v="$(b_get "$name" || true)"
    [ -n "$v" ] || die "no key named '$name'"
    printf '%s' "$v"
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
