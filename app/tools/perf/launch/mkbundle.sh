#!/bin/zsh
# A test copy of a Delu Pad bundle that the perf harness can inject qperf.dylib into:
#   mkbundle.sh <skeleton.app> <out.app> <tag> [binary]
# <skeleton.app> is a shipped bundle (Info.plist, icon, CLI); [binary] replaces its delu-pad
# (a dist build of another tag). The copy gets its own bundle id (app.delu.pad.perf-<tag>,
# so it shares no defaults or Launch Services entry with an installed Delu Pad) and an ad-hoc
# signature without the hardened runtime (which would refuse DYLD_INSERT_LIBRARIES).
# The code itself is unchanged; the binary's sha256 is printed for the record.
set -euo pipefail
skel=$1 out=$2 tag=$3 bin=${4:-}
rm -rf "$out"
ditto "$skel" "$out"
[[ -n $bin ]] && cp "$bin" "$out/Contents/MacOS/delu-pad"
plist="$out/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set CFBundleIdentifier app.delu.pad.perf-$tag" -c "Set CFBundleName Delu Pad perf $tag" "$plist"
/usr/libexec/PlistBuddy -c "Set CFBundleDisplayName Delu Pad perf $tag" "$plist" 2>/dev/null || true
codesign --force --deep --sign - "$out" 2>/dev/null
xattr -cr "$out"
shasum -a 256 "$out/Contents/MacOS/delu-pad"
