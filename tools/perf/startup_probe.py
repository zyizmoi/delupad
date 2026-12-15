#!/usr/bin/env python3
"""Cold/warm startup timing of the release build, one launch per invocation by default.

Slice 1c of the profiling adoption. hyperfine (scripts/perf-startup.sh, `just perf-startup`)
times this probe, and the probe does the only launch that is sanctioned for the native app
outside CI (CLAUDE.md): against a temporary DELU_HOME, killing only the pid it started --
the idle_probe.py pattern, whose fixture/window helpers are reused here rather than copied.

Per launch: temp library (the idle_probe 'short' fixture), app started with DELU_HOME
pointed at it, seconds until the first window orders in -- the same number idle_probe
records as `window_seconds`. The JSON line printed per measured launch carries that number;
hyperfine's own mean/median/min/max over repeated probe invocations is the reported
startup distribution (each invocation adds a constant ~tens of ms of Python + helper
startup on top of the launch, the same for cold and warm, so the cold-warm delta and
run-to-run spread are the signal; absolute launch_seconds in the JSON is probe-free).

Modes:
  cold  a fresh temporary library per launch (first launch: bundled guides written,
        caches cold). One measured launch per invocation unless --runs says more.
  warm  one temporary library: an uncounted launch writes the guides and fills the
        caches, then the measured launch follows on that same library. With --runs > 1
        each measured launch again follows an uncounted one on the same library.
        This is the ordinary relaunch of a library the app has seen.

macOS only (the window helper is Objective-C, as in idle_probe). Example:
    python3 tools/perf/startup_probe.py --binary target/release/delu-pad --mode cold --release
"""
import argparse
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import idle_probe  # noqa: E402  (same-directory probe: fixture, windows, wait_for)

sys.path.insert(0, str(HERE.parent))
from app_launch import app_env, resolve_binary  # noqa: E402


def launch_once(binary, library, paths, helper, work):
    env = app_env(dict(os.environ, DELU_HOME=str(library), DELU_NO_TELEMETRY='1'))
    for key in ('DELU_FOLDERS', 'FDL_SCRIPT', 'FDL_FRAMES', 'FDL_NOBLINK', 'FDL_ANIMATE'):
        env.pop(key, None)
    start = time.monotonic()
    with (work / 'app.log').open('w') as log:
        p = subprocess.Popen([str(binary), '-ApplePersistenceIgnoreState', 'YES', *paths],
                             env=env, stdout=log, stderr=log)
        try:
            idle_probe.wait_for(
                lambda: p.poll() is None and idle_probe.windows(helper, p.pid)[0] > 0,
                20, 'first window')
            return round(time.monotonic() - start, 3)
        finally:
            idle_probe.stop_app(p)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--release', action='store_true',
                        help='acknowledge a release binary (a named speed measurement)')
    parser.add_argument('--mode', choices=['cold', 'warm'], required=True)
    parser.add_argument('--runs', type=int, default=1,
                        help='measured launches in this invocation (hyperfine wants 1)')
    args = parser.parse_args()
    if sys.platform != 'darwin':
        parser.error('Requires macOS (the idle_window helper)')
    args.binary = resolve_binary(args.binary, allow_release=args.release)
    with tempfile.TemporaryDirectory(prefix='delu-startup-') as temp:
        root = Path(temp)
        helper = root / 'windows'
        subprocess.run(['clang', '-fobjc-arc', '-framework', 'Cocoa',
                        HERE / 'idle_window.m', '-o', helper], check=True)
        if args.mode == 'warm':
            warm_work = root / 'warm'
            library, paths = idle_probe.fixture(warm_work, 'short', {})
        for i in range(args.runs):
            if args.mode == 'cold':
                work = root / f'run{i}'
                library, paths = idle_probe.fixture(work, 'short', {})
                seconds = launch_once(args.binary, library, paths, helper, work)
            else:
                launch_once(args.binary, library, paths, helper, warm_work)
                seconds = launch_once(args.binary, library, paths, helper, warm_work)
            print(json.dumps(dict(mode=args.mode, run=i + 1, launch_seconds=seconds)), flush=True)


if __name__ == '__main__':
    main()
