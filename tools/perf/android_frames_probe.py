#!/usr/bin/env python3
"""Android navigation frames on the Pixel: cold/warm drawer open and note switch.

The probe that fails on the pre-fix build and guards the fix (docs/plans/
android-frames-rootcause.md, internal-notes/android-frames-rootcause-spec.md):
cold drawer open paid a synchronous IME-dismiss Binder sleep plus the first
drawer build in its first frames; a note switch paid a full editor rebuild on
every caret blink. Budgets (cicd/budgets.json): worst navigation frame
<= 33.3 ms; no blink frame over 10 ms while idle after a switch.

The `scrub` case (history-scrub slice 3, run via scripts/pixel-scrub-check.sh,
not part of `all`): editor -> more menu -> note sheet History tab -> a
version row, then a long swipe along the compact banner's version track
under perfetto; the worst frame of the swipe must stay within the same
33.3 ms budget. Stage screencaps land beside each trace for calibration.
Coordinates are DELU_PROBE_SCRUB_* (defaults estimated from the layout;
calibrate from the stage shots on the first run).

Method, per case and run: install -r the personal build once, force-stop,
launch the demo library, settle, start a Perfetto light-mode capture
(`-a app.delu.pad`, so the app's gpui.* ATrace slices record), tap, pull the
trace, and read gpui.frame + the following gpui.present on android_main with
trace_processor. The tap lands ~1 s into the capture; the trace's own first
timestamp anchors the windows. Traces land in --out (never in the repo tree
outside internal-notes/frames-fix by default) and are not committed.

Phone rules honored: install -r only, no settings changes, KEYCODE_WAKEUP
only (a locked phone is an error, never a pass attempt), demo library only,
app force-stopped at the end. Every tap goes through
`scripts/pixel-lock.sh pixel_input` (ownership + foreground guard; needs
PIXEL_HOLDER_PID naming the lease holder in the environment, which
scripts/pixel-perf.sh exports) and fails the run when refused.

Example (baseline numbers want the pre-fix APK):
    python3 tools/perf/android_frames_probe.py --apk target/android/<personal>.apk \
        --case all --runs 3 --out internal-notes/frames-fix/probe-after

Coordinates are the Pixel 7's (1080x2400) from the root-cause captures; every
one is overridable from the environment (DELU_PROBE_TOGGLE_X, ..._Y,
DELU_PROBE_TEXT_X/Y, DELU_PROBE_ROW_A_X/Y, DELU_PROBE_ROW_B_X/Y). The two
switch rows alternate so each run opens a different note than the last.
"""
import argparse
import csv
import io
import json
import os
import platform
import shutil
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
PACKAGE = "app.delu.pad"
ACTIVITY = "app.delu.pad/.MainActivity"
TRACE_PROCESSOR_VERSION = "v59.1"
BUDGET_MS = 33.3
BLINK_BUDGET_MS = 10.0
CATEGORIES = "gfx view input sched freq idle am wm"


def env_xy(name_x, name_y, default_x, default_y):
    return (
        int(os.environ.get(name_x, default_x)),
        int(os.environ.get(name_y, default_y)),
    )


# The drawer reveals the current note at ~995 px on open, rows pitch ~161 px:
# ROW_A is the row below it, ROW_B the row above, so alternating always
# switches notes (tapping the revealed current row switches nothing).
TOGGLE = env_xy("DELU_PROBE_TOGGLE_X", "DELU_PROBE_TOGGLE_Y", 58, 203)
TEXT_TAP = env_xy("DELU_PROBE_TEXT_X", "DELU_PROBE_TEXT_Y", 540, 900)
ROW_A = env_xy("DELU_PROBE_ROW_A_X", "DELU_PROBE_ROW_A_Y", 300, 1159)
ROW_B = env_xy("DELU_PROBE_ROW_B_X", "DELU_PROBE_ROW_B_Y", 300, 837)
SCRIM = env_xy("DELU_PROBE_SCRIM_X", "DELU_PROBE_SCRIM_Y", 950, 1200)

# Slice 3 (history scrub): editor -> more menu -> note sheet History tab ->
# a version row (opens the preview + compact banner track), then a swipe
# along the track. Defaults are layout estimates in device px (1080 wide,
# ~2.625x); calibrate from the stage screencaps this case saves, then pass
# DELU_PROBE_SCRUB_* overrides on the next run.
SCRUB_MORE = env_xy("DELU_PROBE_SCRUB_MORE_X", "DELU_PROBE_SCRUB_MORE_Y", 1025, 137)
SCRUB_TAB = env_xy("DELU_PROBE_SCRUB_TAB_X", "DELU_PROBE_SCRUB_TAB_Y", 540, 2050)
SCRUB_ROW = env_xy("DELU_PROBE_SCRUB_ROW_X", "DELU_PROBE_SCRUB_ROW_Y", 540, 2200)
SCRUB_TRACK_Y = int(os.environ.get("DELU_PROBE_SCRUB_TRACK_Y", 483))
SCRUB_TRACK_X0 = int(os.environ.get("DELU_PROBE_SCRUB_TRACK_X0", 60))
SCRUB_TRACK_X1 = int(os.environ.get("DELU_PROBE_SCRUB_TRACK_X1", 963))


class Phone:
    def __init__(self, serial):
        self.serial = serial

    def adb(self, *args, check=True, timeout=60):
        cmd = ["adb", "-s", self.serial, *args]
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        if check and r.returncode != 0:
            raise RuntimeError(f"{' '.join(cmd)} failed: {r.stderr.strip()}")
        return r

    def shell(self, *args, check=True, timeout=60):
        return self.adb("shell", *args, check=check, timeout=timeout)

    def wake(self):
        self.shell("input", "keyevent", "KEYCODE_WAKEUP")
        time.sleep(0.5)
        out = self.shell("dumpsys", "window", "policy").stdout
        if "mIsShowing=true" in out or "showing=true" in out.split("KeyguardServiceDelegate")[-1]:
            raise RuntimeError(
                "phone is locked (keyguard showing); unlock it and rerun -- "
                "the probe never tries to get past the lock screen"
            )

    def pixel_input(self, *args):
        # Guarded adb input (protocol amendment 2026-12-11): the lock
        # script's pixel_input sends nothing unless the pid file still
        # names PIXEL_HOLDER_PID and PACKAGE is the resumed activity.
        cmd = [str(REPO / "scripts" / "pixel-lock.sh"), "pixel_input",
               self.serial, PACKAGE, *args]
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
        if r.returncode != 0:
            raise RuntimeError(
                f"{' '.join(cmd)} refused: {r.stderr.strip() or r.stdout.strip()}"
            )

    def tap(self, xy):
        self.pixel_input("tap", str(xy[0]), str(xy[1]))

    def swipe(self, x0, y, x1, ms=1800):
        self.pixel_input("swipe", str(x0), str(y), str(x1), str(y), str(ms))

    def screencap(self, path):
        # Observe-only (the app's own surface while it is foreground):
        # stage shots so tap coordinates can be calibrated on a first run.
        r = subprocess.run(
            ["adb", "-s", self.serial, "exec-out", "screencap", "-p"],
            capture_output=True,
            timeout=60,
        )
        if r.returncode != 0:
            raise RuntimeError(f"screencap failed: {r.stderr[-500:]!r}")
        Path(path).write_bytes(r.stdout)

    def force_stop(self):
        self.shell("am", "force-stop", PACKAGE, check=False)

    def start_app(self):
        self.shell("am", "start", "-n", ACTIVITY)
        # First frame: poll the pid, then give the note its opening fade.
        for _ in range(50):
            pid = self.shell("pidof", PACKAGE, check=False).stdout.strip()
            if pid:
                break
            time.sleep(0.2)
        time.sleep(2.0)

    def capture(self, out_path, seconds, tap_at, tap_xy, extra_taps=()):
        """Perfetto light mode on-device; one tap `tap_at` seconds in.

        Returns the trace's first timestamp (ns) once pulled. extra_taps are
        (delay_seconds_from_tap, xy) pairs fired after the main tap."""
        remote = "/data/misc/perfetto-traces/delu-frames.pftrace"
        self.shell("rm", "-f", remote, check=False)
        proc = subprocess.Popen(
            ["adb", "-s", self.serial, "shell",
             f"perfetto -a {PACKAGE} -t {int(seconds * 1000)}ms -b 64mb "
             f"-o {remote} {CATEGORIES}"],
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
        time.sleep(tap_at)
        self.tap(tap_xy)
        for delay, xy in extra_taps:
            time.sleep(delay)
            self.tap(xy)
        out, _ = proc.communicate(timeout=seconds + 60)
        if proc.returncode != 0:
            raise RuntimeError(f"perfetto failed: {out[-2000:]}")
        self.adb("pull", remote, str(out_path), timeout=120)
        self.shell("rm", "-f", remote, check=False)
        return out_path

    def capture_swipe(self, out_path, seconds, tap_at, x0, y, x1, ms=1800):
        """Perfetto capture while one long swipe runs across the track."""
        remote = "/data/misc/perfetto-traces/delu-frames.pftrace"
        self.shell("rm", "-f", remote, check=False)
        proc = subprocess.Popen(
            ["adb", "-s", self.serial, "shell",
             f"perfetto -a {PACKAGE} -t {int(seconds * 1000)}ms -b 64mb "
             f"-o {remote} {CATEGORIES}"],
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
        time.sleep(tap_at)
        self.swipe(x0, y, x1, ms)
        out, _ = proc.communicate(timeout=seconds + 60)
        if proc.returncode != 0:
            raise RuntimeError(f"perfetto failed: {out[-2000:]}")
        self.adb("pull", remote, str(out_path), timeout=120)
        self.shell("rm", "-f", remote, check=False)
        return out_path



def find_trace_processor():
    # Pinned v59.1, repo-local under target/tools (slice 1a; the energy probe shares the
    # location). Order: $TRACE_PROCESSOR, PATH, target/tools, the old ~/.cache copy if one
    # is already there, else download the pinned build into target/tools.
    for cand in (os.environ.get("TRACE_PROCESSOR"), shutil.which("trace_processor_shell")):
        if cand and Path(cand).exists():
            return cand
    local = REPO / "target" / "tools" / "trace_processor_shell"
    if local.exists():
        return str(local)
    cache = Path.home() / ".cache" / "delu-pad" / "perfetto" / f"trace_processor_shell-{TRACE_PROCESSOR_VERSION}"
    if cache.exists():
        return str(cache)
    machine = platform.machine().lower()
    osname = {"darwin": "mac", "linux": "linux"}.get(platform.system().lower(), "mac")
    arch = "arm64" if machine in ("arm64", "aarch64") else "amd64"
    url = (
        "https://commondatastorage.googleapis.com/perfetto-luci-artifacts/"
        f"{TRACE_PROCESSOR_VERSION}/{osname}-{arch}/trace_processor_shell"
    )
    local.parent.mkdir(parents=True, exist_ok=True)
    print(f"trace_processor_shell: downloading pinned {TRACE_PROCESSOR_VERSION} to {local}", file=sys.stderr)
    try:
        urllib.request.urlretrieve(url, local)
    except Exception:
        # Framework pythons without a CA bundle fail verify here; curl
        # (the same pinned URL, still a dev-only download) is the fallback.
        subprocess.run(["curl", "-fsSL", "-o", str(local), url], check=True)
    local.chmod(0o755)
    return str(local)


def tp_query(tp, trace, sql):
    qfile = Path(trace).with_suffix(".sql")
    qfile.write_text(sql)
    try:
        r = subprocess.run([tp, "-q", str(qfile), str(trace)],
                           capture_output=True, text=True, timeout=300)
    finally:
        qfile.unlink(missing_ok=True)
    if r.returncode != 0:
        raise RuntimeError(f"trace_processor failed: {r.stderr[-1500:]}")
    rows = list(csv.reader(io.StringIO(r.stdout)))
    if not rows:
        return []
    header, body = rows[0], rows[1:]
    return [dict(zip(header, row)) for row in body if row]


def trace_start(tp, trace):
    """Earliest slice timestamp in the trace: the capture's own start, which
    the tap timing is anchored to (the first frame lags an idle app by up to
    a blink period and would shift every window)."""
    rows = tp_query(tp, trace, "SELECT min(ts) AS ts FROM slice;")
    return int(rows[0]["ts"])


def frames(tp, trace):
    """All gpui.frame slices on android_main with the following gpui.present.

    A frame's cost is draw + present (the HUD's worst frame). Slices arrive
    as (ts, dur) ns; present is the first gpui.present starting at or after
    the frame's end on the same thread."""
    rows = tp_query(
        tp, trace,
        "SELECT s.name, s.ts, s.dur FROM slice s "
        "JOIN thread_track tt ON s.track_id = tt.id JOIN thread t ON tt.utid = t.utid "
        "WHERE t.name = 'android_main' AND s.name IN ('gpui.frame', 'gpui.present') "
        "ORDER BY s.ts;",
    )
    out, presents = [], []
    for row in rows:
        ts, dur = int(row["ts"]), int(row["dur"])
        if row["name"] == "gpui.present":
            presents.append((ts, dur))
        else:
            out.append({"ts": ts, "dur": dur, "present": 0})
    for f in out:
        end = f["ts"] + f["dur"]
        for pts, pdur in presents:
            if pts >= end:
                if pts - end <= 100_000_000:  # present follows within 100 ms
                    f["present"] = pdur
                break
    return out


def worst_in(fs, lo_ns, hi_ns):
    sel = [f for f in fs if lo_ns <= f["ts"] < hi_ns]
    if not sel:
        return None
    return max((f["dur"] + f["present"]) / 1e6 for f in sel)


def p95_in(fs, lo_ns, hi_ns):
    sel = sorted((f["dur"] + f["present"]) / 1e6 for f in fs if lo_ns <= f["ts"] < hi_ns)
    if not sel:
        return None
    return sel[min(len(sel) - 1, int(0.95 * len(sel)))]

def analyse(tp, trace, kind):
    fs = frames(tp, trace)
    if not fs:
        raise RuntimeError(f"no gpui.frame slices in {trace} (app slices off? need -a {PACKAGE})")
    t0 = trace_start(tp, trace)
    # The tap is issued 2 s after the capture command; the device starts
    # recording up to ~0.5 s after that command, so the tap lands at
    # t0+1.5 s +/- 0.3 s (measured). The window opens at t0+1.0 s: at most a
    # blink frame or two precede the tap, each cheaper than the budget, so
    # they cannot false-fail the navigation assertion.
    # Scrub: the swipe starts with the tap slot (t0+~1.5 s) and runs ~1.8 s,
    # so its frames need the wider window to t0+4.5 s.
    hi_ns = t0 + (4_500_000_000 if kind == "scrub" else 3_000_000_000)
    worst = worst_in(fs, t0 + 1_000_000_000, hi_ns)
    p95 = p95_in(fs, t0 + 1_000_000_000, hi_ns)
    result = {"worst_ms": worst, "p95_ms": p95, "frames": len(fs)}
    if kind == "switch":
        # Idle tail (capture is 8 s, tap at t0+~1.5 s): frames after t0+5 s
        # are caret blinks on the switched-to note.
        result["blink_worst_ms"] = worst_in(fs, t0 + 5_000_000_000, t0 + 10_000_000_000)
        # The spec's blink assertion is on the draw frame (gpui.frame)
        # alone; present is reported separately in blink_worst_ms.
        draw = [f["dur"] / 1e6 for f in fs if t0 + 5_000_000_000 <= f["ts"] < t0 + 10_000_000_000]
        result["blink_draw_worst_ms"] = max(draw) if draw else None
    return result


def run_case(phone, tp, case, run_ix, out_dir):
    trace = out_dir / f"{case}{run_ix + 1}.pftrace"
    phone.force_stop()
    phone.start_app()
    if case == "cold":
        # IME live, then the toggle: the cold dismiss is the point.
        phone.tap(TEXT_TAP)
        time.sleep(1.5)
        phone.capture(trace, seconds=6, tap_at=2.0, tap_xy=TOGGLE)
    elif case == "warm":
        phone.tap(TEXT_TAP)
        time.sleep(1.0)
        phone.tap(TOGGLE)  # warm the drawer once
        time.sleep(1.5)
        phone.tap(SCRIM)   # close it
        time.sleep(1.5)
        phone.capture(trace, seconds=6, tap_at=2.0, tap_xy=TOGGLE)
    elif case == "switch":
        phone.tap(TOGGLE)  # warm drawer open, untraced
        time.sleep(1.5)
        row = ROW_A if run_ix % 2 == 0 else ROW_B
        phone.capture(trace, seconds=8, tap_at=2.0, tap_xy=row)
    elif case == "scrub":
        # Editor -> more menu -> note sheet History tab -> a version row
        # (opens the preview + compact banner track), then a long swipe
        # along the track under perfetto. Stage screencaps land beside the
        # trace so tap coordinates can be calibrated on the first run.
        phone.tap(TEXT_TAP)
        time.sleep(1.5)
        phone.tap(SCRUB_MORE)
        time.sleep(1.2)
        phone.screencap(out_dir / f"scrub{run_ix + 1}-menu.png")
        phone.tap(SCRUB_TAB)
        time.sleep(1.2)
        phone.screencap(out_dir / f"scrub{run_ix + 1}-history.png")
        phone.tap(SCRUB_ROW)
        time.sleep(1.5)
        phone.screencap(out_dir / f"scrub{run_ix + 1}-banner.png")
        phone.capture_swipe(
            trace, seconds=8, tap_at=2.0,
            x0=SCRUB_TRACK_X0, y=SCRUB_TRACK_Y, x1=SCRUB_TRACK_X1, ms=1800,
        )
    else:
        raise ValueError(case)
    time.sleep(1.0)
    phone.force_stop()
    return {"case": case, "run": run_ix + 1, "trace": str(trace), **analyse(tp, trace, case)}


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--apk", type=Path, help="personal APK to install -r (skipped if omitted)")
    ap.add_argument("--serial", default=os.environ.get("ADB_SERIAL", "YOUR_PIXEL_SERIAL"))
    ap.add_argument("--case", choices=["cold", "warm", "switch", "scrub", "all"], default="all")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--out", type=Path, default=REPO / "internal-notes/frames-fix/probe")
    ap.add_argument("--skip-install", action="store_true")
    args = ap.parse_args()

    phone = Phone(args.serial)
    phone.wake()
    if args.apk and not args.skip_install:
        phone.adb("install", "-r", str(args.apk), timeout=600)
    tp = find_trace_processor()
    args.out.mkdir(parents=True, exist_ok=True)

    cases = ["cold", "warm", "switch"] if args.case == "all" else [args.case]
    results = []
    try:
        for case in cases:
            for i in range(args.runs):
                r = run_case(phone, tp, case, i, args.out)
                results.append(r)
                print(json.dumps(r), flush=True)
    finally:
        phone.force_stop()

    ok = True
    for r in results:
        if r["worst_ms"] is None or r["worst_ms"] > BUDGET_MS:
            ok = False
            print(f"FAIL {r['case']} run {r['run']}: worst {r['worst_ms']} ms > {BUDGET_MS} ms", file=sys.stderr)
        if r["case"] == "switch" and (r.get("blink_draw_worst_ms") or 0) > BLINK_BUDGET_MS:
            ok = False
            print(f"FAIL switch run {r['run']}: blink draw worst {r.get('blink_draw_worst_ms')} ms > {BLINK_BUDGET_MS} ms", file=sys.stderr)
    print("PROBE " + ("PASS" if ok else "FAIL"))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
