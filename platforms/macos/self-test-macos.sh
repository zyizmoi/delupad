#!/bin/bash
# Release self-test of a macOS package: unpacks the zip scripts/release.sh
# made into a fresh folder (spaces and CJK in its path, as users' have) and
# runs the app's built-in checks (src/selftest.rs) on a temporary library.
# Never touches the default library (~/Documents/Delupad/notes or an earlier default). Usage:
#   platforms/macos/self-test-macos.sh <delu-pad-…-macos-<arch>[-unsigned].zip> [output dir]
# The output dir (default: a new temporary one) gets report.json, logs and,
# for a failed scenario, its screenshot. Exit code 0: every scenario passed.
set -euo pipefail
zip=${1:?usage: self-test-macos.sh <package.zip> [output dir]}
out=${2:-$(mktemp -d "${TMPDIR:-/tmp}/delu-pad-self-test.XXXXXX")}
mkdir -p "$out"
out=$(cd "$out" && pwd)
place=$(mktemp -d "${TMPDIR:-/tmp}/delu-pad 自检 安装.XXXXXX")
trap 'rm -rf "$place"' EXIT
# unzip, as third-party tools do: stray `._*` entries would break the seal.
unzip -q "$zip" -d "$place"
# The zip keeps the bundle under its own name.
app="$place/Delupad.app"
codesign --verify --deep --strict "$app"
# A notarized package also passes Gatekeeper as downloaded.
if codesign -dv "$app" 2>&1 | grep -q '^TeamIdentifier=[A-Z0-9]'; then
  spctl --assess --type execute "$app"
fi
# The package is sandboxed (platforms/macos/delu-pad.entitlements): it could not read the temporary
# library and test folders below. The checks run on a copy signed ad hoc without the entitlements;
# the sandbox itself is checked by hand (docs/architecture/SANDBOX.md, "Owner steps").
codesign --force --deep --sign - "$app" >/dev/null 2>&1
status=0
"$app/Contents/MacOS/delu-pad" --self-test "$out/run" "$out/report.json" || status=$?
echo "self-test output: $out"
exit "$status"
