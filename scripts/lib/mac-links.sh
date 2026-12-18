# shellcheck shell=bash
# The linked-library check on the macOS package, for the script that packs it (scripts/release.sh):
# what a shipped binary links decides where it can start.

# mac_links_ok BINARY…: fails on any library a binary links outside macOS's own (/System/Library,
# /usr/lib), such as Homebrew's OpenSSL, which exists only on the Mac that built it.
mac_links_ok() {
  local binary listing links bad=
  for binary in "$@"; do
    listing=$(otool -L "$binary") || return 1
    links=$(printf '%s\n' "$listing" | sed -n 's/^[[:space:]][[:space:]]*\([^[:space:]]*\).*/\1/p' \
      | grep -Ev '^(/System/Library/|/usr/lib/)' || true)
    if [ -n "$links" ]; then
      printf 'mac_links_ok: %s links outside macOS:\n%s\n' "$binary" "$links" >&2
      bad=1
    fi
  done
  return "${bad:-0}"
}
