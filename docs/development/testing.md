# Testing

How the tests run, how to run only the ones a change can affect, and where the time of a full run goes.

## Run what a change touches

```sh
cargo xtask test-affected                # the tests your change can affect, through the build queue
cargo xtask test-affected --dry-run      # say what it would run and why, run nothing
cargo xtask test-affected --base main    # the base of the diff (default: the merge-base with main, else origin/main)
cargo xtask test-affected -- --no-fail-fast   # anything after -- goes to cargo nextest run
```

It reads the diff of your working tree against the base (committed, staged, unstaged and untracked files) and
chooses by these rules. Run it with `--dry-run` to see which applied.

1. **Crates.** `cargo metadata` gives every package and its dependencies (normal, dev and build). A changed
   file belongs to the package whose folder holds it. That package and every package that depends on it,
   directly or not, run: `cargo nextest run -p <each>` (the queue takes it like any test run), then
   `cargo test --doc -p <each>` for the ones with a library, because nextest does not run doctests. A change
   under `vendor/` runs what depends on the vendored crate; the vendored crate's own tests are not run.
2. **The whole workspace** runs when the root `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`,
   `clippy.toml`, `.cargo/config.toml` or `.config/nextest.toml` changes.
3. **Files no package owns** (docs, scripts, design files, data) and **Markdown files anywhere** run the
   members whose Rust source names the file in a string literal (the first two path segments, as
   `include_str!` and `join("docs/releases")` write them; the file name for a file at the root or a
   `.md` file). A line in a comment does not count. A file nobody names is listed as ignored. A source that
   builds the path from pieces (`.join("evals").join("data")`) is not seen: write the path whole, or run the
   crate.
4. **delu-pad**, which is one crate of about 340 files, is narrowed further, but only when every changed file
   in it is a `.rs` file under `apps/delu-pad/src/` and nothing else made it affected. The narrowing is a nextest
   filterset of test-name prefixes, `package(=delu-pad) & (test(/^getting_started::/) | …)`, because a test's name
   is its module path (`getting_started::tests::x`, `app::render_tests::getting_started::y`).
   Which modules: the changed ones, then every file that refers to one of them (`crate::a::b`,
   `use crate::{…}`, `super::`, a child module named bare), and the files that refer to those, and so on.
   For each module it runs the tests written in its own file: the prefix, less the modules that have files of
   their own below it (`test(/^app::render_tests::/) & not test(/^app::render_tests::(ai|cards|…)::/)`).
   A test module (a path segment `tests` or ending `_tests`, such as `app::render_tests`) is selected when it
   refers to an affected module, but not followed out of: what refers to a test helper is another test.
   It runs the whole crate instead when it is unsure: the changed file is `main.rs`, the Workspace
   (`app.rs`, `app/` outside `app/render_tests/`), a module used by 20 or more files (the theme, settings,
   design tokens, the motion clock, `delu_shell`), or the chain reaches more than 60 files. For a change to
   `getting_started.rs` it runs `getting_started`'s own tests and `app::render_tests::getting_started`
   (about 95 of 2966 tests); for `transfer.rs`, `transfer` and `import_sources`.
5. A change in any crate under `crates/` that delu-pad depends on runs the whole of delu-pad.

**What it does not prove.** Inside delu-pad the narrowing reads the source text, not the call graph. It does
not follow a reference into `app.rs`, which wires every module together, nor out of a test helper such as
`app/render_tests.rs`: a render test that draws the whole Workspace without naming the changed module is
not selected. The output says so (`NOTE app.rs wires every module together and is not followed`). That is
the deliberate bet, and it is why the full run stays the
owner's, on main (`cargo nextest run -p delu-pad`, then `scripts/ci-local.sh --post-gate`). When you are not
sure, run `cargo nextest run -p delu-pad` yourself; it no longer takes 20 minutes.

Sources: cargo metadata ([cargo book](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html)); nextest
filtersets ([nexte.st](https://nexte.st/docs/filtersets/)), `test(/regex/)` and `package(=name)`;
`--no-tests=pass` for a selection that holds no test; test impact analysis as Fowler describes it
([The Rise of Test Impact Analysis](https://martinfowler.com/articles/rise-test-impact-analysis.html)).

## The runners

- `cargo nextest run -p <crate> [filter]` is the day-to-day runner: a time per test
  (`target/nextest/default/junit.xml`), the slow flag at 20 s, `retries = 0`. Profile and notes in
  `.config/nextest.toml`; queue and lanes in [build-queue.md](build-queue.md).
- `cargo test` is still the runner of the gate and CI, and the only one that runs doctests.
- A full run of the app: `cargo nextest run -p delu-pad`. The queue gives it the heavy lane, six test threads
  (`NEXTEST_TEST_THREADS`).

## Time in a test

`crate::clock` (`apps/delu-pad/src/clock.rs`) is the one clock the app's logic reads: `now`, `since` and
`unix_ms`. In a test it is GPUI's own test clock (`crate::test_state::fresh` binds it), so:

- **Time stands still** until the test moves it: `crate::clock::advance(d)` (which also fires the executor's
  timers) or `cx.executor().advance_clock(d)`, the same thing. A test never sleeps for time to pass.
- **A frame is 16 ms.** The `draw`, `plain_frame` and `frame` helpers of `render_tests.rs` advance the clock by one
  display refresh (`FRAME`), so a loop that draws until something settles sees time go by on any machine.
  A test that needs the time of each frame itself uses `frame_at_once` and `advance`.
- **A window is read from the same clock.** A test that checks a window (the double-press window of New note,
  a hold, a 5 s retry) works out how far the clock has moved since the start (`clock::since`), not how many
  draws it made.
- `motion::freeze` still pins the age of what begins after it (a screenshot lands on an exact frame, and the
  quick web builds use it); it sits on this clock. `clock::set_unix_ms` sets the calendar reading for a test
  that stamps data at a known moment.
- What stays on the system clock, on purpose, is code that measures real work or waits on the OS (frame
  timings, benches, the perf probes, a print job, a file lock). A unit test (`clock::tests::
  logic_reads_the_app_clock_not_the_system_clock`) lists those files with a reason and fails on a direct
  `Instant::now`, `SystemTime::now` or `.elapsed()` anywhere else. What a sleep is still right for: letting a
  real thread run (the Graph's layout thread, a local loopback server).
- Not on it yet: `delu_doc::time` (the calendar day for reminders and countdowns, in the document engine),
  and the sign-in token expiry in `delu_reader/chatgpt.rs`. Both read the wall clock.

## Where the time went, and what changed

Measured on this Mac (18 cores, shared with other worktrees' builds: the load average was 4 to 28 during
the runs, so the figures carry that noise). `cargo nextest run -p delu-pad`, 2966 tests, heavy lane, six
test threads. See the table at the end for the before and after.

- **Two thirds of the CPU is the key grids.** `app::render_tests::card_keys` (261 tests) took 2626 of the
  4042 test-seconds. Each draws whole Workspaces for every place and every key. The audit's proposals 1 and 2
  (more shards, fewer cells) are done or wait for a mutation run; what was left was a limit on how many
  ran at once, and the cost of each.
- **A limit of four at a time** (`key-grids`, in `.config/nextest.toml`) held the grids to a third of the
  six threads the queue allows. It was put there for fear that many grids at once draw slower than the
  500 ms animation guard of `keys_rule.rs`. The grids passed without it, in a full run on a machine
  with other builds going, so the group is gone. The note in `.config/nextest.toml` says how to bring it
  back if one ever fails only under load.
- **The app's test binary at opt-level 0.** The dependencies (GPUI above all) were already at 3, but the app's
  own view code was not, and the render tests are that code. `[profile.test.package.delu-pad]`
  `opt-level = 1` took the heavy tests 1.5 to 2 times less CPU (24.5 s to 12.2 s for the slowest grid
  test, one process, user time). Level 2 gained nothing more. An incremental rebuild after an edit took the
  same 14 to 19 s at levels 0 and 1, because the link of the 218 MB test binary dominates.
- **The wall clock in a test (audit proposal 5, done).** Logic used to read `Instant::now` in about 150
  places, so a test that checked a hold, a fade, a toast or an autoscroll had to outwait real time (110
  sleeps) or pin one animation at a time (`freeze`, `hold_frame_clock`, `held_clock`), and a loaded machine
  could still decide the result. The app now reads one clock, `crate::clock`: the system clock in a build,
  GPUI's test clock in a test, the one `cx.executor().advance_clock` moves and `executor.timer` waits on
  (Zed's pattern: `BackgroundExecutor::now`, `TestClock`). See "Time in a test" below.
- **What is left.** The median test takes 0.27 s; 101 take over 5 s (124 before the one clock; 39 after the mutation cut). The key grids are no longer among
  them: audit proposals 2 and 10 are done (below). The audit's proposal 11 (the key
  rule as one pure function, `holder(state)`) was **not feasible as worded**: who gets the next key is
  GPUI's own focus (a `FocusHandle` and its `KeyContext`, as in Zed), moved from about 150
  `window.focus` call sites in some 40 files, and the shared rules (a press keeps the keys, a layer
  returns them, a menu borrows and gives back) already have one owner, `design/focus.rs`. No place
  asks a holder function, so there is nothing to replace with one short of writing our own focus state
  machine over the whole window, which would risk typing everywhere and depart from Zed. The grids
  are large because the test multiplies that one rule by 17 places, so the cure is a smaller grid:
  the menus cells run once per focus handle (the title, a table cell and a code block are the
  editor's one handle, the body stands for them; an older comment is the new comment's field), and
  every place keeps its own presses, keys and world events. Then a mutation run
  cut the rule grid to what fails a mutant ([key-grid-mutation.md](key-grid-mutation.md)). The queue's six test threads for a full run are a policy of the queue,
  not of the tests; a higher cap is the one lever left that needs no change to a test.
- **One build per half.** `cargo nextest run --workspace` builds delu-pad together with the other crates, and
  delu-pad's dev-dependencies switch on features in them: delu-doc's `test-state-root` (a test's data folder
  is a fresh temp dir, not `.../delu-pad`) and GPUI's serde_json `preserve_order` (JSON keys keep their
  order). Thirteen tests in delu-doc, delu-cli, delu-evals and delu-llm fail in that one build and pass in
  their own (CI runs `cargo test --workspace --exclude delu-pad` and `cargo test -p delu-pad` apart for
  this reason). So the whole workspace is two runs, and `cargo xtask test-affected` makes two when delu-pad
  and other crates are both affected.

| Run | Wall time | Test CPU (sum of per-test times) |
| --- | --- | --- |
| before: opt-level 0, grids four at a time | 1348 s | 4042 s |
| after, same three threads: opt-level 1, grids free | 505 s | 1514 s |
| after, queue's heavy lane (six threads), what a plain run gets | 394 s | 2347 s |
| a plain run before the one clock (3002 tests, a busier machine than the row above) | 551 s | 3282 s |
| a plain run with the one clock (3006 tests, same machine and lane) | 422 s | 2518 s |

Notes on the table. The before run and the first after run were taken with `--status-level slow`, which the
queue then took for a name filter and gave the light lane's three test threads; that is fixed, which is why
the last row has six. The test CPU of the last row is higher than the one above it because six tests at a time
on a shared machine slow each other, not because the tests got heavier. The whole workspace on the new setup
(`cargo nextest run --workspace --exclude delu-pad` 495 s, 2984 tests, 0 failed; then
`cargo nextest run -p delu-pad` 394 s, 2966 tests, 0 failed; doctests of the other crates pass in under
20 s) is 889 s of tests, a little under 15 minutes against the old 20, and builds come on top the first time.
The machine was shared with other worktrees (load average 5 to 14 during these runs).

### The key rule grid, before and after the menus cut

`cargo nextest run -p delu-pad -E 'test(/card_keys::table::rule::/)'` (the keys_rule.rs grids), heavy lane, six
threads, on a shared machine (so the seconds carry load noise: the sum of per-test times is the steadier figure,
and the four removed modules took 282 s of the first run).

| Run | Tests | Wall time | Test CPU (sum of per-test times) |
| --- | --- | --- | --- |
| before | 119 | 526 s | 1569 s |
| after: no menus cells for the title, a table cell, a code block, an older comment | 107 | 404 s | 1161 s |

A full `cargo nextest run -p delu-pad` after the cut: 2990 passed, 654.7 s wall (the machine was busy with other
worktrees' builds; the 394 s of the table above was a quieter hour).

### The key rule grid, after the mutation cut

The same filter, `cargo nextest run -p delu-pad -E 'test(/card_keys::table::rule::/)'`, the same machine, in the hour
after (load 6 to 240, so the wall times carry noise; the sum of the test times is the steadier figure).

| Run | Tests | Wall time | Test CPU (sum of per-test times) |
| --- | --- | --- | --- |
| before (the grid after the menus cut) | 107 | 329 s | 1233 s |
| after: entered and probed in 17 places, 2 presses, 2 menus | 19 | 6.8 s | 21 s |

A full `cargo nextest run -p delu-pad` before: 2994 tests, 403.7 s (test CPU 2402 s). After: 2906 tests, 272.9 s (test
CPU 1619 s; 101 tests over 5 s became 39). The kept cells fail the same 24 mutants of 52 as the whole grid did, and
the 21 it misses are listed in [key-grid-mutation.md](key-grid-mutation.md).
