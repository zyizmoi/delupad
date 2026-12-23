#!/usr/bin/env bash
# Collects the CONSTITUTION budgets for a release.
#   scripts/release-budgets.sh X.Y.Z [--dist DIR] [--apk FILE] [--installer FILE] [--epoch N]
#                                    [--set key=value ...] [--table]
# Writes docs/releases/budgets/X.Y.Z.json and prints the Markdown table (stdout).
# --table prints the table from the existing JSON without measuring anything.
#
# What a script can measure it does: the web folder, wasm (raw and brotli), the APK and the installer, from
# the files you point at (--dist defaults to dist/delu-web, the release-web DAG's output; the same numbers
# scripts/size-gate.py checks against .config/budgets.json). The rest are manual
# measurements: record them with --set key=value, e.g.
#   --set idle_mem_mb=148.9 --set typing_p50_ms=5.06
# Values already in X.Y.Z.json are kept on a re-run. A metric with no number is "not measured".
# MB means 1,000,000 bytes. A row is "worse" when it moved the wrong way by more than 2 % against the last
# release. A worse row is a release that got slower or bigger: the script then fails unless a commit since
# the last tag carries "Budget-Waiver: <link>", the written reason and the maintainer's sign-off
# (CONSTITUTION preamble).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

die() { echo "release-budgets.sh: $*" >&2; exit 1; }
command -v jq >/dev/null || die "jq is needed"

version=${1:?usage: release-budgets.sh X.Y.Z [options]}; shift
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || die "'$version' is not a version"
dist=dist/delu-web; apk=; installer=; epoch=; table_only=0; sets=()
while (( $# )); do
  case $1 in
    --dist) dist=$2; shift 2 ;;
    --apk) apk=$2; shift 2 ;;
    --installer) installer=$2; shift 2 ;;
    --epoch) epoch=$2; shift 2 ;;
    --set) [[ $2 =~ ^[a-z0-9_]+=-?[0-9.]+$ ]] || die "--set wants key=number, got '$2'"; sets+=("$2"); shift 2 ;;
    --table) table_only=1; shift ;;
    *) die "unknown option $1" ;;
  esac
done

dir=docs/releases/budgets
out=$dir/$version.json
mkdir -p "$dir"

# The metrics, in the order of the CONSTITUTION. better: which direction is good. limit: the budget as a number.
defs='[
 {"id":"web_folder_mb","label":"Web download, whole folder (MB)","budget":"under 30","limit":30,"better":"lower","status":"stated"},
 {"id":"web_wasm_mb","label":"Web wasm, raw (MB)","budget":"part of the folder","limit":null,"better":"lower","status":"measured"},
 {"id":"web_compressed_mb","label":"Web download, compressed (MB)","budget":"9 to 16","limit":16,"better":"lower","status":"stated"},
 {"id":"installer_mb","label":"Desktop installer (MB)","budget":"under 30","limit":30,"better":"lower","status":"proposed"},
 {"id":"apk_mb","label":"Android APK (MB)","budget":"under 60","limit":60,"better":"lower","status":"proposed"},
 {"id":"idle_mem_mb","label":"Idle memory, 5k notes (MB)","budget":"under 150","limit":150,"better":"lower","status":"stated"},
 {"id":"idle_cpu_pct","label":"Idle CPU, timers and wake-ups (%)","budget":"0","limit":0,"better":"lower","status":"stated"},
 {"id":"typing_p50_ms","label":"Typing latency P50 (ms)","budget":"under 8","limit":8,"better":"lower","status":"stated"},
 {"id":"typing_p95_ms","label":"Typing latency P95 (ms)","budget":"under 8","limit":8,"better":"lower","status":"stated"},
 {"id":"typing_max_ms","label":"Typing latency max (ms)","budget":"under 8","limit":8,"better":"lower","status":"stated"},
 {"id":"cold_start_ms","label":"Cold start to typing (ms)","budget":"under 400","limit":400,"better":"lower","status":"stated"},
 {"id":"reader_cost_haiku_usd","label":"Reader cost per run, Haiku (USD)","budget":"0.001","limit":0.001,"better":"lower","status":"stated"},
 {"id":"reader_cost_sonnet_usd","label":"Reader cost per run, Sonnet (USD)","budget":"0.01","limit":0.01,"better":"lower","status":"proposed"},
 {"id":"cache_read_share_pct","label":"Prompt cache read share (%)","budget":"at least 80","limit":80,"better":"higher","status":"proposed"}
]'
# The size limits the gates enforce live in .config/budgets.json (scripts/size-gate.py reads them): take them from
# there, in MB, so this table cannot drift from the gate.
budgets_json=.config/budgets.json
[[ -f $budgets_json ]] || die "no $budgets_json"
defs=$(jq -c --slurpfile b "$budgets_json" '
  ($b[0]) as $b
  | {"web_folder_mb": "web.folder_raw", "web_compressed_mb": "web.folder_compressed", "apk_mb": "android.apk",
     "installer_mb": "macos.dmg"} as $map
  | map(if $map[.id] and ($b[$map[.id]].max != null)
        then (($b[$map[.id]].max / 1000000)) as $mb | .limit = $mb | .budget = "under \($mb)" | .status = $b[$map[.id]].status
        else . end)' <<<"$defs")

# --- the table -------------------------------------------------------------------------------------
print_table() {
  jq -r '
    def cell: if . == null then "not measured" else tostring end;
    "| Metric | Budget | Status | This release | Last release | Verdict |",
    "|---|---|---|---|---|---|",
    (.metrics[] | "| \(.label) | \(.budget) | \(.status) | \(.value | cell) | \(if .previous_known then (.previous | cell) else "no earlier release" end) | \(.verdict) |"),
    "| Data format | the epoch line | stated | epoch \(.epoch) | \(if .previous_epoch then "epoch \(.previous_epoch)" else "no earlier release" end) | \(if .previous_epoch == null then "baseline" elif .previous_epoch == .epoch then "unchanged" else "changed" end) |"
  ' "$1"
}
# A row that got worse needs a written reason in the commits of this release.
check_waiver() {
  jq -e 'any(.metrics[]; .verdict | startswith("worse"))' "$1" >/dev/null || return 0
  local last range=HEAD
  last=$(git tag --list 'v[0-9]*' --sort=-v:refname | grep -vx "v$version" | head -1 || true)
  [[ -z $last ]] || range="$last..HEAD"
  git log "$range" --format=%B | grep -E '^Budget-Waiver: +[^ ]' >/dev/null \
    || die "a budget got worse and no commit in $range carries a 'Budget-Waiver: <link>' footer"
}
if (( table_only )); then [[ -f $out ]] || die "$out does not exist"; print_table "$out"; check_waiver "$out"; exit 0; fi

# --- what a script can measure -----------------------------------------------------------------------
mb() { awk -v b="$1" 'BEGIN { printf "%.1f", b / 1000000 }'; }
size() { wc -c <"$1" | tr -d ' '; }
auto='{}'
add() { auto=$(jq -c --arg k "$1" --argjson v "$2" '. + {($k): $v}' <<<"$auto"); }
if [[ -d $dist ]]; then
  total=$(find "$dist" -type f -print0 | xargs -0 wc -c | awk '$2 != "total" { t += $1 } END { print t + 0 }')
  (( total > 0 )) && add web_folder_mb "$(mb "$total")"
  if [[ -f $dist/delu_pad_bg.wasm ]]; then
    add web_wasm_mb "$(mb "$(size "$dist/delu_pad_bg.wasm")")"
  fi
  # the compressed folder, as scripts/size-gate.py counts it: each file brotli -q 11 (gzip -9 without brotli), summed
  if command -v brotli >/dev/null; then comp='brotli -q 11 -c'; else comp='gzip -9 -c'; fi
  csum=$(find "$dist" -type f -print0 | while IFS= read -r -d '' f; do $comp < "$f" | wc -c; done | awk '{ t += $1 } END { print t + 0 }')
  (( csum > 0 )) && add web_compressed_mb "$(mb "$csum")"
fi
[[ -z $apk ]] || { [[ -f $apk ]] || die "no such file: $apk"; add apk_mb "$(mb "$(size "$apk")")"; }
[[ -z $installer ]] || { [[ -f $installer ]] || die "no such file: $installer"; add installer_mb "$(mb "$(size "$installer")")"; }
manual='{}'
for kv in ${sets[@]+"${sets[@]}"}; do
  jq -e --arg k "${kv%%=*}" 'any(.[]; .id == $k)' <<<"$defs" >/dev/null \
    || die "--set: unknown metric '${kv%%=*}' (known: $(jq -r '[.[].id] | join(", ")' <<<"$defs"))"
  manual=$(jq -c --arg k "${kv%%=*}" --argjson v "${kv#*=}" '. + {($k): $v}' <<<"$manual")
done

# --- the last release ------------------------------------------------------------------------------------
prev=
while IFS= read -r f; do
  [[ $(basename "$f" .json) == "$version" ]] || prev=$f
done < <(find "$dir" -name '*.json' | awk -F/ '{ n = $NF; sub(/\.json$/, "", n); print n "\t" $0 }' | sort -V | cut -f2)
prev_json='null'; [[ -z $prev ]] || prev_json=$(cat "$prev")
kept='null'; [[ ! -f $out ]] || kept=$(cat "$out")
[[ -n $epoch ]] || epoch=$(jq -r --argjson k "$kept" --argjson p "$prev_json" '($k.epoch // $p.epoch // 1)' <<<null)

jq -n --arg version "$version" --argjson defs "$defs" --argjson auto "$auto" --argjson manual "$manual" \
  --argjson kept "$kept" --argjson prev "$prev_json" --argjson epoch "$epoch" '
  def kept_value($id): ($kept.metrics // []) | map(select(.id == $id)) | first | .value;
  def prev_entry($id): ($prev.metrics // []) | map(select(.id == $id)) | first;
  def tol: 0.02;
  {
    version: $version,
    previous: ($prev.version // null),
    epoch: $epoch,
    previous_epoch: ($prev.epoch // null),
    metrics: [ $defs[] as $d
      | ($manual[$d.id] // $auto[$d.id] // kept_value($d.id)) as $v
      | (prev_entry($d.id)) as $pe
      | ($pe.value // null) as $pv
      | ($d + {value: $v, previous: $pv, previous_known: ($prev != null)})
      | .over = ($v != null and $d.limit != null and (($d.better == "lower" and $v > $d.limit) or ($d.better == "higher" and $v < $d.limit)))
      | .change = (if $v == null then "not measured"
          elif $pv == null then "baseline"
          elif $d.better == "lower" then (if $v > $pv * (1 + tol) or ($pv == 0 and $v > 0) then "worse" elif $v < $pv * (1 - tol) then "better" else "same" end)
          else (if $v < $pv * (1 - tol) then "worse" elif $v > $pv * (1 + tol) then "better" else "same" end) end)
      | .verdict = (if .change == "not measured" then "not measured" elif .over then .change + ", over budget" else .change end)
      | del(.over, .change)
    ]
  }' >"$out.tmp"
mv "$out.tmp" "$out"
echo "wrote $out" >&2
print_table "$out"
check_waiver "$out"
