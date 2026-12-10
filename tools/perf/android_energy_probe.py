#!/usr/bin/env python3
"""Pixel energy per power rail for one scenario (idle, typing, scrolling, Check me).

Slice 1a of the profiling adoption (REPORT.html section 4/6): a Perfetto capture with the
full phone-trace.cfg -- timeline, 500 Hz callstacks, CPU frequency/idle, sched wakeups and
the android.power ODPM rails -- while the probe drives one stimulus, then trace_processor
SQL that turns the rail counters into energy (mJ) and average power (mW) per rail over the
stimulus window, plus time-weighted cpufreq and per-thread wakeups on the same clock.

Run it through the lease wrapper, never bare (the wrapper holds the Pixel lease with a
heartbeat and exports PIXEL_HOLDER_PID; every tap/text/swipe below goes through
scripts/pixel-lock.sh's pixel_input, which re-checks holder and foreground before sending):

    just pixel-energy typing            # or idle | scrolling | checkme

Scenarios (30 s captures unless noted; tap ~2 s in, device lag ~0.5 s, windows anchor at
the trace's first slice ts, as in android_frames_probe.py):
  idle      no stimulus; window 10-25 s (settled, screen on, demo library)
  typing    tap into the demo note, six `input text` bursts of ~40 words; window 4-20 s,
            plus the idle tail 22-30 s as a same-trace baseline
  scrolling tap into the note, repeated centre swipes; window 3-18 s, plus idle tail
  checkme   tap the phone dock's Check me pill, window 3-28 s (the config captures 30 s).
            The pill's coordinates are env-only (DELU_PROBE_CHECKME_X/Y): no probe-proven
            default exists, and a guessed tap on the owner's phone is worse than asking.
            A Check me run on a personal build spends the baked dev key's tokens (measured
            ~$0.003); that is the owner's call, made by running this scenario at all.

Output: one JSON line per window on stdout (the CI step scripts/pixel-perf.sh reads these
and warns) plus a human table on stdout. Traces land in --out (default
target/pixel-energy/<when>) and are not committed.

Phone rules honored: the lease heartbeat above; install -r only; KEYCODE_WAKEUP is the only
keyevent (a locked phone is an error, never an unlock attempt); every other input via
pixel_input; demo library only; the app is force-stopped at the end; nothing outside
app.delu.pad is touched.

Energy basis (measured in the spike, REPORT section 4): the battery counters sit constant
on USB (capacity pinned, batt.power_mw ~23 mW) while the ODPM rails show ~1.45 W during
typing, because the rails measure energy downstream of the battery. Rail counters are
cumulative uJ since boot, polled every 250 ms; a window's mJ is the summed per-poll delta
inside the window (boundary error at most one poll per rail) and mW is mJ / window seconds.
A device with no ODPM hardware reports no rails: the probe prints that and moves on.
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
CONFIG_REMOTE = "/data/misc/perfetto-configs/phone-trace.cfg"
TRACE_REMOTE = "/data/misc/perfetto-traces/delu-energy.pftrace"

NS = 1_000_000_000


def env_xy(name_x, name_y, default_x, default_y):
    return (
        int(os.environ.get(name_x, default_x)),
        int(os.environ.get(name_y, default_y)),
    )


# Same probe-proven Pixel coordinates as android_frames_probe.py.
TEXT_TAP = env_xy("DELU_PROBE_TEXT_X", "DELU_PROBE_TEXT_Y", 540, 900)
SCROLL_A = env_xy("DELU_PROBE_SCROLL_A_X", "DELU_PROBE_SCROLL_A_Y", 540, 1800)
SCROLL_B = env_xy("DELU_PROBE_SCROLL_B_X", "DELU_PROBE_SCROLL_B_Y", 540, 900)
# No default: see the module docstring (checkme).
CHECKME = (
    int(os.environ["DELU_PROBE_CHECKME_X"]),
    int(os.environ["DELU_PROBE_CHECKME_Y"]),
) if "DELU_PROBE_CHECKME_X" in os.environ and "DELU_PROBE_CHECKME_Y" in os.environ else None

BURST = "%s".join(["energy"] * 40)  # `input text` word separator is %s under adb shell


def adb(serial, *args, check=True, timeout=120):
    cmd = ["adb", "-s", serial, *args]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
    if check and r.returncode != 0:
        raise RuntimeError(f"{' '.join(cmd)} failed: {r.stderr.strip()}")
    return r


def shell(serial, *args, check=True, timeout=120):
    return adb(serial, "shell", *args, check=check, timeout=timeout)


def pixel_input(serial, *args):
    """One `adb shell input` through pixel-lock.sh's pixel_input guard.

    The guard re-reads the lease pidfile (holder must equal PIXEL_HOLDER_PID, exported by
    the wrapper that took the lease) and requires app.delu.pad to be the resumed activity;
    on any doubt it sends nothing and this raises."""
    lock_sh = REPO / "scripts" / "pixel-lock.sh"
    cmd = ["zsh", "-c", f'source "{lock_sh}"; pixel_input "$@"', "pixel-energy",
           serial, PACKAGE, *args]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
    if r.returncode != 0:
        raise RuntimeError(f"pixel_input {' '.join(args)} refused: {r.stderr.strip()}")


def check_lease(serial):
    """Refuse to drive the phone without the lease this process was granted."""
    holder_pid = os.environ.get("PIXEL_HOLDER_PID")
    if not holder_pid:
        raise RuntimeError(
            "PIXEL_HOLDER_PID is unset: run through `just pixel-energy <scenario>` "
            "(scripts/pixel-energy.sh holds the lease and exports it)")
    lock_dir = Path(os.environ.get(
        "DELU_PIXEL_LOCK_DIR") or f"{os.environ.get('TMPDIR', '/tmp')}/delu-pixel.lockdir")
    holder = (lock_dir / "pid").read_text().strip() if (lock_dir / "pid").exists() else ""
    if holder != holder_pid:
        raise RuntimeError(
            f"lease holder is {holder or 'none'}, expected {holder_pid}; "
            "take the lease with scripts/pixel-energy.sh (just pixel-energy)")


def wake(serial):
    """KEYCODE_WAKEUP only (the one keyevent the phone rules allow), then prove unlocked."""
    shell(serial, "input", "keyevent", "KEYCODE_WAKEUP", check=False)
    for _ in range(20):
        window_dump = shell(serial, "dumpsys", "window", check=False).stdout
        power_dump = shell(serial, "dumpsys", "power", check=False).stdout
        if "isKeyguardShowing=true" in window_dump:
            raise RuntimeError(
                "phone is locked (keyguard showing); unlock it and rerun -- "
                "the probe never tries to get past the lock screen")
        if "isKeyguardShowing=false" in window_dump and "mWakefulness=Awake" in power_dump:
            return
        time.sleep(0.5)
    raise RuntimeError("phone did not report awake+unlocked after KEYCODE_WAKEUP")


def force_stop(serial):
    shell(serial, "am", "force-stop", PACKAGE, check=False)


def start_app(serial):
    shell(serial, "am", "start", "-n", ACTIVITY)
    for _ in range(50):
        if shell(serial, "pidof", PACKAGE, check=False).stdout.strip():
            break
        time.sleep(0.2)
    time.sleep(2.0)  # first frame + opening fade, as the frames probe settles


def find_trace_processor():
    """Pinned trace_processor_shell, repo-local under target/tools (slice 1a).

    Order: $TRACE_PROCESSOR, an installed copy on PATH, target/tools/<binary>, the old
    ~/.cache copy if one is already there, else download the pinned build into
    target/tools (one-time, ~tens of MB; never a system install)."""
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
        # Framework pythons without a CA bundle fail verify here; curl (same pinned URL,
        # still a dev-only download) is the fallback, as in the frames probe.
        subprocess.run(["curl", "-fsSL", "-o", str(local), url], check=True)
    local.chmod(0o755)
    return str(local)


def tp_query(tp, trace, sql, tag):
    qfile = Path(trace).with_suffix(f".{tag}.sql")
    qfile.write_text(sql)
    try:
        r = subprocess.run([tp, "-q", str(qfile), str(trace)],
                           capture_output=True, text=True, timeout=300)
    finally:
        qfile.unlink(missing_ok=True)
    if r.returncode != 0:
        raise RuntimeError(f"trace_processor ({tag}) failed: {r.stderr[-1500:]}")
    rows = list(csv.reader(io.StringIO(r.stdout)))
    if not rows:
        return []
    header, body = rows[0], rows[1:]
    return [dict(zip(header, row)) for row in body if row]


def trace_start(tp, trace):
    """Earliest slice timestamp: the capture's own start (frames probe method)."""
    rows = tp_query(tp, trace, "SELECT min(ts) AS ts FROM slice;", "start")
    return int(rows[0]["ts"])


def rails_in_window(tp, trace, lo, hi):
    """Per-rail mJ and average mW over [lo, hi): summed counter deltas (uJ -> mJ)."""
    window_s = (hi - lo) / NS
    return tp_query(
        tp, trace,
        "INCLUDE PERFETTO MODULE android.power_rails;\n"
        "SELECT power_rail_name AS rail, "
        "SUM(energy_delta) / 1000.0 AS energy_mj, "
        f"SUM(energy_delta) / 1000.0 / {window_s:.6f} AS avg_mw "
        "FROM android_power_rails_counters "
        f"WHERE ts >= {lo} AND ts < {hi} "
        "GROUP BY rail ORDER BY energy_mj DESC;",
        "rails")


def cpufreq_in_window(tp, trace, lo, hi):
    """Time-weighted average cpufreq (MHz) per CPU over [lo, hi), from cpufreq counters."""
    return tp_query(
        tp, trace,
        "WITH c AS ("
        " SELECT t.cpu AS cpu, c.ts AS ts, c.value AS value,"
        " LEAD(c.ts) OVER (PARTITION BY t.cpu ORDER BY c.ts) AS next_ts"
        " FROM counter c JOIN cpu_counter_track t ON c.track_id = t.id"
        " WHERE t.name = 'cpufreq')"
        " SELECT cpu,"
        f" SUM(value * (MIN(COALESCE(next_ts, {hi}), {hi}) - MAX(ts, {lo})))"
        f" / ({hi} - {lo}) / 1000.0 AS avg_mhz"
        " FROM c"
        f" WHERE ts < {hi} AND COALESCE(next_ts, {hi}) > {lo}"
        " GROUP BY cpu ORDER BY cpu;",
        "freq")


def wakeups_in_window(tp, trace, lo, hi):
    """Runnable transitions (wake proxy) and running time per app thread in [lo, hi)."""
    return tp_query(
        tp, trace,
        "SELECT t.name AS thread, "
        "SUM(CASE WHEN ts.state = 'R' THEN 1 ELSE 0 END) AS wakeups, "
        "SUM(CASE WHEN ts.state = 'Running' AND ts.dur > 0 THEN ts.dur ELSE 0 END) / 1e6 AS running_ms "
        "FROM thread_state ts JOIN thread t USING (utid) JOIN process p USING (upid) "
        f"WHERE p.name = '{PACKAGE}' AND ts.ts >= {lo} AND ts.ts < {hi} "
        "GROUP BY thread ORDER BY wakeups DESC LIMIT 10;",
        "wakeups")


def analyse_window(tp, trace, scenario, label, lo_s, hi_s, t0):
    lo, hi = t0 + int(lo_s * NS), t0 + int(hi_s * NS)
    rails = [
        {"rail": r["rail"], "energy_mj": round(float(r["energy_mj"]), 1),
         "avg_mw": round(float(r["avg_mw"]), 1)}
        for r in rails_in_window(tp, trace, lo, hi)
    ]
    result = {
        "scenario": scenario,
        "window": label,
        "window_s": hi_s - lo_s,
        "rails": rails,
        "total_mw": round(sum(r["avg_mw"] for r in rails), 1) if rails else None,
        "cpufreq_mhz": {r["cpu"]: round(float(r["avg_mhz"])) for r in cpufreq_in_window(tp, trace, lo, hi)},
        "wakeups_top": [
            {"thread": r["thread"], "wakeups": int(r["wakeups"]),
             "running_ms": round(float(r["running_ms"]))}
            for r in wakeups_in_window(tp, trace, lo, hi)
        ],
        "trace": str(trace),
    }
    print(f"energy {scenario} {label} ({result['window_s']:.0f} s):", flush=True)
    if rails:
        for r in rails:
            print(f"  {r['rail']:<28} {r['energy_mj']:>9.1f} mJ  {r['avg_mw']:>8.1f} mW", flush=True)
        print(f"  {'TOTAL (listed rails)':<28} {'':>9}  {result['total_mw']:>8.1f} mW", flush=True)
    else:
        print("  no power rails reported by this device (ODPM absent?); "
              "battery counters alone cannot price a USB-charged window", flush=True)
    if result["cpufreq_mhz"]:
        freq = " ".join(f"cpu{c} {mhz} MHz" for c, mhz in result["cpufreq_mhz"].items())
        print(f"  cpufreq avg: {freq}", flush=True)
    if result["wakeups_top"]:
        top = result["wakeups_top"][0]
        print(f"  wakeups (runnable): busiest {top['thread']} x{top['wakeups']} "
              f"({top['running_ms']} ms running)", flush=True)
    print(json.dumps(result), flush=True)
    return result


def capture(serial, out_path, seconds):
    """Start the full phone-trace.cfg capture on-device; stimulus happens around this."""
    shell(serial, "rm", "-f", TRACE_REMOTE, check=False)
    return subprocess.Popen(
        ["adb", "-s", serial, "shell",
         f"perfetto --txt -c {CONFIG_REMOTE} -o {TRACE_REMOTE}"],

        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


def finish_capture(serial, proc, out_path):
    out, _ = proc.communicate(timeout=300)
    if proc.returncode != 0:
        raise RuntimeError(f"perfetto failed: {out[-2000:]}")
    adb(serial, "pull", TRACE_REMOTE, str(out_path), timeout=180)
    shell(serial, "rm", "-f", TRACE_REMOTE, check=False)



# Scenario timelines: (capture seconds, [(window label, lo s, hi s), ...]) and the stimulus
# driver run while the capture runs. Tap-out at ~2 s absorbs the ~0.5 s device-side start
# lag the frames probe measured; every window below starts after its stimulus begins.
def drive_typing(serial):
    time.sleep(2.0)
    pixel_input(serial, "tap", str(TEXT_TAP[0]), str(TEXT_TAP[1]))
    time.sleep(2.0)
    for _ in range(6):
        pixel_input(serial, "text", BURST)
        time.sleep(2.5)


def drive_scrolling(serial):
    time.sleep(2.0)
    pixel_input(serial, "tap", str(TEXT_TAP[0]), str(TEXT_TAP[1]))
    time.sleep(1.0)
    for _ in range(10):
        pixel_input(serial, "swipe", str(SCROLL_A[0]), str(SCROLL_A[1]),
                    str(SCROLL_B[0]), str(SCROLL_B[1]), "300")
        time.sleep(1.2)


def drive_checkme(serial):
    if CHECKME is None:
        raise RuntimeError(
            "checkme needs probe-proven tap coordinates: set DELU_PROBE_CHECKME_X/Y "
            "(Pixel 1080x2400) to the phone dock's Check me pill first")
    time.sleep(3.0)
    pixel_input(serial, "tap", str(CHECKME[0]), str(CHECKME[1]))


SCENARIOS = {
    "idle": (30, [("idle", 10, 25)], lambda serial: None),
    "typing": (30, [("typing", 4, 20), ("idle-tail", 22, 30)], drive_typing),
    "scrolling": (30, [("scrolling", 3, 18), ("idle-tail", 22, 30)], drive_scrolling),
    "checkme": (30, [("checkme", 3, 28)], drive_checkme),
}


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--scenario", choices=list(SCENARIOS), required=True)
    ap.add_argument("--apk", type=Path, help="personal APK to install -r (skipped if omitted)")
    ap.add_argument("--serial", default=os.environ.get("ADB_SERIAL", "YOUR_PIXEL_SERIAL"))
    ap.add_argument("--out", type=Path, default=None)
    ap.add_argument("--skip-install", action="store_true")
    args = ap.parse_args()

    try:
        check_lease(args.serial)
        wake(args.serial)
    except RuntimeError as e:
        print(f"pixel energy: {e}", file=sys.stderr)
        return 2
    if args.scenario == "checkme" and CHECKME is None:
        print("pixel energy: checkme needs DELU_PROBE_CHECKME_X/Y (probe-proven tap "
              "coordinates for the dock's Check me pill)", file=sys.stderr)
        return 2

    if args.apk and not args.skip_install:
        adb(args.serial, "install", "-r", str(args.apk), timeout=600)
    tp = find_trace_processor()
    out_dir = args.out or (REPO / "target" / "pixel-energy" / time.strftime("%Y%m%d-%H%M%S"))
    out_dir.mkdir(parents=True, exist_ok=True)
    trace = out_dir / f"{args.scenario}.pftrace"
    seconds, windows, drive = SCENARIOS[args.scenario]
    try:
        force_stop(args.serial)
        start_app(args.serial)
        adb(args.serial, "push", str(HERE / "phone-trace.cfg"), CONFIG_REMOTE, timeout=120)
        proc = capture(args.serial, trace, seconds)
        try:
            drive(args.serial)
        finally:
            finish_capture(args.serial, proc, trace)
        time.sleep(1.0)
        t0 = trace_start(tp, trace)
        for label, lo_s, hi_s in windows:
            analyse_window(tp, trace, args.scenario, label, lo_s, hi_s, t0)
    finally:
        force_stop(args.serial)
    return 0


if __name__ == "__main__":
    sys.exit(main())
