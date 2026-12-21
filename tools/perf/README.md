# tools/perf

Performance probes and fixture generators. Each script's docstring has its full usage. Probes that
launch the app run it against a temporary library (`DELU_HOME`) and stop only the pid they started.

| Script | What it measures or makes | Run by |
|---|---|---|
| `perf_run.py` | The perf run's steps; `report` judges the results against `.config/budgets.json` (max and min) | the local perf run |
| `idle_probe.py` | macOS idle CPU, footprint, window launch, disk-change latency | `perf_run.py idle` |
| `startup_probe.py` | Cold and warm startup of the release build | `just perf-startup` |
| `edit_probe.py` | CPU and peak footprint in the million-character edit benchmark | by hand |
| `mem_probe.py` | Memory at each `shot` of a harness script (`mem/*.txt`) | by hand |
| `fps_probe.py` | Real-pacing present intervals and frame costs on the visible window (needs `--features devtools,perf-hud`) | by hand: `python3 tools/perf/fps_probe.py target/release/delu-pad` |
| `gen_library.py`, `gen_scenarios.py`, `gen_gallery.py`, `gen_photo_library.py`, `gen_code_tree.py` | Fixture libraries | by hand and the perf run |
| `readme_figure.py` | Draws the README's performance figure from the measured numbers typed in it | by hand: `uv run tools/perf/readme_figure.py` |
| `launch/` | Launch-time tooling (its own README) | by hand |

Unit tests (no app, no device):

```sh
python3 tools/perf/test_idle_probe.py
python3 tools/perf/test_perf_run.py
```
