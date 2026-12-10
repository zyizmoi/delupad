# Profiling: which tool for which question

Short map of the toolkit and how to run each piece. The full evaluation, spikes and
ranked adoption plan are in the profiling REPORT (`internal-notes/profiling/REPORT.html`
in the main checkout); budgets live in `cicd/budgets.json` and CONSTITUTION.md. Everything
here is dev-only or external: normal builds pay nothing, and heavy builds go through the
queue (`docs/development/build-queue.md`). Tools install repo-local under `target/tools`.

| Question | Tool | How to run |
|---|---|---|
| Is idle still 0 % / how big is the footprint / how many wake-ups? | `tools/perf/idle_probe.py` (macOS) | `python3 tools/perf/idle_probe.py target/debug/delu-pad long` — temp `DELU_HOME`, kills only its own pid. CI: `perf-idle` in `cicd/ci.yaml`, `cicd/perf.yaml` |
| What does a frame cost and where (typing/scroll p50/p95)? | harness benches `tools/perf/perf_run.py` | The `bench` step of `cicd/perf.yaml`; wall-clock, idle Mac only |
| Did an allocation regression land on a hot path? | dhat counts in tests | `cargo test -p delu-doc --test hot_path_alloc` (typing/layout/glyph-nav, exact counts); `cargo test -p delu-graph --test live_query_alloc`; `cargo test -p delu-annot --test merge_cost -- --ignored`. Integers, identical anywhere: these are the CI gates, the frame benches are not |
| Startup time, cold vs warm? | hyperfine + `tools/perf/startup_probe.py` | `just perf-startup` (release build, temp `DELU_HOME`, first window). Trend only, never a gate: wall-clock spread is noise at frame scale |
| Real energy on the Pixel (which rail, how many mW)? | Perfetto ODPM + trace_processor SQL | `just pixel-energy typing\|idle\|scrolling\|checkme` — holds the Pixel lease (heartbeat), installs `-r` only, every input via `pixel_input`, force-stops after. Prints mJ/mW per rail + cpufreq + wakeups. Battery counters alone lie on USB; rails do not |
| Android frame pacing (drawer open, note switch, caret blink)? | `tools/perf/android_frames_probe.py` | `scripts/pixel-perf.sh`; budgets `android.navigation_*` in `cicd/budgets.json` |
| One-off phone trace to look at by eye? | `tools/perf/phone-trace.cfg` | `docs/development/phone-trace.md` (config now lives under `/data/misc/perfetto-configs/`) |
| On-CPU stacks on macOS (which function)? | xctrace Time Profiler `--attach` | Needs one-time owner Developer Tools approval first; do not run without it. Until then: `idle_probe` numbers plus the harness. (samply was measured not to symbolicate Rust stacks on this host; not adopted.) |
| In-app frame phases live (input→paint, layout vs paint)? | Perf HUD (`perf-hud` feature, dev builds) | ⌘⇧P in a dev build; `docs/development/perf-hud.md`. Guarded by `cargo xtask guard no-perf-hud` |
| Heap growth by call site on Android? | Perfetto heapprofd / `dumpsys meminfo` | Manual, when a growth bug is reported; footprint at rest is `tools/perf/mem_probe.py` |
| Which CI step warns on energy? | `scripts/pixel-perf.sh` | Optional Pixel step (skips green without the phone). Energy is warning-only against proposed `android.energy_*` budgets until the owner accepts a binding number |

Rules of thumb: deterministic counts (dhat) gate; wall-clock (hyperfine, harness)
trends on an idle reference machine; the phone's rails price energy, its battery
counters do not (while USB-charged); a locked Pixel is stop-and-ask, never an unlock
attempt; and no in-app instrumentation ships behind anything but a dev feature.
