"""macOS process CPU, physical footprint, window launch and disk-change latency.

Example: python3 tools/perf/idle_probe.py target/release/delu-pad stress multi --warmup 60 --seconds 75
Each scene gets a fresh synthetic library. Output is JSON lines. CPU 100% is one core.
No script driver runs while measuring idle. Window visibility/activation is observed.
`--prefs '{"developer_mode": true}'` adds preference keys to the scratch library (the Perf HUD
on versus off is one such run each). `wakeups_per_s` reads the process's package-idle and
interrupt wake-ups from the same rusage_info, so a change in idle wake-ups shows up beside CPU.

Before each measured window (visible, then hidden) the probe waits for real quiescence:
1 s CPU samples under `--settle-threshold-pct` for `--settle-consecutive-seconds` in a row,
and never shorter than the window's minimum (`--warmup` visible, 3 s hidden). The wait is
capped at `--settle-timeout-seconds`; hitting the cap fails the run instead of measuring
through unfinished startup work. The wait's duration is reported per row as
`settle_seconds` (visible: from the first window; hidden: from the window going hidden)
and gated in .config/budgets.json as `idle.settle_seconds.2k`/`.15k` (the max of the two
windows per scene). CPU, footprint and wake-ups are therefore measured only on a settled
app: comparable with the settled tail of earlier runs, where a fixed warm-up could leak
the tail of the initial library build into the first samples of a window.
"""
import argparse
import ctypes
import json
import os
from pathlib import Path
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from app_launch import app_env, resolve_binary
REPO = HERE.parent.parent
SCENES = ['short', 'large', 'long', 'photo', 'stress', 'multi', 'burst']
PARAGRAPH = 'A plain paragraph with some text.\n\n'


class Usage:
    def __init__(self):
        self.proc = ctypes.CDLL('/usr/lib/libproc.dylib')
        clock = ctypes.CDLL('/usr/lib/libSystem.B.dylib')
        scale = (ctypes.c_uint32 * 2)()
        clock.mach_timebase_info(ctypes.byref(scale))
        self.seconds_per_tick = scale[0] / scale[1] / 1e9

    def read(self, pid):
        # rusage_info_v2 starts with a 16-byte UUID, then uint64 counters.
        values = (ctypes.c_uint64 * 24)()
        if self.proc.proc_pid_rusage(pid, 2, ctypes.byref(values)):
            raise RuntimeError(f'Could not sample process {pid}')
        cpu_seconds = (values[2] + values[3]) * self.seconds_per_tick
        # rusage_info_v2: package idle wake-ups and interrupt wake-ups, both charged to this process.
        wakeups = values[4] + values[5]
        return time.monotonic(), cpu_seconds, values[9] / (1024 ** 2), wakeups


def fixture(work, scene, prefs):
    library = work / 'library'
    (library / '.delu/library').mkdir(parents=True)
    preferences = {'seen_version': '0.2.0', 'start_folder': False, 'auto_update': False}
    preferences.update(prefs)
    (library / '.delu/library/preferences.json').write_text(json.dumps(preferences))
    if scene == 'photo':
        shutil.copy(REPO / 'tools/perf/sample-photo.jpg', library / 'photo.jpg')
        (library / 'A.md').write_text('![Photo](photo.jpg)\n')
    else:
        (library / 'A.md').write_text(PARAGRAPH * (3000 if scene == 'long' else 1))
    if scene in ('large', 'stress', 'multi', 'burst'):
        for i in range(2000 if scene == 'large' else 15000):
            group = library / f'group-{i // 50:02}'
            group.mkdir(exist_ok=True)
            (group / f'p{i}.md').write_text('Plain text.\n')
    paths = []
    if scene == 'multi':
        path = work / 'outside.md'
        path.write_text(PARAGRAPH)
        paths.append(str(path))
    return library, paths


def windows(helper, pid):
    count, active = subprocess.check_output([helper, str(pid)], text=True).split()
    return int(count), bool(int(active))


def measure(usage, pid, duration, tick):
    first = usage.read(pid)
    prev = first
    samples = []
    for second in range(duration):
        tick(second)
        time.sleep(1)
        now = usage.read(pid)
        samples.append([round(100 * (now[1]-prev[1]) / (now[0]-prev[0]), 3), round(now[2], 1)])
        prev = now
    return dict(cpu=round(100 * (prev[1]-first[1]) / (prev[0]-first[0]), 3),
                footprint_mib=round(statistics.mean(row[1] for row in samples), 1),
                peak_mib=max(row[1] for row in samples),
                wakeups_per_s=round((prev[3]-first[3]) / (prev[0]-first[0]), 2),
                samples_cpu_mib=samples)


def stop_app(p, grace=10):
    """Stop the app this probe started (`p`, a Popen): terminate, then kill if it lingers.

    Only that pid is touched. Waits for it either way, so no zombie or stray window is left."""
    if p.poll() is not None:
        return
    p.terminate()
    try:
        p.wait(timeout=grace)
    except subprocess.TimeoutExpired:
        p.kill()
        p.wait()


def wait_for(check, timeout, description):
    start = time.monotonic()
    while not check():
        if time.monotonic() - start > timeout:
            raise RuntimeError(f'Timed out waiting for {description}')
        time.sleep(.05)
    return round(time.monotonic() - start, 3)


def wait_for_quiescence(usage, pid, description, threshold_pct=0.5, consecutive=5,
                        timeout=180, minimum=0, sleep=time.sleep, monotonic=time.monotonic):
    """Wait until CPU stays under `threshold_pct`% for `consecutive` 1 s samples.

    `minimum` seconds must elapse before quiescence can be declared (the sampled
    stable run keeps counting meanwhile, so a spike inside the minimum still resets
    it). Returns the seconds waited, rounded to 3 decimals. Raises RuntimeError past
    `timeout`, with the recent per-second CPU samples, so a window that never settles
    fails the run instead of being measured through.
    """
    start = monotonic()
    prev = usage.read(pid)
    stable = 0
    recent = []
    while True:
        sleep(1)
        now = usage.read(pid)
        dt = now[0] - prev[0]
        cpu = 100 * (now[1] - prev[1]) / dt if dt > 0 else 0.0
        prev = now
        recent.append(round(cpu, 3))
        recent = recent[-10:]
        stable = stable + 1 if cpu < threshold_pct else 0
        elapsed = monotonic() - start
        if elapsed >= minimum and stable >= consecutive:
            return round(elapsed, 3)
        if elapsed > timeout:
            raise RuntimeError(
                f'{description} did not settle within {timeout}s '
                f'(threshold {threshold_pct}% for {consecutive} consecutive seconds; '
                f'recent CPU% samples: {recent})')


def run(args, scene, work, helper, usage):
    # Through the shared launcher: secrets stay in memory in every profile, a
    # build without the switch is refused, a release binary needs --release-ok.
    args.binary = resolve_binary(args.binary, allow_release=args.release_ok)
    library, paths = fixture(work, scene, args.prefs)
    env = app_env(dict(os.environ, DELU_HOME=str(library), DELU_NO_TELEMETRY='1'))
    for key in ('DELU_FOLDERS', 'FDL_SCRIPT', 'FDL_FRAMES', 'FDL_NOBLINK', 'FDL_ANIMATE'):
        env.pop(key, None)
    start = time.monotonic()
    with (work / 'app.log').open('w') as log:
        p = subprocess.Popen([args.binary, '-ApplePersistenceIgnoreState', 'YES', *paths],
                             env=env, stdout=log, stderr=log)
        try:
            wait_for(lambda: p.poll() is None and windows(helper, p.pid)[0] > 0, 20, 'first window')
            launch = round(time.monotonic() - start, 3)
            def settle(state, minimum):
                return wait_for_quiescence(
                    usage, p.pid, f'{scene} {state}',
                    threshold_pct=args.settle_threshold_pct,
                    consecutive=args.settle_consecutive_seconds,
                    timeout=args.settle_timeout_seconds, minimum=minimum)
            visible_settle = settle('visible', args.warmup)
            def tick(i):
                if scene == 'burst' and i < 10:
                    (library / 'group-00' / f'new{i}.md').write_text('New note.\n')
            def report(state, duration, tick, settle_seconds):
                before = windows(helper, p.pid)
                values = measure(usage, p.pid, duration, tick)
                after = windows(helper, p.pid)
                print(json.dumps(dict(scene=scene, state=state, window_seconds=launch,
                                      settle_seconds=settle_seconds,
                                      window_before=before, window_after=after, **values)), flush=True)
            expected = 2 if scene == 'multi' else 1
            if windows(helper, p.pid)[0] != expected:
                raise RuntimeError(f'Expected {expected} visible windows for {scene}')
            report('visible', args.seconds, tick, visible_settle)
            if scene == 'stress':
                # Measure when the app has indexed an external change, independently of rendering.
                index, = library.glob('.delu/library/local/*/files.json')
                note = library / 'group-00' / 'external-probe.md'
                note.write_text('External writer.\n')
                def indexed(name):
                    return f'group-00/{name}'.encode() in index.read_bytes()
                added = wait_for(lambda: indexed(note.name), 15, 'external addition')
                moved = note.with_name('renamed-probe.md')
                note.rename(moved)
                renamed = wait_for(lambda: indexed(moved.name) and not indexed(note.name), 15, 'external rename')
                print(json.dumps(dict(scene=scene, added_seconds=added, renamed_seconds=renamed)), flush=True)
            if scene in ('short', 'large', 'stress', 'multi'):
                subprocess.run([helper, str(p.pid), 'hide'], check=True)
                wait_for(lambda: windows(helper, p.pid)[0] == 0, 5, 'hidden windows')
                hidden_settle = settle('hidden', 3)
                report('hidden', args.hidden_seconds, lambda _: None, hidden_settle)
        finally:
            stop_app(p)
            # The app's own output went to a temp file; put it in the step log (stderr) so nothing hides there.
            log.flush()
            tail = (work / 'app.log').read_text(errors='replace')[-2000:]
            print(f'--- app log, {scene}, tail ---\n{tail}', file=sys.stderr, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    parser.add_argument('--release-ok', action='store_true',
                        help='acknowledge a release binary (a named speed measurement)')
    parser.add_argument('scenes', choices=SCENES, nargs='+')
    parser.add_argument('--warmup', type=int, default=60,
                        help='minimum seconds before visible quiescence can be declared')
    parser.add_argument('--settle-threshold-pct', type=float, default=0.5,
                        help='CPU %% under which a 1 s sample counts as settled (default 0.5)')
    parser.add_argument('--settle-consecutive-seconds', type=int, default=5,
                        help='consecutive sub-threshold 1 s samples required to settle (default 5)')
    parser.add_argument('--settle-timeout-seconds', type=int, default=180,
                        help='cap on each settle wait; hitting it fails the run (default 180)')
    parser.add_argument('--seconds', type=int, default=30)
    parser.add_argument('--hidden-seconds', type=int, default=15)
    parser.add_argument('--prefs', type=json.loads, default={},
                        help='extra preferences.json keys as JSON (e.g. {"developer_mode": true})')
    args = parser.parse_args()
    # SIGTERM / SIGHUP unwind through run()'s finally, which stops the app this probe started.
    for s in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(s, lambda n, _f: sys.exit(128 + n))
    if (sys.platform != 'darwin' or min(args.seconds, args.hidden_seconds) < 1 or args.warmup < 0
            or args.settle_threshold_pct <= 0 or args.settle_consecutive_seconds < 1
            or args.settle_timeout_seconds < max(args.warmup, 3)):
        parser.error('Requires macOS, positive sampling intervals and a settle timeout '
                     'at least the warm-up minimum')
    args.binary = args.binary.resolve(strict=True)
    usage = Usage()
    with tempfile.TemporaryDirectory(prefix='delu-idle-') as temp:
        root = Path(temp)
        helper = root / 'windows'
        subprocess.run(['clang', '-fobjc-arc', '-framework', 'Cocoa', HERE / 'idle_window.m', '-o', helper], check=True)
        for i, scene in enumerate(args.scenes):
            run(args, scene, root / str(i), helper, usage)


if __name__ == '__main__':
    main()
