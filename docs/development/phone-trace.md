# Recording a phone trace

A useful recording has two halves: the **system timeline** (frame pacing, scheduling, our own
slices) and a **CPU profile with callstacks** (which of our functions the frames spend time in).
The 6 Dec 2026 recording had the first and thought it had the second — the "stack samples" file held
259 kernel-only samples taken before the trace started, so it named none of our code. This page is
the recipe that avoids that.

## 1. The build to record with

```sh
scripts/android-build.sh --personal --symbols    # the owner's build: HUD, sections, symbols
scripts/android-build.sh --trace --symbols       # same sections, no personal key
```

`--symbols` keeps the symbol table in `libdelu_pad.so` (`CARGO_PROFILE_ANDROID_STRIP=none`), so
addresses in a callstack resolve to our functions. Trace sections come with `perf-hud` (personal)
or from `--trace`: the app is **debuggable** either way, which is also what lets the profiler read
its userspace stacks.

The sections a frame emits, all on `android_main` and nested in this order:

| section | what it covers |
|---|---|
| `gpui.frame` | the whole draw: the three below |
| `gpui.roots` | `request_layout` for the root views |
| `gpui.prepaint` | layout, element prepaint, deferred draws, prompts |
| `gpui.paint` | painting into the scene |
| `gpui.present` | the platform draw, from the scene walk to the compositor hand-off |
| `wgpu.acquire` | `get_current_texture` (Android's `AcquireNextImageKHR`) |
| `wgpu.scene` | walking the scene into the instance arrays |
| `wgpu.upload` | staging bytes to the GPU (once per batch, and once at the end) |
| `wgpu.encode` | recording the draw commands |
| `wgpu.submit` | `queue.submit` |
| `wgpu.present` | `queue.present` (Android's `QueuePresentKHR`) |

They are ATrace sections, so they need the app tag live: on the phone's System Tracing screen that
is the **`app`** category (a recording that ticks `gfx`, `view`, `input` and `sched` but not `app`
shows the Vulkan and BufferQueue slices and none of ours), and in a config file `atrace_apps:
"app.delu.pad"` does it for our process alone — measured: the same config without either records
zero `gpui.*` slices, with `atrace_apps` alone it records all 11 per frame.

With nothing recording, a frame pays one `ATrace_isEnabled` and nothing else. While recording it
adds 22 trace-marker writes a frame (a begin and an end for each section); on `emulator-5554` the
per-frame cost with the sections on and off was the same within its software renderer's noise
(19.7 against 19.4 ms), and on a phone each write is a few microseconds.

## 2. The system trace, from the phone alone

1. Settings → About device → tap **Build number** seven times.
2. Settings → System → Developer options → **System Tracing**.
3. In its *Recording settings*: duration **30 s**, buffer size **256 MB** (an earlier 120 MB file
   was preallocated, cut in half and lost its last packet), and tick the categories
   **app, gfx, view, input, sched, freq, idle, power**.
4. Tap **Record trace**, wait for the countdown, then do the thing that feels wrong: a slow drag
   for a few seconds, a pause, a fling. Tap the notification to save.
5. Share it with **Taildrop** (or `adb pull`). Files land in `target/phone-traces/<date>/`, which is
   git-ignored; never commit a trace.

## 3. Both halves in one file, with a computer

`tools/perf/phone-trace.cfg` records the timeline, process memory, 500 Hz callstacks of
`app.delu.pad` and the Android power source (battery counters plus the ODPM power rails,
`collect_power_rails: true`) in a single trace. The config and the output live under
`/data/misc/perfetto-configs/` and `/data/misc/perfetto-traces/` on the Pixel: measured in
Dec 2026, `/data/local/tmp/` is permission-denied for the config (the light-mode frames
probe already wrote its traces under `/data/misc/perfetto-traces/`).

```sh
adb push tools/perf/phone-trace.cfg /data/misc/perfetto-configs/
adb shell perfetto --txt -c /data/misc/perfetto-configs/phone-trace.cfg \
                   -o /data/misc/perfetto-traces/phone-trace.pftrace
# 30 s: start it, then do the gesture. adb pull the trace from perfetto-traces.
```

For the energy numbers by rail from such a trace (or the whole capture driven for you),
use `just pixel-energy <scenario>` (`tools/perf/android_energy_probe.py`); it also
reports time-weighted cpufreq and per-thread wakeups for the same window. See
`docs/development/profiling.md`.

Or record the same config from Chrome: `ui.perfetto.dev` → *Record new trace* → *Load config* →
`tools/perf/phone-trace.cfg`, with the phone attached by USB (WebUSB).

**Check that the profile worked before analysing it.** In the trace, `perf_sample` should have
thousands of rows and stacks should name `libdelu_pad.so`. If it has none, the device refused the
samples; the quickest test outside Perfetto is

```sh
adb shell simpleperf record -p $(pidof app.delu.pad) -f 500 -g --duration 2 -o /data/local/tmp/s.data
adb shell simpleperf report -i /data/local/tmp/s.data --sort dso | head
```

and it should list `libdelu_pad.so`. Two things break it: a **release** build (stripped, not
debuggable: use `--symbols`) and an **emulator** — its guest kernel has no working perf counter, so
both `simpleperf` and Perfetto's `linux.perf` record zero samples there (measured 6 Dec 2026:
`simpleperf record -e cpu-clock` and `linux.perf` both returned 0 samples on `emulator-5554`).

## 4. What to say with the files

Record the gesture and the moment it felt wrong (a rough timestamp is enough), the build stamp
(`delu-pad-<stamp>-…apk`), and whether the refresh setting was High or Auto. The analysis then
follows `docs/architecture/PERFORMANCE.md`, "Phone trace 2": frame pacing first, the frame's phases
from the sections above, `android_main`'s per-core placement, and the callstacks by self time.
