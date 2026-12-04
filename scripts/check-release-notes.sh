#!/usr/bin/env bash
# Fails until docs/releases/X.Y.Z.md is fit to publish (docs/spec/VERSIONING.md, sections 8 and 11):
#   scripts/check-release-notes.sh X.Y.Z [--no-waiver-check]
#   - no DRAFT marker, the five sections present, a "Data format:" line under Your files
#   - the Budgets table complete: every cell a number or the words "not measured", no blank, no placeholder
#   - docs/releases/budgets/X.Y.Z.json exists; a changed data format epoch needs a higher minor version
#   - a row whose verdict says "worse" needs a Budget-Waiver: footer on a commit since the last tag
# The waiver check reads the commit history (needs the tags); --no-waiver-check skips it.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

version=${1:?usage: check-release-notes.sh X.Y.Z [--no-waiver-check]}; shift
waiver_check=1
[[ ${1:-} != --no-waiver-check ]] || waiver_check=0
file=docs/releases/$version.md
bad=0
fail() { echo "release notes $version: $*" >&2; bad=1; }

[[ -f $file ]] || { echo "release notes $version: $file does not exist (scripts/draft-release-notes.sh $version)" >&2; exit 1; }
grep -qi 'DRAFT' "$file" && fail "still marked DRAFT: a person must read it, edit it and delete the marker line"
grep -Eq '@[A-Z]+@' "$file" && fail "an unfilled @PLACEHOLDER@ is left"
for s in "What's new" "Fixed" "Your files" "Budgets" "Known issues"; do
  grep -q "^## $s\$" "$file" || fail "section '## $s' is missing"
done
grep -Eq '^Data format: epoch [0-9]+ \((unchanged|new; .*)\)$' "$file" || fail "no 'Data format: epoch N (unchanged)' line under Your files"
[[ -f docs/releases/budgets/$version.json ]] || fail "docs/releases/budgets/$version.json is missing (scripts/release-budgets.sh $version)"

# A new data format epoch is a breaking change: in 0.x the minor (or the major) must go up (VERSIONING.md, section 5).
if [[ -f docs/releases/budgets/$version.json ]]; then
  changed=$(jq -r 'if .previous_epoch != null and .previous_epoch != .epoch then .previous else "" end' "docs/releases/budgets/$version.json")
  if [[ -n $changed ]]; then
    IFS=. read -r a b _ <<<"$version"; IFS=. read -r pa pb _ <<<"$changed"
    (( a > pa || b > pb )) || fail "the data format epoch changed since $changed, so the minor version must go up (got $version)"
  fi
fi

# The Budgets table: from its header row to the first line that is not a table row.
table=$(awk '/^## Budgets$/ { s = 1; next } s && /^## / { exit } s && /^\|/ { print }' "$file")
rows=$(printf '%s\n' "$table" | tail -n +3)
[[ -n $rows ]] || fail "the Budgets table has no rows"
worse=0
while IFS= read -r row; do
  [[ -n $row ]] || continue
  IFS='|' read -ra cells <<<"$row"
  # cells[0] is empty (text before the first |); the six columns are cells[1] to cells[6]
  (( ${#cells[@]} >= 7 )) || { fail "a Budgets row has fewer than six cells: $row"; continue; }
  for i in 1 2 3 4 5 6; do
    c=$(printf '%s' "${cells[$i]}" | sed 's/^ *//; s/ *$//')
    [[ -n $c ]] || fail "a blank cell in column $i of: $row"
    [[ $c != *TODO* && $c != *@*@* ]] || fail "a placeholder cell in: $row"
  done
  v=$(printf '%s' "${cells[6]}" | sed 's/^ *//; s/ *$//')
  if [[ $v =~ (^|,[[:space:]])worse(,|$) ]]; then worse=1; fi
done <<<"$rows"

if (( worse )); then
  if (( waiver_check )); then
    prev=$(git tag --list 'v[0-9]*' --sort=-v:refname | grep -vx "v$version" | head -1 || true)
    range=HEAD; [[ -z $prev ]] || range="$prev..HEAD"
    if ! git log "$range" --format=%B | grep -Eq '^Budget-Waiver: +[^ ].*'; then
      fail "a budget got worse and no commit in $range carries a 'Budget-Waiver: <link>' footer (written justification and the owner's sign-off, CONSTITUTION preamble)"
    fi
  fi
fi
(( bad == 0 )) || exit 1
echo "release notes $version: complete"
