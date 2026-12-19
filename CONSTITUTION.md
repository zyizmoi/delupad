# Delupad constitution

The non-negotiable engineering principles of Delupad. Last amended 16 Dec 2026. Machine-readable budgets for the gates: [cicd/budgets.json](cicd/budgets.json). Change both together.

## Preamble

Delupad is a fun, whimsical writing app that stays open all day on laptops, phones and in a browser tab. Five things make that possible. They are core values:

1. **Memory footprint**
2. **Power consumption efficiency**
3. **Token efficiency**
4. **Latency and UI smoothness**
5. **Privacy and security**

Useful, fun features come first: they outweigh small costs in battery life and memory. The first four values shape how a feature is built, not whether it ships. The fifth is not traded for features: a feature that needs the user's words to leave the device, or a new host, says so and waits for the user to turn it on (Article 6). Be conscious of every cost and pick the lean implementation, and never be egregious: no work at rest, no unbounded growth, no waste for its own sake.

A change that trips a budget or guardrail needs a short written note in its commit or PR: what it buys, what it costs, and what was tried instead. A large regression needs the maintainer's sign-off as well. That means a budget blown by a wide margin, idle CPU above zero, or memory that grows without bound. "We will fix it later" is not a justification.

This document sits above CLAUDE.md, AGENTS.md and the other docs on these five topics. [docs/spec/BRIEF.md](docs/spec/BRIEF.md) §7 holds the product budget table. Where the two differ, the stricter number applies until the maintainer resolves it.

## How to read the budgets

Each budget has a status.

- **stated**: written in the repo as a target (BRIEF or a spec). Binding.
- **measured**: the repo records a real number. The number is the current baseline. Do not regress it.
- **proposed**: no number exists yet. The figure here is a starting point. It becomes binding when the maintainer accepts it and a measurement exists. Until then, record the number in the PR.

Size budgets (web folder, first load, wasm) are guardrails, set about 15 % above the measured size. They catch dramatic or accidental growth (a new heavy dependency, a feature leaking into wasm, a duplicate crate version), not small, justified additions. Do not shave bytes to stay under them; do investigate when one trips.

Budgets are checked on the reference setup of each measurement script (an M-series Mac for desktop, the Orca browser for web, the emulator for Android). A run on other hardware is a data point, not a verdict.

---

## Article 1. Memory footprint

**Why it matters.** The app stays open for days next to a browser and a mail client. Phones kill background apps that hold too much. A browser tab that grows gets discarded. Obsidian at 318 MB to 2 GB and more is the thing we are the alternative to. Disk and download size belong here too: the web build is a download before it is an editor.

**Budgets.**

| Metric | Budget | Status | Source or baseline |
|---|---|---|---|
| Idle memory, 5k notes, one window | < 150 MB | stated | BRIEF §3.1 and §7. The fork measured 148.9 MB with 2,001 notes (physical footprint, `docs/architecture/fork-history.md`): at the limit, no headroom |
| Memory, 50k notes | < 300 MB | stated | BRIEF §7. Graph at 20k notes: petgraph +32 MB native, +22.6 MB wasm; relate +440 MB, rejected for this reason |
| Vector table, 50k chunks | about 13 MB | stated | BRIEF §3 stack table, flat int8 table |
| Web download (folder and first load) | <= 35 MB (guardrail) | measured | BRIEF §7 said under 30 MB; the maintainer relaxed it on 4 Dec 2026 to a guardrail against dramatic growth. Measured 4 Dec 2026: 30.7 MB folder, 28.3 MB first load. Gate: `size-gate-web` in `cicd/nightly.yaml` and `size-gate` in `cicd/release-web.yaml` (`scripts/size-gate.py web`) fail the build over the budget |
| Web wasm | <= 30 MB (guardrail; 26.2 MB measured) | measured | 26,177,032 bytes after `wasm-opt -Oz` on 4 Dec 2026 (was 24.1 MB in `docs/architecture/APP.md`; the graph runtime, phone shell, versioning and logo added about 2 MB, with no single accidental cause). Same gate |
| Compressed web download | 9 to 16 MB | stated | BRIEF §3.3. Measured 9.3 MB brotli for the folder. Same gate checks the 16 MB ceiling |
| Desktop installer (.dmg) | < 30 MB | proposed | Same ceiling as web; Quiet ships 18 MB. Not measured on this tree yet (needs the dist build). Gate: `size-gate-macos` in `cicd/release-native.yaml` (`scripts/size-gate.py macos`), on the .dmg |
| macOS .app folder | no number yet | proposed | The same gate prints it. Set a budget in `cicd/budgets.json` (`macos.app`) from the first measurement; it holds the `delu` command line tool too |
| Release binary (plain executable) | <= 75 MB (guardrail; 65.8 MB measured) | measured | 65,806,832 bytes, 10 Dec 2026 (`cargo build --release -p delu-pad --bin delu-pad`). Gate: `perf-sizes` in `cicd/ci.yaml` (`scripts/size-gate.py binary`, budget `macos.binary`) |
| Android APK | < 60 MB | measured | 4 Dec 2026, arm64-v8a: debug variant 74.9 MB (`libdelu_pad.so` 71.2 MB stored); release variant 23.5 MB (`VARIANT=release scripts/android-build.sh`: opt-level s, fat LTO, symbols stripped, library deflated; the .so is 45.7 MB, so about 52 MB if stored, still under). The 110 MB in older notes predates this tree. Gate: `size-gate-apk` in `cicd/release-native.yaml` |
| Idle memory on Android, one note open | < 200 MB | proposed | Not measured yet |
| Memory growth, open and close a note with images, three cycles | within +10 % of the first cycle | proposed | The `docs/architecture/MEMORY.md` experiments took Home from 1,160 MB to 207 MB; keep it there. Manual: `tools/perf/mem_probe.py`; not in the perf DAG |
| Embedding model in memory | 0 MB unless "Search by meaning" is on | stated | BRIEF §7; `LazyEmbedder` drops on switch-off. The model file is about 30 MB and is downloaded once, never bundled |
| AI client footprint | no JS engine in the app process; the rig-core client adds at most about 11 MB peak RSS at first AI use | measured | `delu-llm` runs on rig-core (pinned) and replaced the QuickJS path. The harness spike measured QuickJS at +29.5 MB peak RSS and a 56 ms start, rig at +10.8 MB (`docs/research/research-harness-spike.md`). QuickJS now lives only in the `delu` command line tool (`apps/delu-cli`, native), a separate process. Build the client on first AI use |

**How to measure.**

- Desktop idle footprint: `cicd/ci.yaml` (`perf-idle`/`perf-report` steps, every run: `tools/perf/idle_probe.py` on scratch libraries of 2,000 and 15,000 notes, macOS physical footprint) and `cicd/perf.yaml`, which adds the bench scenes and a diff against the previous run. Run the latter on an idle Mac.
- Sizes: `scripts/size-gate.py` fails the build over a size budget. Main CI: the release binary and the FAST (no wasm-opt) wasm (`perf-sizes`). Web release: `size-gate` in `cicd/release-web.yaml` (after the `size-report` table) before every web deploy, and `size-gate-web` in `cicd/nightly.yaml` on the nightly release web build. The nightly DAG has not run under Dagu yet (no run in its history as of 12 Dec 2026), so until it does the release-web gate is the one that has held the budget. Android and macOS: `size-gate-apk` and `size-gate-macos` in `cicd/release-native.yaml`, on demand.
- Binary and RSS cost of a dependency: build it in a probe and compare, as the harness spike (`docs/research/research-harness-spike.md`) and the graph spike (`docs/research/research-graph-engine-spike.md`) did. Manual.
- Graph memory: `cargo bench -p delu-graph` (benches `budgets` and `incremental`); the perf DAG runs it and records the result.

**Rules.**

- Do: bound every cache. Give it a maximum size or count and an eviction rule, and write the bound next to the code.
- Do: load lazily. Embeddings, the graph, the AI client, fonts and covers load on first use, not at start.
- Do: store vectors flat and quantised. Reuse buffers. Borrow instead of cloning.
- Do: drop derived data (vectors, graph, layout) when its feature is turned off.
- Do: decode images at the size shown, and cache the decode by display size.
- Do: keep the web wasm under the download budget. Check size with `opt-level = "z"` and wasm-opt before adding a crate.
- Don't: hold two copies of a note's text when one will do.
- Don't: add a dependency without its cost. State its binary and wasm delta in the PR. Default features off. Pin to a major version.
- Don't: keep an unbounded history, log or event queue in memory. Cap it, or write it to disk.
- Don't: bundle assets the web build can fetch on demand, or fonts with glyphs we do not use.

---

## Article 2. Power consumption efficiency

**Why it matters.** An always-open app that wakes the CPU drains a laptop on a train and a phone in a pocket. A writing app has nothing to do while the user thinks. The right idle state is a sleeping process. BRIEF rule 4 already says it: nothing runs when nothing changes.

**Budgets.**

| Metric | Budget | Status | Source or baseline |
|---|---|---|---|
| Idle CPU after 30 s, note open | 0 % (no redraw loop); the gate allows 0.3 % at 2,000 notes | stated, measured | BRIEF §3.1 and §7. The fork measured 0.1 to 0.3 % on short and 2,001-note libraries (`fork-history.md`): close, not zero. Gate: `perf-idle`/`perf-report` in `cicd/ci.yaml` and `idle`/`report` in `cicd/perf.yaml` (`idle.cpu_pct.2k`) |
| Idle CPU, 15k-note library, one window | < 0.5 % over 60 s | proposed | Fork measured elevated multi-window CPU (up to 20 % in some runs, unexplained): investigate before shipping. Gate: `cicd/ci.yaml` and `cicd/perf.yaml` (`idle.cpu_pct.15k`) |
| Idle CPU, window hidden or minimised | < 0.1 % | proposed | Fork measured 0.1 to 0.2 % (0.20 % on 2,001 notes hidden, so this was over at measurement; 0.036 % measured 10 Dec 2026, 0.021 % in main CI on 11 Dec 2026, `cicd/budgets.json`). Gate: `cicd/ci.yaml` and `cicd/perf.yaml` (`idle.cpu_pct.hidden`) |
| Timers and wake-ups while idle | 0 recurring | proposed | The reader schedules one wake-up at `ReaderSession::next_wake` (`delu_reader/glue.rs`). The library, `folders.json` and the theme files are OS file events (`delu_native::PathWatcher`, `notify`, debounced; one watcher per window, `apps/delu-pad/src/fs_watch.rs`), one wake per batch; the picture sweep sleeps while no decoded picture is in memory; the reminder panel's 30 s tick runs only while the panel is open. Still recurring from the code: the reader's 60 s recheck while a gate holds it (`HELD_RECHECK`); the caret blink, 500 ms, while the editor is focused (ten blinks after a key, then it settles); a countdown's tick, about once a second, while a countdown is in view (`apps/delu-pad/src/editor/countdown.rs`); the library watcher's fallback poll of the folder shapes, every 2 s at first, while a top-level folder is missing or the watcher cannot start (`apps/delu-pad/src/app.rs`; on a platform without unix stamps each poll walks the tree). On macOS one `notify` watcher costs about 2 wake-ups a second while calm (`RUNLOOP_STOP_RECHECK_SECONDS` = 0.5 s in notify's FSEvents backend); inotify and the Windows backends block. Measured 6 Dec 2026: Android 0.1 wake-ups/s and 0.0 % CPU at idle (from 15.7/s and 0.33 %), macOS 2.3/s and 0.033 % (from 7.3/s and 0.133 %). Method: `docs/architecture/PERFORMANCE.md` |
| Idle probe settle time, before each measured window | 2k ≤ 75 s, 15k ≤ 150 s (30 s minimum warm-up included; probe fails outright past 180 s) | proposed | The idle probe (`tools/perf/idle_probe.py`) waits until CPU stays under 0.5% for 5 consecutive 1 s samples before measuring a window, and records the wait as `idle.settle_seconds.2k`/`.15k` in `cicd/budgets.json`. Exists because a fixed 30 s warm-up leaked the tail of the initial 15,000-note build into the first hidden samples on 10 Dec 2026 (48.9%, 10.2%, then about 0.02% at load average 35-40; `idle.cpu_pct.hidden` read 3.99% against 0.1), so slow settling now fails as its own metric instead of inside the CPU window. Footprint and wake-ups are measured only after settling, comparable with the settled tail of earlier runs. |
| Battery drain, 30 min idle with a note open | recorded, then proposed: no worse than a minimised GPUI window plus 1 % | stated / proposed | BRIEF §3.1 marks it "Recorded". No number exists |
| AI calls while idle | 0 | stated | BRIEF §7 |
| Automatic AI runs on battery or in low-power mode | off by default | stated | BRIEF §5.2 gates |
| Graph layout while at rest | 0 % CPU, no frame requests | stated | idea-visualisation spec §9 |
| Graph layout on battery | none unless "Tidy", capped at 3 s | stated | same |
| Re-index after an external edit | only files whose hash changed | stated | BRIEF §7 |

**How to measure.**

- Idle CPU and hidden-window CPU: `tools/perf/idle_probe.py` (macOS only), run by `cicd/ci.yaml` (`perf-idle`/`perf-report`, every run) and `cicd/perf.yaml` (nightly/on demand, which also writes `perf-results/<run>/report.json` plus a diff against the last run). There is no hosted Mac runner; the gate is the local DAG.
- Wake-ups: scripted in the idle probe (rusage package-idle + interrupt wake-ups over the same samples; budget `idle.wakeups_per_s` in `cicd/budgets.json`, 5/s guardrail over a 2.42/s measurement on 10 Dec 2026). `sample` or Instruments (Energy Log, Timer Profiler) remain the manual deep dive.
- Polling cost: the `add_folder_bench` example, as in `fork-history.md`. Manual.
- Battery drain: 30 min idle with a note open, reading the system's battery or `pmset` data. Not yet recorded. Web and Android: not yet measured.
- Reader gates: unit tests in `crates/delu-reader` and `delu-ai` cover focus, power, the 90 s gap, and the hourly and daily caps. They run in CI.

**Rules.**

- Do: work from events. A keystroke, a file event, a user action or a network reply starts work. A clock does not.
- Do: schedule one wake-up at the exact time something is due, and nothing between. This is how the reader works (`ReaderSession::next_wake`).
- Do: request a frame only while something is changing: during a 160 ms fade, a drag, a pan, a hot layout. Stop when it settles.
- Do: debounce file watching and batch writes. Git sync commits after 2 minutes idle and on quit, and never on a timer while nothing changed.
- Do: honour the battery gates on every automatic background task: window focused, not on battery (user can change it), not in low-power mode.
- Do: slice long work with a budget (`step(budget)`) so it can yield and stop.
- Don't: add a polling loop, a heartbeat, a spinner that loops, a blinking element beyond the caret, or any idle animation.
- Don't: run background indexing loops. Index on change.
- Don't: use blur, gradients or looping animation. They cost GPU power on every frame (BRIEF §6, "cheap to draw").
- Don't: keep a connection open "just in case". A keep-alive ping to a model provider is off by default (see Article 3).
- Don't: ship a feature whose idle cost was not measured.

---

## Article 3. Token efficiency

**Why it matters.** The user pays for every token with their own key, or spends a subscription allowance. A second reader that costs dollars a day will be switched off. Tokens also cost time: fewer input tokens and a cache hit mean a faster margin note. Cost is a product feature, shown to the user in the budget meter.

**Budgets.**

| Metric | Budget | Status | Source or baseline |
|---|---|---|---|
| AI calls while idle | 0 | stated | BRIEF §7 |
| Cost per automatic run, Haiku 5.5 | about $0.001 | stated | BRIEF §5.6, at 6.5k input and 700 output tokens |
| Cost per automatic run, Sonnet 5.5 | about $0.01 cached, $0.02 uncached | stated | BRIEF §5.6 |
| Cost per day at 50 runs | about $0.05 Haiku, $0.50 to $1 Sonnet | stated | BRIEF §5.6. Holds only with caching working and no thinking tokens |
| Daily dollar cap | on by default | stated | BRIEF §5.2 |
| Automatic runs | 12 per hour, 90 s apart | stated | BRIEF §5.2 |
| Relation checks | 6 per hour, inside the shared daily cap | stated | BRIEF §10 |
| Output cap per run | 1,000 visible tokens plus an effort-dependent thinking allowance (none 0, low 1,024, high 6,144, xhigh 8,192) | stated | Maintainer, 4 Dec 2026. Replaces "800 to 1,000 tokens, thinking off" (`research-tokens-evals.md` A3.9). Max 3 annotations per run. Light tier (deepseek low): output median 271, p95 406 (measured 4 Dec 2026) |
| Thinking effort | the lowest effort that passes the evals for each task; none for Decision; a tier change needs an eval run | stated | Maintainer, 4 Dec 2026 (`docs/plans/ai-quality-latency.md` 2.1) |
| Truncated replies | at most 1 % of calls | measured | Maintainer, 4 Dec 2026. 0 of 55 for deepseek low and 0 of 55 for hy4 high at 6,144 headroom after the quality pass (5 of 90 at 4,096) |
| Cost per automatic read, median and p95 | median at most $0.0006, p95 at most $0.0012 | measured | Maintainer, 4 Dec 2026. deepseek low $0.00028 / $0.00052 (before the prompt change; the new prefix is uncached in that run), hy4 high $0.00049 / $0.00105 |
| Cost per Check me (one note, at most 8 paragraphs) | at most $0.005 | measured | Maintainer, 4 Dec 2026. $0.0033 to $0.0035 at xhigh (5,075 to 5,645 output tokens) |
| Output tokens per Check me | at most 6,000 | measured | Maintainer, 4 Dec 2026. 5,075 to 5,645 at xhigh; the whole-note eval (`docs/plans/ai-quality-latency.md` 1.3) picks the effort |
| Automatic cards: precision on the eval set | at least 85 % (a target) | measured | Maintainer, 4 Dec 2026. 82.6 % today (deepseek low, all 90, `docs/architecture/ai-tiers.md` section 7), 84.4 % dev, 78.6 % held_out: 2 to 6 points short |
| Hard-negative false alarms | at most 20 % of hard-negative paragraphs | measured | Maintainer, 4 Dec 2026. 16.7 % today (22.2 % dev, 0 % held_out) |
| Paragraphs per run | at most 8 | stated | `MAX_BLOCKS_PER_RUN` in `delu-ai` |
| Context sent per run | the whole note, one `<p>` per block, plus at most 5 earlier-note blocks of 800 chars and at most 8 blocks under review; no token cap in the code | stated | `ReaderSession::prepare` (`crates/delu-reader/src/session.rs:692-699`) puts every block of the note into `PromptInput.note`, and `build_prompt` (`crates/delu-ai/src/prompt.rs:262-280`) writes them all as `<p id>` parts in the cached prefix. `MAX_EARLIER` and `MAX_CHARS` (`crates/delu-reader/src/retrieve.rs:12-18`) bound earlier notes; `MAX_BLOCKS_PER_RUN` (`crates/delu-ai/src/engine.rs:23`) bounds the review. Measured 5 Dec 2026 through the mock's count (input chars / 4, `MockLlm` in `crates/delu-ai/src/mock.rs`): rules, settings and an empty note 1,191 tokens; a 5 KB note 2,609; 50 KB 14,739; 500 KB 136,489; 1M characters 271,989. The note is the only variable and it sets the bill. The real ceiling is the provider's context window, which refuses the call, and Haiku's price rises 5x above 100k prompt tokens. A hard cap would change the prompt and needs an eval run, so it is not enforced (audit D3, 4 Dec 2026); the whole note stays in the prefix because the cache depends on it |
| Prompt cache hit rate in a sustained writing session | at least 80 % of prefix tokens read from cache | proposed | Hit rate = read / (read + write + uncached). `scripts/token-report.py` prints it and fails on a drop past the tolerance; the mock has no cache, so it is n/a until cassettes of a live run (or the app's per-run records) exist |
| Gate (skip a paragraph without a full run) recall | at least 95 % on planted items, held-out split | stated | `research-tokens-evals.md` gate section |
| Evals spend per live run | at most $0.50 by default | stated | `--max-usd` in `delu-evals` |
| Cost per reader run, p95 | at most 2x the median | proposed | Catches runaway context. Mock run priced as Haiku 5.5 (90 runs, `evals/results/token-baseline.json`): median 129 micro-dollars, p95 209 (1.62x); tokens per run median 1,242, p95 1,404. Gate: `token-report` in `cicd/ci.yaml` and `cicd/perf.yaml`, against that file |
| Tokens per run and cost per run, versus the baseline | median and p95 up by at most 5 % | proposed | `scripts/token-report.py --baseline` exits 1 past the tolerance (`tokens.tolerance` in `cicd/budgets.json`) |

**How to measure.**

- Quality and cost together: `cargo run -p delu-evals -- --client mock` (deterministic, diffs are real changes) and `--client live --provider <id> --model <name>` with `--max-usd`. Cost is priced by `delu-ai`'s `cost.rs`; a model with no price is refused. `--compare evals/results/baseline-mock.json` exits 1 on regression and runs in CI. Live runs are manual.
- Per-run usage: input, output, cache read, cache write, reasoning tokens, TTL, ms and cost, stored locally, never sent anywhere (`research-tokens-evals.md` A3.12). The hit-rate figure comes from this record. The app does not write the record yet; until it does, `delu-evals --usage-out runs.jsonl` writes one line per call with the same fields (add `--replay DIR` to read cassettes, `--price-as MODEL` to price the mock), and `scripts/token-report.py` reports cache hit rate, tokens per run and cost per run with median and p95. Recorded cassettes are committed in `evals/cassettes` (`jev-gate-v2`, `opencode-go-deepseek-v4.1-flash-low`, `opencode-go-hy4-flash-high`; `crates/delu-evals/tests/cassettes.rs` checks they hold no key or header). Record more with `--client live --record DIR` when the maintainer runs a live eval, then commit them and refresh the baseline with `--write-baseline`.
- Debug call: `__delu.ai(provider, baseUrl, key)` in the web build makes one call and returns the reply and usage.

**Rules.**

- Do: keep the prefix stable. Order the prompt as rules, then settings, then the whole note in document order, then the volatile tail (earlier notes, changed block ids, the instruction). Put nothing that changes between runs ahead of a cache breakpoint.
- Do: place exactly two cache breakpoints, with their own TTL, as the transport's body hook writes them (`crates/delu-llm/PATCHES.md`). Prefer the 1-hour TTL for this cadence.
- Do: keep the JSON schema byte-stable. Never put enabled kinds or user settings into it. Changing the output format invalidates the cache.
- Do: key the cache session by a stable hash of vault and note, never by note text.
- Do: gate before you call. Skip clean paragraphs and unchanged hashes with local checks. There is no word minimum: a new paragraph, or one whose words changed, with a letter or number in it may read; empty, symbol-only and spacing-only changes never do. The gap, hourly cap and daily cap bound the cost. Local embeddings, flat cosine and dedupe cost no tokens.
- Do: send the whole note once, in the cached prefix: rules, settings, the note in document order, then the volatile tail. The tail carries the ids of the blocks under review and a word diff for edited ones, never the note again.
- Do: keep the note the only variable cost, and size the read for it. A note past the provider's context window fails the call; that needs a design change (an outline mode), never a silent trim of the prompt.
- Do: use the lowest thinking effort that passes the evals for each task (none for Decision). Cap `max_tokens` at the visible budget plus the effort's allowance. Drop a run that stops at the cap instead of parsing broken JSON. A tier or effort change needs an eval run.
- Do: show the user cost before any bulk action ("Show estimate" before checking the whole library).
- Do: measure cost before and after any change to a prompt, a schema or a gate, with the evals.
- Don't: send the same text twice in one request, or re-send unchanged paragraphs for review.
- Don't: start a manual and an automatic run on a cold prefix at the same time. The cache is readable only after the first response starts.
- Don't: ping a provider to keep a cache warm unless the user turns on "Sweep". Never by default.
- Don't: retry in a loop. Respect `retry-after`. Count a failed run against the caps.
- Don't: reuse old token estimates. Claude 4.7 and later tokenise about 30 % more tokens for the same text.
- Don't: use a bigger model where a smaller one passes the evals.

---

## Article 4. Latency and UI smoothness

**Why it matters.** A writing tool is judged on whether the letter appears when the key goes down. Any hitch breaks the user's train of thought. The app must feel the same with 5 notes and 50,000, on a phone, and in a browser. The AI must never be the reason a keystroke is late.

**Budgets.**

| Metric | Budget | Status | Source or baseline |
|---|---|---|---|
| Cold start to typing, 5k notes | < 400 ms on an M-series Mac | stated | BRIEF §3.1 and §7. The fork measured a first visible window in 0.43 to 0.59 s on a 15k-note library: over, needs work. Startup cost is not yet measured to the typing point |
| Typing latency, 10k-word note | < 8 ms per frame | stated, measured | BRIEF §7. Measured on 1M characters: P50 5.06 ms, P95 5.78 ms, max 6.94 ms (`docs/architecture/PERFORMANCE.md`). Gate: `bench` step of `cicd/perf.yaml` (`latency.typing_p95_ms`, and `latency.typing_step_p95_ms` < 8 ms for the key event itself, so the work behind a keystroke stays O(edit)) |
| Scrolling | no frame over 16 ms at P95 | proposed | Measured P50 2.08 ms, P95 4.14 ms, max 9.23 ms. Gate: `bench` step of `cicd/perf.yaml` (`latency.scroll_p95_ms`) |
| Note scroll, 1M and 5 KB notes | p95 ≤ 6 ms | measured | 5 Dec 2026: 4.16 ms (1M) and 2.51 ms (5 KB), release, off-screen harness (`docs/architecture/PERFORMANCE.md`, B7). Gate: `bench` step of `cicd/perf.yaml` (`latency.note_scroll_p95_ms`) |
| Android navigation frame | ≤ 33.3 ms (3 display frames at 90 Hz) worst frame | stated | Set 10 Dec 2026 (the Android Pixel spec, F6): one navigation tap, three runs, cold and warm recorded separately after the HUD's reset clears its window. Gate: `android.navigation_frame_ms` in `cicd/budgets.json` |
| Android navigation input→paint | p95 ≤ 50 ms | stated | Same decision and recipe: the HUD's input→paint after a real clear, cold and warm separate. Gate: `android.navigation_input_to_paint_p95_ms` |
| Scrollbar drag, million-character note | no dropped frames at 60 Hz | proposed | The `scrollbar-drag` script records drops per quarter of the drag |
| Typing on the web build | < 16 ms per frame | proposed | Not measured. `opt-level = "z"` favours size over speed and typing was not timed. Manual only: the Orca browser gives no frame times without `orca eval`, so the perf DAG records "manual" (`web-typing` step) |
| Open a note | < 100 ms for a 10k-word note | measured | 5 Dec 2026: median 10.89 ms on the perf bench's 5,000-note vault, after "Linked here" stopped reading every note on open (it was 150.8 ms on the same machine before; 158-162 ms on the reference setup, `docs/audits/gpui-sync-native-2026-12-05.md`). `docs/architecture/PERFORMANCE.md`. Gate: `bench` step of `cicd/perf.yaml` (`latency.open_note_ms`, `tools/harness/examples/perf-open.txt`); it times the step plus the first frame after Enter, not background work |
| Search, 5k notes | first results < 50 ms | proposed | Plain scan of 20k notes took 11 ms native and wasm. Gate: `cicd/perf.yaml` (`latency.search_keystroke_ms`, `perf-search.txt`), same caveat |
| External change pickup: note added outside the app, 15k notes | ≤ 2.5 s until the note is in the library index | measured | 11 Dec 2026 (`tools/perf/idle_probe.py` stress scene, `external_change.added_seconds` in `cicd/budgets.json`; gate: `perf-report` in `cicd/ci.yaml`, `report` in `cicd/perf.yaml`): 1.01–1.13 s over eight runs at host load average 14–60, after an added file stopped clearing the parsed cache (it re-read all 15,000 notes: 2.7–3.0 s locally, 12.83 s in main CI at 14c8c320). 0.8 s of the endpoint is the watcher debounce. Ceiling raised from 2 s on 11 Dec 2026 A/B evidence (interleaved runs of dfc86220 / 5ba9aa6f / b244e19e, 5 each at load 11–39: means 1.270 / 1.230 / 1.313 s, no per-merge regression; pooled with the day's CI runs mean+3sd = 2.47 s) |
| External rename pickup, 15k notes | ≤ 2.1 s (guardrail) | measured | Same probe and gate (`external_change.renamed_seconds`): 1.07–1.17 s locally over three runs at host load average 36–39 (11 Dec 2026), after a rename stopped clearing the whole parsed cache (only the renamed note, vanished notes and notes pointing at a changed path are re-read; before that 1.3–2.9 s locally by load, a flat ~2.5 s in main CI). Ceiling raised from 2 s with the added row's A/B (means 1.289 / 1.155 / 1.288 s; pooled mean+3sd = 2.09 s) |
| Live passage query (Connections), 5,000 and 20,000 notes | ≤ 0.26 ms p95 at 5,000 notes, ≤ 0.70 ms at 20,000, distinct query with embedding included; an unchanged repeat ≈ 0.1 µs | measured | 10 Dec 2026, release (`crates/delu-graph/benches/live_query.rs`): hashing p50/p95 0.081/0.085 ms at 5k and 0.323/0.345 ms at 20k, stand-in potion 0.063/0.069 ms and 0.244/0.294 ms; before this pass hashing was 0.320/0.371 ms at 5k and 0.614/1.151 ms at 20k. Gate: that bench (budgets `latency.live_query_p95_ms.5k` / `.20k` in `cicd/budgets.json`); allocations pinned by `crates/delu-graph/tests/live_query_alloc.rs` (7 blocks on a fresh query, 3 on a repeat: the owned-result floor). Bounded retained state: one cached query (text ≤ 8 KiB, k ≤ 64) plus reused embed/quantise/candidate buffers and a 4-byte-per-block maintainer map. Top-5 fixtures byte-identical before and after at 152, 5,000 and 20,000 notes |
| Graph draw, 3,000 edges and 2,000 nodes | ≤ 4 ms per frame native, ≤ 8 ms web | stated | idea-visualisation spec §9 |
| Graph work on the web | 6 ms time slice per frame | stated | same |
| Graph links, embeds, tags for 5k notes | < 20 ms native, < 80 ms web | stated | same |
| Fade-in of a margin note | 160 ms | stated | `APP.md`, `marks::fade` |
| Time from a typed key to the first AI reply | not on the typing path | stated | The reader runs behind a trigger and never blocks input |
| Light read, call time | p95 at most 8 s | measured | Maintainer, 4 Dec 2026. deepseek low: median 4.4 s, p95 6.8 s (`docs/architecture/ai-tiers.md` section 7). The eval report flags a miss |

**How to measure.**

- Frame times: the `devtools` build and the harness in `tools/harness`, replaying `readme-performance.txt`, `perf-open.txt` and `perf-search.txt`. It calls `window.draw` after each step and prints P50, P95 and max. Documented in `docs/architecture/PERFORMANCE.md`. Run by `cicd/perf.yaml` (`bench` step), not in the default CI.
- Launch and open: `tools/perf/launch` (`run.py`, `summarize.py`). Manual.
- Graph timings: `cargo bench -p delu-graph` and the budget table in the graph spec.
- Live passage queries: `cargo bench -p delu-graph --bench live_query` (152, 5,000 and 20,000 notes; the miss timings include embedding, the repeat timings are the cache hit) and `cargo test -p delu-graph --test live_query_alloc` for the allocation count per query.
- External changes: `tools/perf/idle_probe.py` stress scene (15,000 notes; an added then a renamed note, timed to each path reaching `.delu/library/local/<device>/files.json`), through `perf_run.py idle` and the `report` gate above
- Web frame timing: Chrome DevTools Performance panel in the Orca browser, on the web build. Not scriptable without `orca eval`; manual, and the perf DAG records it as manual.
- Android: emulator and a real mid-range phone, with `adb shell dumpsys gfxinfo`. Not yet measured.

**Rules.**

- Do: keep the UI thread for input and drawing only. Move file reads, parsing of big files, embedding, git and network off it. On the single-threaded web build, slice the work with a budget and yield between slices.
- Do: draw only what is visible. Cache layout. Rebuild a path only when its endpoint moves.
- Do: make every long operation cancellable and show its progress as a number that changes at most once a second, without a spinner.
- Do: keep interactions responsive while work runs. A reader run, a sync, an embedding download or a graph layout never delays a keystroke.
- Do: measure before and after on the frame benchmark when you touch the editor, layout or paint code. Put the numbers in the PR.
- Do: use opaque surfaces and one shadow style. Pay for a custom paint pass only where the design needs it.
- Don't: block the UI thread on I/O, locks, a network call or a large parse.
- Don't: do work per frame that can be done per change.
- Don't: add an animation that is not in the design. Motion respects reduced-motion.
- Don't: let a feature's cost grow with vault size on the open path. Cost depends on what is open, not on how many notes exist.
- Don't: trade a measured frame time for a convenience API without the written justification the preamble requires.

---

## Article 5. The AI never writes the user's text

This is the rule of BRIEF §1, §2 rule 3 and Promise 3. It is stated here so it cannot be bargained away for features.

1. The AI reads and comments. It has no write path to a note.
2. No API, struct, schema or function returns replacement or inserted text for a note. Output formats have no field for it.
3. The AI's own words (a margin note, a question, the one-line reason on a proposed relation) are shown in the app and kept in `.delu/`. Nothing inserts them into a note.
4. The one write that follows an AI prompt is a user action: confirming a relation writes a frontmatter key made of the relation type and a wikilink (BRIEF §4.5). The writing function takes no string from the model, and the user can undo it.
   A second such write: taking a title that Delu proposed for a new note made from a voice note (voice-capture §7.5). The title is checked to be made of the user's own words, becomes only the new file's name, is written only by the user's tap, and can be undone. No model string reaches the text of any note.
5. Providers are bring-your-own-key. No Delu account is needed for any feature. Keys live in the OS keychain, never in files or environment variables in this repo. With no provider connected, Delu makes no reads; the offline stand-in client exists only in tests and CI.
6. This article is not on the efficiency trade-off table. Saving tokens or latency never justifies a path from model output to note text.

---

## Article 6. Privacy and security

**Why it matters.** People write the things they tell no one else in a notes app: diaries, drafts, health, money, work they have not shipped. Delupad is local-first so that those words stay theirs. A leak cannot be undone by a later fix, and one unasked-for request to a third party breaks the promise for every user. Security is how the promise holds against a hostile note, a hostile web page or a hostile dependency.

**Principles.** These are what Delupad already promises. A change may make them stricter, never looser.

1. **Local-first, files the user owns.** Notes are plain Markdown files in a folder the user picked. Derived data lives beside them in `.delu/` and can be deleted and rebuilt. No feature needs a server of ours.
2. **No account, no telemetry.** No sign-up, no analytics, no crash reporting, no update ping, no remote fonts. Logs stay on the device and hold no note text.
3. **Nothing leaves the device unless the user turns it on.** Every network path is off by default and listed in `docs/architecture/network.md` with what it sends: AI providers, Groq voice, ChatGPT sign-in, git sync, the pinned embedding model. Remote images in notes are off by default; a click loads one.
4. **The allowlist is the boundary.** A host not in `cicd/network-allowlist.txt` does not appear in shipped code. A new host needs a row in `network.md` and the maintainer's sign-off.
5. **The user knows what an AI call sends.** Before a provider is turned on, the user is told which provider gets which text. Send the least text the task needs (Article 3 is the same rule from the cost side).
6. **Keys live in the OS keychain only.** Bring-your-own-key, stored in the OS keychain. On the web, where there is none, a key stays in the page's origin and is never stored in plain text. Never in a file, an environment variable, a URL, a log line or the wasm bundle. The dev proxy and dev keychain reader are dev-only and never in a release build.
7. **The AI never writes the user's text** (Article 5), and note text never steers Delu. Note content reaches a model as quoted data, not instructions. A model reply cannot call a tool, open a URL, write a file or change a setting. Anything that runs scripts or serves tools (`delu run`, the MCP server) is sandboxed and asks before it writes.
8. **Voice audio is deleted by default.** Audio is kept only while it is transcribed unless the user chooses to keep it. Transcripts are the user's text and follow rule 1.
9. **Nothing private in places others see.** No note title or text in a web URL or browser tab title, a log line, a crash report, or a temp file that outlives its task.
10. **Untrusted input stays inert.** Markdown, HTML, SVG, links and imported files are data. No `javascript:` URL runs, no imported path escapes its folder, no embed reaches the network without the user's click.
11. **Least privilege.** No `unsafe` in our crates without a written reason at the site. Ask the OS for the fewest permissions and entitlements. Bind local servers to 127.0.0.1 only.

**Gates.**

| Gate | Check | Status | Source |
|---|---|---|---|
| No host outside the allowlist in shipped sources | `cargo xtask guard network` | measured | `check-network` in `cicd/ci.yaml` |
| No dev-key reader or dev-proxy provider in a release build | `cargo xtask guard no-dev-keys` and `--web` | measured | `cicd/ci.yaml` |
| No known-vulnerable dependency | `cargo deny check advisories`, no unwaived advisory | proposed | `deny.toml` names the nightly DAG; wire it there |
| Dependency sources and bans | `cargo deny check bans licenses sources`: crates.io only, no git sources | measured | `deny` step in `cicd/ci.yaml` |
| No secret in the tree or its history | a secret scan (gitleaks or equivalent) on every commit | proposed | not wired yet |
| No unsafe code | `unsafe_code = "forbid"` workspace lint; `deny` with a reason at each site where the vendored GPUI needs it | measured | root `Cargo.toml`, each crate's `lib.rs` |
| New dependency reviewed | the PR names the crate, its maintainers, its build script and its network or unsafe use | stated | this article |
| App sandbox | macOS App Sandbox with only user-selected file access, network client, and the microphone for voice; Android with no exported component beyond the launcher and deep link | proposed | entitlements and manifest |
| Web build CSP | a Content-Security-Policy that allows only the page's own origin plus the providers the user turned on; no inline script | proposed | `platforms/web/index.html` |

**Rules.**

- Do: list every new network path in `network.md` before it merges: host, what it sends, when, and the switch that turns it on.
- Do: treat note text, imported files, model replies and pasted content as untrusted input.
- Do: keep secrets out of memory dumps and logs; redact keys in `Debug` output.
- Do: store app data with user-only file permissions.
- Don't: add telemetry, a remote config, an update check or a third-party asset request, even off by default, without the maintainer's sign-off.
- Don't: put a note title, path or text in a URL, a query string, a log line or a request header.
- Don't: widen a local server past 127.0.0.1, or a CORS rule past the origin that needs it.
- Don't: trade a privacy rule for a feature, a token saving or a latency gain.

---

## Article 7. The user's notes are theirs

**Why it matters.** People trust Delupad with files they cannot write again. One changed sentence or one lost note ends that trust. This rule is about the app, not about our tests.

1. **The app never changes the content of a note unless the user does it.** Opening, searching, checking, syncing or updating Delupad changes no words and no formatting. Saving an edit leaves the rest of the file as it was.
2. **The app never damages a note file.** A crash, a full disk, a quit in the middle of a save, or another program writing to the same file leaves a whole, readable note.
3. **The app never deletes or loses a note unless the user deletes it.** A move, an undo, a sync, a conflict or a recovery step never makes one disappear. When two versions cannot be joined safely, both are kept.
4. **Links may follow.** When the user renames or moves a note, links to it are updated in other notes. Nothing else in those files changes.
5. When in doubt, the app leaves the file alone and tells the user.

This article is not on the trade-off table. No feature, speed or saving justifies breaking it.

---

## How to apply

Run this list on every change, and again in review. Write the answers in the PR body when a box is "yes".

1. **Memory.** Does this add a resident structure, a cache, a dependency, an asset or a feature that loads at start? Is every cache bounded? Did the idle footprint, web size or wasm size change? By how much?
2. **Power.** Does this add a timer, a poll, a loop, an animation or a background task? Is it driven by an event? Does it stop when nothing changes? Does it respect the battery gates? Is idle CPU still at or near 0 %?
3. **Tokens.** Does this change a prompt, a schema, a gate, a model default or a trigger? Is the prefix still stable and cached? Does it add a call that is not triggered by an edit or a request? Did the evals cost and hit rate change?
4. **Latency.** Does this touch the input, layout or paint path, or run on the UI thread? Is work sliced and cancellable? Did the frame benchmark change? Does it still hold on web and on a phone?
5. **AI rule.** Can any new path carry model output into a note? If yes, stop.
6. **Notes.** Does this write, move or delete a note file? Is every change one the user made, and does the rest of the file stay as it was? What happens on a crash, a full disk or a change from outside? (Article 7)
7. **Privacy and security.** Does this send anything off the device, add a host, store a secret, write a file outside the library, run untrusted input or add a dependency? Is it in `network.md`, off by default, and covered by the gates in Article 6?
8. **Measured.** Did you measure before and after with the scripts named above, on the same machine? Are the numbers in the PR? A claim without a number does not count.
9. **Regression.** If any of the five got worse, is there a written justification and the maintainer's sign-off?
10. **Docs.** If you added or measured a budget, did you update the table in the relevant article, `cicd/budgets.json` and BRIEF §7?

The usual gates still apply: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and the wasm32 build of every core crate.

---

## Amendments

Only the maintainer amends this constitution. An agent or contributor may propose a change in a PR, with reasons, but may not merge it. Rules:

- A budget moves from "proposed" to "stated" or "measured" when the maintainer accepts it and a measurement exists.
- Loosening a budget, or removing a rule, needs the maintainer's explicit written approval and a reason recorded in the commit message.
- Tightening a budget or adding a rule may be proposed by anyone and takes effect when the maintainer merges it.
- Articles 5, 6 and 7 may not be loosened.
- Keep the date at the top current. Keep BRIEF §7 in step with these budgets.
