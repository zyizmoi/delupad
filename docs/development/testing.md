# Testing

How the tests run and how to run only the ones a change can affect.

## Where a test goes

Each thing is tested once, in the first of these that can catch it:

1. **GPUI's own tests** (`#[gpui::test]` and plain Rust tests): everything that does not need a browser or a device.
2. **Playwright** (`tests/e2e`): only what a real browser adds.
3. **Appium**: only what a real device adds.

**The fit check** (`apps/delu-pad/src/app/render_tests/fit.rs`) is how layout is tested: every screen, sheet, menu, dialog and toast at 320, 360, 390, 820 and 1360 px, in normal and large text, with the bundled fonts, held to rules (nothing cut off, no label or word cut, no overlap, touch targets of 44 px, buttons clear of the keyboard). A new screen or menu gets a scene in `fit/scenes.rs`; a popover or dialog without one fails a test. A fault let pass is listed with its reason in `fit/known.rs`.

## What a test checks

- Test the result a person gets (the whole text, the bytes on disk, what is on screen), not a flag, a count that happens to change or a duration.
- Break the line you fixed and see the test fail. A test that cannot fail is worth nothing.
- A commit that loosens a check says which behaviour changed.
- No time budgets in normal tests: count the work instead. A bound in whole seconds that stops a hang is fine.

`cargo xtask guard test-checks` fails on a test with no assertion and on a time budget.

## Run what a change touches

```sh
cargo xtask test-affected                # the tests your change can affect
cargo xtask test-affected --dry-run      # say what it would run and why, run nothing
cargo xtask test-affected --base main    # the base of the diff (default: the merge-base with main)
cargo xtask test-affected -- --no-fail-fast   # anything after -- goes to cargo nextest run
```

It reads the diff of the working tree against the base (committed, staged, unstaged and untracked files) and chooses by these rules. `--dry-run` shows which applied.

1. **Crates.** `cargo metadata` gives every package and its dependencies (normal, dev and build). A changed file belongs to the package whose folder holds it. That package and every package that depends on it, directly or not, run `cargo nextest run -p <each>`, then `cargo test --doc -p <each>` for the ones with a library, because nextest does not run doctests. A change under `vendor/` runs what depends on the vendored crate.
2. **The whole workspace** runs when the root `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `clippy.toml`, `.cargo/config.toml` or `.config/nextest.toml` changes.
3. **Files no package owns** (docs, scripts, design files, data) and Markdown files anywhere run the members whose Rust source names the file in a string literal. A comment does not count, and a path built from pieces (`.join("evals").join("data")`) is not seen, so write the path whole or run the crate. A file nobody names is listed as ignored.
4. **delu-pad** is one very large crate, so when every changed file in it is a `.rs` file under `apps/delu-pad/src/` the run is narrowed to a nextest filterset of test-name prefixes (a test's name is its module path). The modules are the changed ones, then every file that refers to one of them, and so on transitively. For each module the run covers the tests written in its own file. It runs the whole crate instead when it is unsure: `main.rs`, the Workspace (`app.rs`), or a module used by many files (the theme, settings, design tokens, the clock, the shell).
5. A change in a crate under `crates/` that delu-pad depends on runs the whole of delu-pad.

**What it does not prove.** Inside delu-pad the narrowing reads source text, not the call graph. It does not follow a reference into `app.rs`, which wires every module together, nor out of a test helper, so a render test that draws the whole Workspace without naming the changed module may not be selected. The output says so. That is a deliberate bet, which is why the full run (`cargo nextest run -p delu-pad`, then `scripts/ci-local.sh --post-gate`) stays with the maintainer on main. When unsure, run `cargo nextest run -p delu-pad` yourself.

## The runners

- `cargo nextest run -p <crate> [filter]` is the day-to-day runner. It reports a time per test (`target/nextest/default/junit.xml`), flags a test over 20 s and retries nothing. The `ci` profile (`-P ci`) also kills a test stuck over 5 minutes. The profiles and notes are in `.config/nextest.toml`.
- `cargo test` runs doctests, which nextest does not. The gate runs nextest for tests and `cargo test --doc` for doctests.
- The app's test binary is built at `opt-level = 1` (`[profile.test.package.delu-pad]` in the root `Cargo.toml`): the render tests are the app's own view code, and level 1 halves their CPU against level 0.
- **Two runs for the whole workspace.** delu-pad's dev-dependencies switch on features in other crates (delu-doc's `test-state-root`, GPUI's serde_json `preserve_order`), and a few tests in delu-doc, delu-cli, delu-evals and delu-llm fail in a single combined build. So run `cargo nextest run --workspace --exclude delu-pad` and `cargo nextest run -p delu-pad` apart, as CI does. `cargo xtask test-affected` makes two runs when delu-pad and other crates are both affected.
- **Test folders remove themselves.** A test takes its folder from `delu_doc::test_dir::test_dir("delu-…")` (delu-doc's `test-dir` feature, dev-dependencies only; a crate without delu-doc uses `tempfile::tempdir()`). The folder goes when the test's thread ends, after a failed test too, so it outlives whatever still writes as an app quits; only a killed process leaves it. `cargo xtask guard temp-dirs` fails on a temp folder made another way.
- **No drive flush in library tests.** Every durable write of delu-doc ends in a flush to the drive (`F_FULLFSYNC` on a Mac), the slowest thing a test does: the drive manages about 350 of them a second whatever the number of tests. The dev-dependencies of delu-doc, delu-cli and delu-pad switch on delu-doc's `test-no-flush` feature, which counts each flush (`delu_doc::flush::calls`) but does not send it. The write, the rename and the order of the calls are as in production, and a test pins the order. A test that must reach the drive takes `delu_doc::flush::real()` (one per write path: `store::tests::the_real_flush_reaches_the_drive_on_every_write_path`; the benches take it too). `cargo xtask guard no-test-flush` proves no app graph carries the feature.
- A stuck test gets a timeout and its log. Never attach a debugger or a profiler to a test process.
- Tests and CI never make live AI calls. They use `MockLlm` behind delu-ai's test-only `mock` feature, cassette replay, or fake upstreams on loopback.

## Whole flows in a browser

`tests/e2e` drives the web build in a real Chromium with real mouse, touch and key events: notes and their files, comments, consent and provider errors, settings, two tabs, and the phone layout by touch. Every flow also fails on a page error, a panic or a console error, and on any note it did not mean to change (CONSTITUTION Article 7). It builds nothing and is not in CI:

```sh
FAST=1 platforms/web/build.sh target/e2e-web
tests/e2e/run.sh target/e2e-web
```

Setup, what each flow covers and the rules for writing one are in [tests/e2e/README.md](../../tests/e2e/README.md). Put here only what a Rust test cannot prove: the browser's input, clipboard and storage, and several parts working together.

## Time in a test

`crate::clock` (`apps/delu-pad/src/clock.rs`) is the one clock the app's logic reads: `now`, `since` and `unix_ms`. In a build it is the system clock. In a test it is GPUI's test clock (`crate::test_state::fresh` binds it), so:

- **Time stands still** until the test moves it with `crate::clock::advance(d)` (which also fires the executor's timers) or `cx.executor().advance_clock(d)`. A test never sleeps for time to pass.
- **A frame is 16 ms.** The `draw`, `plain_frame` and `frame` helpers of `render_tests.rs` advance the clock by one display refresh, so a loop that draws until something settles sees time pass on any machine. A test that needs each frame's time uses `frame_at_once` and `advance`.
- **A window is read from the same clock.** A test of a hold, a double-press window or a retry works out how far the clock has moved (`clock::since`), not how many draws it made.
- `motion::freeze` pins the age of what begins after it, so a screenshot lands on an exact frame. `clock::set_unix_ms` sets the calendar reading for a test that stamps data at a known moment.
- What stays on the system clock, on purpose, is code that measures real work or waits on the OS (frame timings, benches, perf probes, a print job, a file lock). A unit test (`clock::tests::logic_reads_the_app_clock_not_the_system_clock`) lists those files with a reason and fails on a direct `Instant::now`, `SystemTime::now` or `.elapsed()` anywhere else. A real sleep is still right for letting a real thread run, such as the Graph's layout thread or a loopback server.
- Not on it yet: `delu_doc::time` (the calendar day for reminders and countdowns) and the sign-in token expiry in `delu_reader/chatgpt.rs`. Both read the wall clock.

## Fuzzing and the key grids

- `crates/delu-doc/src/editor/fuzz_tests.rs` applies random edits and checks the document's invariants after each. More seeds: `FDL_FUZZ_SEEDS=2000 cargo test --release random_edits`.
- `app::render_tests::card_keys` draws whole Workspaces for each place and key, and is the heaviest part of a full run. The key rule has one owner, `design/focus.rs`, and the grids multiply that one rule across places, so keep a new grid to the cells that fail a mutant. If a grid ever fails only when the machine is loaded, the commented `key-grids` test group in `.config/nextest.toml` limits how many run at once.
