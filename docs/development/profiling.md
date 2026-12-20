# Profiling: which tool for which question

A map of the toolkit and how to run each piece. Budgets live in `.config/budgets.json` and [CONSTITUTION.md](../../CONSTITUTION.md). Everything here is dev-only or external, so normal builds pay nothing.
| Question | Tool | How to run |
|---|---|---|
| Is idle still 0 %? How big is the footprint? How many wake-ups? | `tools/perf/idle_probe.py` (macOS) | `python3 tools/perf/idle_probe.py target/debug/delu-pad long`. It uses a temporary `DELU_HOME` and kills only its own pid. In CI: `perf-idle` in the local CI, the local perf run |
| What does a frame cost, and where (typing and scroll p50 and p95)? | `tools/perf/perf_run.py` | The `bench` step of the local perf run; wall-clock, on an idle machine only |
| Did an allocation regression land on a hot path? | dhat counts in tests | `cargo test -p delu-doc --test hot_path_alloc`, `cargo test -p delu-graph --test live_query_alloc`, `cargo test -p delu-annot --test merge_cost -- --ignored`. Integer counts are identical anywhere, so these are CI gates and the frame benches are not |
| Startup time, cold and warm? | hyperfine and `tools/perf/startup_probe.py` | `just perf-startup`. A trend, never a gate |
| In-app frame phases live (input to paint, layout against paint)? | the Perf HUD | ⌘⇧P in a dev build; [perf-hud.md](perf-hud.md) |
| Resident memory at rest? | `tools/perf/mem_probe.py` | Run by hand when a growth bug is reported |

Rules of thumb. Deterministic counts (dhat) gate. Wall-clock numbers trend on an idle reference machine. A phone's rails price energy and its battery counters do not while it charges over USB. No in-app instrumentation ships behind anything but a dev feature.
