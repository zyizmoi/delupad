#!/bin/zsh
# Mutation testing with cargo-mutants (cicd/mutants.yaml). Local only: nothing here runs on a pull
# request host. cargo-mutants changes the code in small ways (a + for a -, a return value for a
# default) in a scratch copy of the tree and asks whether a test fails; a mutant that no test
# notices (a survivor) is a missing test or a test that checks nothing. The tree itself is never
# touched: cargo-mutants copies it (no --in-place).
#
#   scripts/mutants.sh diff <module>     mutants on the lines this branch changed against $MUTANTS_BASE (main)
#   scripts/mutants.sh module <module>   every mutant of the module's file(s), changed or not
#   scripts/mutants.sh family <name|auto>  a family of the app on its long timeout (auto: by month)
#   scripts/mutants.sh list              the modules and families
#
# key-grid (docs/development/key-grid-mutation.md): the code the key grids guard (design/focus.rs, menu.rs, the press
# and hold handling, the sidebar keys), tested by the rule grid only (render_tests/keys_rule.rs, about 20 minutes of
# CPU a mutant, 3 to 4 minutes on 8 threads). Its mutants are too many for one run: MUTANTS_RE keeps the ones whose
# name matches. It runs in place (a copy of the tree builds cold, and the 218 MB test binary only relinks):
#   MUTANTS_IN_PLACE=1 MUTANTS_TIMEOUT=900 MUTANTS_THREADS=8 MUTANTS_RE='<names>' scripts/mutants.sh module key-grid
# Do not edit the tree while it runs. The log of each mutant (mutants.out/log/) names every cell the grid failed.
#
# Modules: delu-settings, nav-history, transfer (files of apps/delu-pad, tested by their own unit
# tests only, so one mutant costs seconds), delu-doc (the whole crate), frontmatter (crates/delu-md).
# MUTANTS_TEST_PACKAGES="a b" runs the tests of those packages for every mutant (cargo-mutants --test-package; the
# default of frontmatter is delu-md, delu-doc and delu-core, which is where its note-id helpers are exercised).
# MUTANTS_IN_PLACE=1 mutates the tree itself (cargo-mutants --in-place --baseline skip), MUTANTS_TIMEOUT=<s> sets the
# per-mutant test timeout (a skipped baseline gives cargo-mutants none to scale), MUTANTS_THREADS=<n> the test threads.
# MUTANTS_RE=<regex> keeps only the mutants whose name matches, e.g. MUTANTS_RE='frontmatter_(set|remove|get)'.
# Output: target/mutants/<name>/mutants.out/ (missed.txt is the list of survivors, outcomes.json all).
# Exit: 0 when the run finished (survivors are listed, not a failure: this is a review aid, not a
# gate); with MUTANTS_FAIL_ON_SURVIVORS=1, 2 when any mutant survived. Anything else is cargo-mutants'
# own error code (docs: https://mutants.rs/exit-codes.html): 3 timeouts, 4 baseline already failing,
# 5/6 the diff does not match the tree.
# Practice followed: cargo-mutants' --in-diff for the lines a change touched (the docs warn it can miss
# what a full run finds, hence the monthly family run), -- to hand the test filter to cargo test.
set -e
root=${0:A:h:h}
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"
export TMPDIR=${TMPDIR:-$root/target/tmp}
mkdir -p "$TMPDIR"

command -v cargo-mutants > /dev/null || {
  echo "cargo-mutants is not installed: cargo install cargo-mutants --locked  (into ~/.cargo, never vendored)" >&2
  exit 127
}

base=${MUTANTS_BASE:-main}
out=${MUTANTS_OUT:-$root/target/mutants}
# Each mutant is a test run of the filtered tests: the baseline time times this, at least 60 s.
common=(--timeout-multiplier 4 --minimum-test-timeout 60)
# a fixed timeout replaces the scaled one (cargo-mutants refuses both)
[ -z "${MUTANTS_TIMEOUT:-}" ] || common=(--timeout "$MUTANTS_TIMEOUT")

# name -> package, file(s), cargo test arguments after the second --
typeset -A pkg files filter testpkgs
pkg[delu-settings]=delu-pad;  files[delu-settings]='apps/delu-pad/src/delu_settings.rs'; filter[delu-settings]='delu_settings::'
pkg[nav-history]=delu-pad;    files[nav-history]='apps/delu-pad/src/nav_history.rs';     filter[nav-history]='nav_history::'
pkg[transfer]=delu-pad;       files[transfer]='apps/delu-pad/src/transfer.rs';           filter[transfer]='transfer::'
pkg[delu-doc]=delu-doc;       files[delu-doc]='';                                         filter[delu-doc]=''
# the front-matter editor every note write goes through (Article 7's delu-id line): a pure file, seconds a mutant
pkg[frontmatter]=delu-md;     files[frontmatter]='crates/delu-md/src/frontmatter.rs';     filter[frontmatter]=''
testpkgs[frontmatter]='delu-md delu-doc delu-core'
# the rule grid's code: where the keys go (focus.rs), the menus that borrow them (menu.rs), the hold (held_keys.rs),
# the sidebar's keys (tree_keys.rs) and the global shortcuts. Not app.rs (the press_* functions): a file with struct
# literals brings cargo-mutants' "delete field" mutants whatever MUTANTS_RE says, and the 18 Dec run's press_* mutants
# were all missed.
pkg[key-grid]=delu-pad
files[key-grid]='apps/delu-pad/src/design/focus.rs apps/delu-pad/src/design/menu.rs apps/delu-pad/src/held_keys.rs apps/delu-pad/src/tree_keys.rs apps/delu-pad/src/shortcuts.rs'
filter[key-grid]='app::render_tests::card_keys::table::rule::'

# The monthly families: a source family of the app with the tests that exercise it, on a long timeout
# (a render test builds a whole Workspace). One per month, in this order.
families=(settings drag keys)
typeset -A ffiles ffilter
ffiles[settings]='apps/delu-pad/src/settings.rs apps/delu-pad/src/delu_settings.rs'
ffilter[settings]='settings:: delu_settings:: render_tests::settings'
ffiles[drag]='apps/delu-pad/src/editor/text_drag.rs'
ffilter[drag]='text_drag render_tests::drag'
ffiles[keys]='apps/delu-pad/src/shortcuts.rs apps/delu-pad/src/tree_keys.rs apps/delu-pad/src/held_keys.rs'
ffilter[keys]='shortcuts:: tree_keys:: held_keys:: render_tests::held_keys render_tests::keys_table'

summary() {
  local dir=$1
  local missed=$dir/mutants.out/missed.txt
  echo "--- $(basename "$dir"): survivors (a mutant no test noticed) ---"
  if [ -s "$missed" ]; then cat "$missed"; else echo "none"; fi
}

# turns cargo-mutants' exit code into this script's (see the header)
finish() {
  local code=$1 dir=$2
  summary "$dir"
  case $code in
    0) exit 0 ;;
    2) [ "${MUTANTS_FAIL_ON_SURVIVORS:-0}" = 1 ] && exit 2 || exit 0 ;;
    *) exit "$code" ;;
  esac
}

cmd=${1:-list}
case $cmd in
  list)
    echo "modules: ${(k)pkg}"
    echo "families: $families (auto picks by month)"
    ;;
  diff | module)
    name=${2:?module name (scripts/mutants.sh list)}
    [ -n "${pkg[$name]}" ] || { echo "unknown module $name" >&2; exit 1; }
    dir=$out/$name
    rm -rf "$dir"; mkdir -p "$dir"
    args=(-p "${pkg[$name]}" --output "$dir" $common)
    for f in ${=files[$name]}; do args+=(-f "$f"); done
    # MUTANTS_RE narrows a run to the mutants whose name matches (cargo-mutants --re), e.g. one function
    [ -n "${MUTANTS_RE:-}" ] && args+=(--re "$MUTANTS_RE")
    # (--jobs 1 is the default, and cargo-mutants refuses it with --in-place)
    if [ "${MUTANTS_IN_PLACE:-0}" = 1 ]; then args+=(--in-place --baseline skip); else args+=(--jobs 1); fi
    # test threads of the libtest run (the queue caps a heavy task at six unless the caller sets it)
    [ -n "${MUTANTS_THREADS:-}" ] && export RUST_TEST_THREADS=$MUTANTS_THREADS
    for t in ${=MUTANTS_TEST_PACKAGES:-${testpkgs[$name]:-}}; do args+=(--test-package "$t"); done
    if [ "$cmd" = diff ]; then
      mb=$(git merge-base "$base" HEAD)
      # the new side of the diff must be this tree: committed and uncommitted changes against the merge base
      git diff "$mb" -- ${=files[$name]:-crates/$name} > "$dir/changes.diff"
      if [ ! -s "$dir/changes.diff" ]; then
        echo "$name: no changes against $base, nothing to mutate"
        exit 0
      fi
      args+=(--in-diff "$dir/changes.diff")
    fi
    # the first -- goes to cargo test, the second to the test binary: only this module's own tests
    if [ -n "${filter[$name]}" ]; then
      args+=(-- --bin delu-pad -- ${=filter[$name]})
    fi
    set +e
    cargo mutants "${args[@]}"
    finish $? "$dir"
    ;;
  family)
    name=${2:-auto}
    if [ "$name" = auto ]; then
      name=${families[$(( ($(date +%-m) - 1) % ${#families} + 1 ))]}
    fi
    [ -n "${ffiles[$name]}" ] || { echo "unknown family $name" >&2; exit 1; }
    dir=$out/family-$name
    rm -rf "$dir"; mkdir -p "$dir"
    args=(-p delu-pad --output "$dir" --timeout-multiplier 6 --minimum-test-timeout 600 --jobs 1)
    for f in ${=ffiles[$name]}; do args+=(-f "$f"); done
    args+=(-- --bin delu-pad -- ${=ffilter[$name]})
    set +e
    cargo mutants "${args[@]}"
    finish $? "$dir"
    ;;
  *)
    echo "usage: scripts/mutants.sh diff|module <module> | family <name|auto> | list" >&2
    exit 1
    ;;
esac
