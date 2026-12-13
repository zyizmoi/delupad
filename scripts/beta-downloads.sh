#!/usr/bin/env bash
# Print Delupad beta download counts from Workers Analytics Engine
# (docs/beta/hosting.md): one row per day, file and version for the last
# N days, as recorded by the beta downloads Worker.
#
#   scripts/beta-downloads.sh [DAYS]           query the last DAYS days (default 30)
#   scripts/beta-downloads.sh --dry-run [DAYS] print the SQL and the cf command, run nothing
#
# The query goes through the signed-in cf CLI (cf analytics-engine sql
# query), so no token is handled, stored or printed by this script; cf
# uses its own session for the maintainer-cloudflare-account account (set
# DELU_BETA_CF_PROFILE only if a different cf profile is wanted). The
# dataset name defaults to beta_downloads (DELU_BETA_DATASET overrides).
# Counts are weighted by _sample_interval, so a sampled row still counts
# as the downloads it stands for; bytes served is summed the same way.
# Analytics Engine keeps three months of data, so DAYS is capped at 90.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "${BASH_SOURCE[0]}")/.."

DATASET=${DELU_BETA_DATASET:-beta_downloads}
DRY_RUN=0
DAYS_ARG=""

die() { echo "beta-downloads.sh: $*" >&2; exit 1; }

for arg in "$@"; do
  case $arg in
    --dry-run) DRY_RUN=1 ;;
    -h | --help | help)
      sed -n '2,/^set -euo pipefail$/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    -*)
      die "unknown option '$arg' (options: --dry-run)"
      ;;
    *)
      [ -z "$DAYS_ARG" ] || die "give the number of days once (got '$DAYS_ARG' and '$arg')"
      DAYS_ARG=$arg
      ;;
  esac
done

if [ -z "$DAYS_ARG" ]; then
  DAYS=30
else
  case $DAYS_ARG in
    *[!0-9]*) die "days must be a number (got '$DAYS_ARG')" ;;
  esac
  DAYS=$((10#$DAYS_ARG))
fi
[ "$DAYS" -ge 1 ] && [ "$DAYS" -le 90 ] || die "days must be between 1 and 90 (Analytics Engine keeps three months); got $DAYS"
case $DATASET in
  "" | *[!A-Za-z0-9_]* | [0-9]*)
    die "dataset name '$DATASET' is not a plain SQL identifier; set DELU_BETA_DATASET to the dataset name"
    ;;
esac

SQL="SELECT formatDateTime(timestamp, '%Y-%m-%d', 'Etc/UTC') AS day, blob1 AS path, blob2 AS version, SUM(_sample_interval * double1) AS downloads, SUM(_sample_interval * double2) AS bytes FROM $DATASET WHERE timestamp >= NOW() - INTERVAL '$DAYS' DAY GROUP BY day, path, version ORDER BY day ASC, path ASC, version ASC FORMAT JSONEachRow"

CFARGS=()
if [ -n "${DELU_BETA_CF_PROFILE:-}" ]; then
  CFARGS=(--profile "$DELU_BETA_CF_PROFILE")
fi

if [ "$DRY_RUN" = 1 ]; then
  printf 'Delupad beta downloads query (dry run, nothing is queried)\n'
  printf '  dataset: %s\n' "$DATASET"
  printf '  days:    last %s\n' "$DAYS"
  printf '  sql:     %s\n' "$SQL"
  printf '  command: cf'
  for cfarg in ${CFARGS[@]+"${CFARGS[@]}"}; do
    printf ' %s' "$cfarg"
  done
  printf ' analytics-engine sql query --body %q\n' "$SQL"
  exit 0
fi

command -v cf >/dev/null 2>&1 || die "cf CLI not found on PATH; this script queries through the signed-in cf CLI (see docs/beta/hosting.md)"

# FORMAT JSONEachRow returns one JSON object per row on standard output.
# Format it as a table when python3 is there; otherwise print it as-is.
if command -v python3 >/dev/null 2>&1; then
  cf ${CFARGS[@]+"${CFARGS[@]}"} analytics-engine sql query --body "$SQL" | python3 -c '
import json
import sys

rows = []
for line in sys.stdin:
    line = line.strip()
    if line:
        rows.append(json.loads(line))

def whole(value):
    number = float(value)
    return str(int(number)) if number == int(number) else str(number)

if not rows:
    print("no beta downloads recorded in the window")
    sys.exit(0)

print("%-11s %10s %14s  %-14s %s" % ("day", "downloads", "bytes", "version", "path"))
total = 0.0
for row in rows:
    downloads = float(row.get("downloads", 0))
    total += downloads
    version = row.get("version") or "-"
    print(
        "%-11s %10s %14s  %-14s %s"
        % (
            row.get("day", ""),
            whole(downloads),
            whole(row.get("bytes", 0)),
            version,
            row.get("path", ""),
        )
    )
print("%-11s %10s" % ("total", whole(total)))
'
else
  cf ${CFARGS[@]+"${CFARGS[@]}"} analytics-engine sql query --body "$SQL"
fi
