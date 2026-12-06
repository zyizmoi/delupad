# The Perf HUD

The Perf HUD is the translucent overlay in `apps/delu-pad/src/perf_hud.rs` (feature `perf-hud`).
Every dev command carries it; no release or CI build does. It costs nothing while hidden: GPUI's
frame ring and cache counters are off, and the overlay asks for no frame of its own. While shown it
reuses GPUI's fixed 240-frame ring and this module's fixed arrays, samples the process at most once
a second, and rebuilds its text about three times a second, only while frames are already happening.

## Open it

- `⌘⇧P` on macOS, `Ctrl+Shift+P` on a PC.
- `⌘⌥⇧P` (`Ctrl+Alt+Shift+P`) as the second binding, for a browser that keeps the first: Firefox's
  private window and Safari's page setup take `⌘⇧P`.
- The first press in a dev build also turns **developer mode** on, so no trip through Settings is
  needed. Settings › Developer has the switch and the same key.
- Drag the panel anywhere inside the safe area; double-click or its reset control puts it back. The
  close control hides it until the key is pressed again.

The macOS and web dev scripts print the key in their startup banner.

## Which commands have it

| Command | Script | Notes |
|---|---|---|
| `just dev`, `just mac`, `just dev-release`, `just dev-demo` | `scripts/mac-dev.sh` | native macOS, debug or `RELEASE=1` |
| `just hot` | `scripts/mac-hot.sh` | native macOS through `dx serve --hot-patch` |
| `just web`, `just web-demo`, `just web-ai` | `scripts/web-dev.sh` | quick web build: `PERF_HUD=1` adds the feature to `platforms/web/build.sh`'s `FAST` build |
| `just android`, `just apk` | `scripts/android-build.sh` | debug variant only |
| `just apk-personal` | `scripts/android-build.sh --personal` | debug variant, with the baked key |
| `just linux-personal` | `scripts/linux-personal.sh` | `DELU_APP_FEATURES=personal,perf-hud` |
| `PERF_HUD=1 just android-check` | `scripts/android-check.sh` | compile check of the debug APK's features; CI runs it without |

Not in `just web-release`, `just app`, `scripts/release.sh`, `platforms/linux` packaging or any CI
step. `cargo xtask guard no-perf-hud` (`just check-no-perf-hud`) is the gate: the feature is not a
default, only the dev scripts above may pass it, the Android line keeps its `debug` gate, the check
keeps its `PERF_HUD` gate, and no CI file names it. CI runs the guard in `cicd/ci.yaml`.

## What it shows

| Line | Native | Web |
|---|:-:|:-:|
| Display rate, panel rate, ring size | ✓ | ✓ (assumed 60 Hz unless the platform reports one) |
| Frames per second, average frame, min/max/p95/p99 | ✓ | ✓ |
| Frames over budget, `layout` / `prepaint` / `paint` | ✓ | ✓ |
| Present (scene walk through the GPU, submission, compositor) | ✓ | ✓ |
| Input → paint, last and p95 | ✓ | ✓ |
| CPU, resident memory, wake-ups | ✓ macOS, Linux, Android | hidden: a browser has no process to read |
| Atlas and shaped-line cache hit rates | ✓ | ✓ |

The web build leaves the process line out (and is one line shorter) instead of failing to compile
or showing three dashes: the sampler's `SAMPLES` is false there.
