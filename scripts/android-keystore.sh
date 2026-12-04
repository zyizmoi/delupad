#!/usr/bin/env bash
# The Android release keystore of Delu Pad, kept in the macOS keychain, never in the repo or a file.
# Same pattern as scripts/keys.sh: Apple's /usr/bin/security against the default (login) keychain.
#
#   scripts/android-keystore.sh setup      show the one-time command the owner runs
#   scripts/android-keystore.sh generate   make the key (keytool, in a private temp dir) and store it
#   scripts/android-keystore.sh check      the keychain holds a usable, non-debug release key
#   scripts/android-keystore.sh cert       the SHA-256 fingerprint of the release certificate
#   scripts/android-keystore.sh materialize DIR
#                                          write DIR/release.p12 and DIR/signing.properties for Gradle
#                                          (scripts/android-build.sh does this in a 0700 temp dir and
#                                          deletes it on exit)
#   scripts/android-keystore.sh rm         delete the key (an installed app can then never be updated)
#
# Service "delu-pad-android-release". Accounts: store-password (also the key password, PKCS12 has one),
# and keystore-0, keystore-1, ... (the base64 keystore, in 3000-character pieces because
# "security -i" reads lines up to about 4,000 characters). The alias is fixed: delu.
# --service NAME (before the command) uses another service, for tests with a throwaway key.
# Secrets are never an argument, an environment variable or a file outside a 0700 temp dir that is
# removed on exit: they go to the keychain through "security -i" (a command on stdin).
# Losing the key means no update can ever replace an installed release app. Back it up
# (Keychain Access, or "materialize" to an encrypted disk image) before the first public APK.
set -euo pipefail

SERVICE="delu-pad-android-release"
ALIAS="delu"
SEC=/usr/bin/security
PIECE=3000

die() { echo "android-keystore.sh: $*" >&2; exit 1; }

usage() {
  cat >&2 <<'EOF'
usage: scripts/android-keystore.sh [--service NAME] setup | generate [--replace] | check | cert | materialize DIR | rm
EOF
  exit 2
}

if [ "${1:-}" = "--service" ]; then
  [ $# -ge 2 ] || usage
  SERVICE="$2"
  shift 2
fi
[ "$(uname -s)" = Darwin ] || die "the release keystore lives in the macOS keychain; this system is not supported"
[ -x "$SEC" ] || die "$SEC not found"
# The same JDK as scripts/android-build.sh. /usr/bin/keytool is only a stub on a Mac with no JDK.
JAVA_HOME="${JAVA_HOME:-/opt/homebrew/opt/openjdk@21}"
KEYTOOL="$JAVA_HOME/bin/keytool"
[ -x "$KEYTOOL" ] || die "keytool not found in $JAVA_HOME (a JDK 17+; brew install openjdk@21, or set JAVA_HOME)"

root="$(cd "$(dirname "$0")/.." && pwd)"
tmp=""
cleanup() { [ -z "$tmp" ] || rm -rf "$tmp"; }
trap cleanup EXIT
private_dir() { umask 077; tmp="$(mktemp -d "${TMPDIR:-/tmp}/delu-keystore.XXXXXX")"; }

kc_exists() { "$SEC" find-generic-password -s "$SERVICE" -a "$1" >/dev/null 2>&1; }
kc_get() { "$SEC" find-generic-password -s "$SERVICE" -a "$1" -w 2>/dev/null; }
kc_put() { printf 'add-generic-password -U -s %s -a %s -l "Delu Pad Android release key: %s" -w %s\n' "$SERVICE" "$1" "$1" "$2" | "$SEC" -i >/dev/null; }
kc_rm() { "$SEC" delete-generic-password -s "$SERVICE" -a "$1" >/dev/null 2>&1 || true; }
kc_clear_pieces() { local i=0; while kc_exists "keystore-$i"; do kc_rm "keystore-$i"; i=$((i + 1)); done; }

have_key() { kc_exists store-password && kc_exists keystore-0; }

# Write the keystore and Gradle's properties into DIR (already private).
write_material() {
  local dir="$1" i=0 b64="" part pw
  while kc_exists "keystore-$i"; do
    part="$(kc_get "keystore-$i")" || die "could not read keystore-$i from the keychain"
    b64="$b64$part"
    i=$((i + 1))
  done
  [ -n "$b64" ] || die "no release keystore in the keychain (service $SERVICE). Run: scripts/android-keystore.sh setup"
  printf '%s' "$b64" | base64 -d > "$dir/release.p12" || die "the stored keystore is not valid base64"
  pw="$(kc_get store-password)" || die "could not read store-password from the keychain"
  {
    printf 'storeFile=%s\n' "$dir/release.p12"
    printf 'storePassword=%s\n' "$pw"
    printf 'keyAlias=%s\n' "$ALIAS"
    printf 'keyPassword=%s\n' "$pw"
  } > "$dir/signing.properties"
  chmod 600 "$dir/release.p12" "$dir/signing.properties"
}

# keytool reads the password from a file in the private dir, so it is not in argv.
keytool_list() {
  local dir="$1"
  grep '^storePassword=' "$dir/signing.properties" | cut -d= -f2- | tr -d '\n' > "$dir/pw"
  "$KEYTOOL" -list -v -storetype PKCS12 -keystore "$dir/release.p12" -storepass:file "$dir/pw" -alias "$ALIAS" 2>&1
}

cmd="${1:-}"; [ $# -eq 0 ] || shift
case "$cmd" in
  setup)
    [ $# -eq 0 ] || usage
    cat <<EOF
Delu Pad needs one Android release key before any public APK or AAB. It is made on your Mac and kept
in your login keychain (service $SERVICE). Nothing goes in the repo, a file or an environment variable.

Run this once, on the Mac that builds releases:

    $root/scripts/android-keystore.sh generate

It makes a 2048-bit RSA key valid for 10,000 days with a random password, stores the keystore and the
password in the keychain, prints the certificate fingerprint, and removes its temp files. Then:

    scripts/android-keystore.sh check      # confirms the key opens and is not the debug key
    VARIANT=release scripts/android-build.sh

Back the key up before the first public APK: if it is lost, no update can replace an installed app.
EOF
    ;;
  generate)
    replace=0
    if [ "${1:-}" = "--replace" ]; then replace=1; shift; fi
    [ $# -eq 0 ] || usage
    if have_key && [ "$replace" = 0 ]; then
      die "a release key already exists in the keychain. Replacing it breaks updates of every installed app; pass --replace only if no release was ever published"
    fi
    command -v openssl >/dev/null || die "openssl not found"
    private_dir
    pw="$(openssl rand -base64 48 | tr -dc 'A-Za-z0-9' | cut -c1-32)"
    [ "${#pw}" -eq 32 ] || die "could not make a password (openssl rand)"
    printf '%s' "$pw" > "$tmp/pw"
    "$KEYTOOL" -genkeypair -storetype PKCS12 -keystore "$tmp/release.p12" -alias "$ALIAS" \
      -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Delu Pad, O=Delu Pad" \
      -storepass:file "$tmp/pw" -keypass:file "$tmp/pw" >/dev/null 2>&1 || die "keytool could not generate the key"
    b64="$(base64 < "$tmp/release.p12" | tr -d '\n')"
    # Clear the old pieces first: a shorter new keystore must not leave a stale tail.
    kc_clear_pieces
    i=0
    while [ $((i * PIECE)) -lt "${#b64}" ]; do
      kc_put "keystore-$i" "${b64:$((i * PIECE)):$PIECE}"
      i=$((i + 1))
    done
    kc_put store-password "$pw"
    pw=""; b64=""
    have_key || die "the key was not saved"
    echo "saved the release key in the keychain (service $SERVICE)."
    "$0" --service "$SERVICE" cert
    ;;
  check)
    [ $# -eq 0 ] || usage
    have_key || die "no release key in the keychain. Run: scripts/android-keystore.sh setup"
    private_dir
    write_material "$tmp"
    out="$(keytool_list "$tmp")" || die "the stored keystore does not open with the stored password"
    case "$out" in
      *"Android Debug"*) die "the stored key is an Android debug key; refusing" ;;
    esac
    echo "release key ok (alias $ALIAS)"
    ;;
  cert)
    [ $# -eq 0 ] || usage
    have_key || die "no release key in the keychain. Run: scripts/android-keystore.sh setup"
    private_dir
    write_material "$tmp"
    keytool_list "$tmp" | grep -E 'Owner:|SHA256:|Valid from' || die "could not read the certificate"
    ;;
  materialize)
    [ $# -eq 1 ] || usage
    [ -d "$1" ] || die "$1 is not a directory"
    dir="$(cd "$1" && pwd)"
    case "$dir" in
      "$root"|"$root"/*) die "refusing to write key material inside the repo" ;;
    esac
    umask 077
    write_material "$dir"
    ;;
  rm)
    [ $# -eq 0 ] || usage
    kc_clear_pieces
    kc_rm store-password
    echo "removed the release key from the keychain"
    ;;
  *) usage ;;
esac
