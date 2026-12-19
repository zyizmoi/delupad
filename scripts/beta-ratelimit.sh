#!/usr/bin/env bash
# Create or update the WAF rate-limiting rule that caps abuse (and cost) on
# the beta download host (docs/beta/hosting.md): at most 20 requests per
# 10 seconds per IP (per Cloudflare location) on the download paths of
# beta.example.com (/downloads/*, and the old /releases/* and /beta/*
# while the Worker still redirects them), blocked for 10 seconds once
# tripped. The rule is shaped for the Free
# plan this zone is on: Path fields only in expressions (no http.host,
# which is Pro+), the wildcard operator (the matches regex operator is
# Business+), IP as the only counting characteristic, and 10-second
# counting and mitigation periods (the Free limits; see the
# availability-by-plan table in hosting.md Sources). One rate-limiting
# rule is included on the Free plan, and this is it.
#
#   scripts/beta-ratelimit.sh            print the plan, create nothing
#   scripts/beta-ratelimit.sh --go       create or update the rule through the signed-in cf CLI
#
# Nothing changes without --go. With --go the script reads the zone's
# http_ratelimit phase entry point ruleset (cf rulesets entrypoint get),
# appends the rule when the ruleset exists, creates the ruleset with
# the rule when it does not, and replaces the rule in place when one with
# the same description is already there (so a changed path list or limit
# lands without a second rule). No token is handled, stored or printed
# by this script: cf uses its own signed-in session for the maintainer-cloudflare-account
# account (set DELU_BETA_CF_PROFILE only if a different cf profile is
# wanted, DELU_BETA_ZONE only for a different zone). The --go path
# needs python3 to read the ruleset cf returns. Shape per Cloudflare's
# "Create a rate limiting rule via API" guide (hosting.md, Sources).
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
. scripts/lib/beta-host.sh
beta_host_load

ZONE=${DELU_BETA_ZONE:-example.com}
DESCRIPTION="Delupad beta downloads rate limit"
PERIOD=10
REQUESTS=20
MITIGATION=10
# The download prefix comes from the installer (scripts/lib/beta-host.sh); /releases/* and
# /beta/* are the old addresses, covered while the Worker redirects them.
EXPRESSION=$(printf '(http.request.uri.path wildcard "%s/*" or http.request.uri.path wildcard "/releases/*" or http.request.uri.path wildcard "/beta/*")' "$BETA_PATH_PREFIX")
GO=0

die() { echo "beta-ratelimit.sh: $*" >&2; exit 1; }

for arg in "$@"; do
  case $arg in
    --go) GO=1 ;;
    --dry-run) GO=0 ;;
    -h | --help | help)
      sed -n '2,/^set -euo pipefail$/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) die "unknown option '$arg' (options: --go, --dry-run)" ;;
  esac
done

case $ZONE in
  "" | *[!A-Za-z0-9.-]* | -*)
    die "zone name '$ZONE' does not look like a DNS name; set DELU_BETA_ZONE to the zone name"
    ;;
esac

RULE_JSON=$(printf '{"description":"%s","expression":"%s","action":"block","ratelimit":{"characteristics":["cf.colo.id","ip.src"],"period":%s,"requests_per_period":%s,"mitigation_timeout":%s}}' "$DESCRIPTION" "${EXPRESSION//\"/\\\"}" "$PERIOD" "$REQUESTS" "$MITIGATION")
RULESET_JSON=$(printf '{"name":"default","kind":"zone","phase":"http_ratelimit","description":"Rate limiting rules for %s","rules":[%s]}' "$ZONE" "$RULE_JSON")

CFARGS=()
if [ -n "${DELU_BETA_CF_PROFILE:-}" ]; then
  CFARGS=(--profile "$DELU_BETA_CF_PROFILE")
fi

print_plan() {
  printf 'Delupad beta rate-limit plan\n'
  printf '  zone:       %s\n' "$ZONE"
  printf '  scope:      paths %s/, /releases/ and /beta/ in zone %s (Free has no Host field, so the rule is path-only)\n' "$BETA_PATH_PREFIX" "$ZONE"
  printf '  limit:      %s requests per %s seconds per IP, block %s seconds\n' "$REQUESTS" "$PERIOD" "$MITIGATION"
  printf '  expression: %s\n' "$EXPRESSION"
  printf '  rule JSON:  %s\n' "$RULE_JSON"
  printf '  commands with --go:\n'
  printf '    cf'
  for cfarg in ${CFARGS[@]+"${CFARGS[@]}"}; do
    printf ' %s' "$cfarg"
  done
  printf ' --zone %s rulesets entrypoint get http_ratelimit\n' "$ZONE"
  printf '    then cf ... rulesets rules create <ruleset id> --body <rule JSON>          (append)\n'
  printf '    or   cf ... rulesets rules update <rule id> --ruleset-id <ruleset id> --body <rule JSON>   (the rule is there: replace it)\n'
  printf '    or   cf ... rulesets create --body <ruleset JSON with the rule inside>    (no entry point yet)\n'
}

if [ "$GO" = 0 ]; then
  print_plan
  echo "dry run: nothing was created (pass --go to create the rule)."
  exit 0
fi

command -v cf >/dev/null 2>&1 || die "cf CLI not found on PATH; this script creates the rule through the signed-in cf CLI (see docs/beta/hosting.md)"
command -v python3 >/dev/null 2>&1 || die "python3 not found; the --go path uses it to read the ruleset cf returns (install python3 or create the rule in the dashboard, hosting.md)"

print_plan
ENTRYPOINT=$(mktemp "${TMPDIR:-/tmp}/delu-beta-ratelimit.XXXXXX")
trap 'rm -f "$ENTRYPOINT"' EXIT

if cf ${CFARGS[@]+"${CFARGS[@]}"} --zone "$ZONE" rulesets entrypoint get http_ratelimit >"$ENTRYPOINT" 2>/dev/null; then
  # Prints "<ruleset id>|<rule id>": the rule id is empty when our rule (matched by its
  # description) is not in the ruleset yet.
  FOUND=$(python3 -c '
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    data = json.load(handle)
ruleset = data.get("result") if isinstance(data, dict) else None
if not isinstance(ruleset, dict):
    ruleset = data if isinstance(data, dict) else {}
rule_id = ""
for rule in ruleset.get("rules") or []:
    if isinstance(rule, dict) and rule.get("description") == sys.argv[2]:
        rule_id = rule.get("id") or ""
        break
print((ruleset.get("id") or "") + "|" + rule_id)
' "$ENTRYPOINT" "$DESCRIPTION")
  RULESET_ID=${FOUND%%|*}
  RULE_ID=${FOUND#*|}
  [ -n "$RULESET_ID" ] || die "could not read the http_ratelimit ruleset id from the cf output; create the rule in the dashboard instead (hosting.md)"
  if [ -n "$RULE_ID" ]; then
    cf ${CFARGS[@]+"${CFARGS[@]}"} --zone "$ZONE" rulesets rules update "$RULE_ID" --ruleset-id "$RULESET_ID" --body "$RULE_JSON"
    echo "Updated rate-limit rule '$DESCRIPTION' in zone $ZONE (rule $RULE_ID of ruleset $RULESET_ID)."
  else
    cf ${CFARGS[@]+"${CFARGS[@]}"} --zone "$ZONE" rulesets rules create "$RULESET_ID" --body "$RULE_JSON"
    echo "Created rate-limit rule '$DESCRIPTION' in zone $ZONE (appended to ruleset $RULESET_ID)."
  fi
else
  cf ${CFARGS[@]+"${CFARGS[@]}"} --zone "$ZONE" rulesets create --body "$RULESET_JSON"
  echo "Created the http_ratelimit entry point ruleset for zone $ZONE with rule '$DESCRIPTION'."
fi
