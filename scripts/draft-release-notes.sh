#!/usr/bin/env bash
# Drafts docs/releases/X.Y.Z.md from the commit footers and the budgets (docs/spec/VERSIONING.md, sections 8 and 11).
#   scripts/draft-release-notes.sh X.Y.Z [--force] [-- release-budgets.sh options]
# Release-Note: footers become "What's new" (or "Fixed" on a fix commit), Data-Format: footers become the
# data format line, over-budget rows become Known issues. The draft carries a DRAFT marker: a person reads
# and edits it, deletes the marker, and scripts/check-release-notes.sh then passes. Nothing here publishes.
# GIT_CLIFF=<path> overrides the git-cliff binary.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

die() { echo "draft-release-notes.sh: $*" >&2; exit 1; }
version=${1:?usage: draft-release-notes.sh X.Y.Z [--force] [-- release-budgets.sh options]}; shift
force=0
if [[ ${1:-} == --force ]]; then force=1; shift; fi
if [[ ${1:-} == -- ]]; then shift; fi
file=docs/releases/$version.md
[[ ! -f $file || $force == 1 ]] || die "$file exists (a person may have edited it); use --force to replace it"
cliff=${GIT_CLIFF:-git-cliff}
command -v "$cliff" >/dev/null || die "git-cliff is not installed (cargo install git-cliff, or brew install git-cliff)"
command -v jq >/dev/null || die "jq is needed"

lines=$("$cliff" --config cicd/cliff-notes.toml --unreleased --tag "v$version")
section() { printf '%s\n' "$lines" | awk -F'|' -v tag="$1" '$1 == tag { sub(/^[^|]*\|/, ""); print "- " $0 }'; }
new=$(section NEW); fixed=$(section FIX); files=$(section FILES)
[[ -n $new ]] || new="- Nothing new for you in this release."
[[ -n $fixed ]] || fixed="- No fixes for you in this release."

# The data format line: a Data-Format: footer says the epoch changed; else the last release's epoch carries.
last_epoch=1
last=$(find docs/releases/budgets -name '*.json' ! -name "$version.json" 2>/dev/null | awk -F/ '{ n = $NF; sub(/\.json$/, "", n); print n "\t" $0 }' | sort -V | tail -1 | cut -f2)
[[ -z $last ]] || last_epoch=$(jq -r '.epoch // 1' "$last")
if [[ -n $files ]]; then
  epoch=$(printf '%s\n' "$files" | sed -n 's/^- epoch \([0-9][0-9]*\).*/\1/p' | tail -1)
  [[ -n $epoch ]] || die "a Data-Format: footer must read 'epoch N', got: $files"
  datafmt="Data format: epoch $epoch (new; older versions open this vault read-only; minimum app $version)"
else
  epoch=$last_epoch
  datafmt="Data format: epoch $epoch (unchanged)"
fi

table=$(scripts/release-budgets.sh "$version" --epoch "$epoch" "$@")
known=$(jq -r '.metrics[] | select(.verdict | test("over budget")) | "- \(.label): \(.value), over its budget (\(.budget))."' "docs/releases/budgets/$version.json")
[[ -n $known ]] || known="- None known."

template=$(cat docs/releases/TEMPLATE.md)
fill() { template=${template//"$1"/"$2"}; }
fill @VERSION@ "$version"; fill @NEW@ "$new"; fill @FIXED@ "$fixed"; fill @FILES@ "$datafmt"
fill @BUDGETS@ "$table"; fill @KNOWN@ "$known"
printf '%s\n' "$template" >"$file"
echo "drafted $file: read it, edit it, delete the DRAFT line" >&2
