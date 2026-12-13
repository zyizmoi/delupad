#!/usr/bin/env python3
"""Real-pacing frame probe for macOS: present intervals and frame costs per scenario, on the
visible window the display link actually paces (the `bench` harness draws synchronously instead,
so it measures CPU cost only, never the cadence).

    python3 tools/perf/fps_probe.py target/release/delu-pad [--seconds-scale N]

The binary needs `--features devtools,perf-hud` (the script driver and the Perf HUD frame ring
the `frames` step reads). It replays tools/harness/run.py with FDL_NOPARK=1 (the window stays on
screen, on the host's ProMotion display), developer mode on in a scratch library, and the
devtools `sleep`/`pace`/`frames` steps: `framesreset` before each scenario, `frames <label>`
after it. Output: $PERF_OUT/fps.json (default perf-results/fps-<run>) plus a table on stdout.

Read the `iv` figures only for continuous scenarios (wheel, fling, drag, resize): there a present
interval over 1.5 budgets is a skipped vsync. For typing and the caret blink the presents are
input-paced, so judge those by `cost` (draw+present) and `input` (input-to-paint) instead.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
FRAMES = re.compile(r"^devtools: frames (?P<label>\S+) (?P<rest>.*)$", re.M)
NUM = re.compile(r"(?P<key>budget|refresh) (?P<val>[\d.]+|assumed60)")
STAT = re.compile(r"(?P<where>iv|cost|present|input) (?:\[)?p50 (?P<p50>[\d.]+|-) p95 (?P<p95>[\d.]+|-) p99 (?P<p99>[\d.]+|-) max (?P<max>[\d.]+|-)")


def scenario_script():
    lines = [
        "resize 1440 800",
        "sleep 3000",
        # a scripted window is never key/active, and GPUI throttles an inactive window's
        # frames to 33 ms; make it key so the probe measures the focused app the owner runs
        "activate",
        # open the realistic long note and settle
        "key cmd-k",
        "type Perf Scroll Note",
        "sleep 600",
        "key enter",
        "sleep 3000",
        "shot fps-open-scroll",
        "click 700 300",
        "key end",
        "sleep 500",
        # idle with the caret blinking: presents are the blink's, ~500 ms apart
        "framesreset",
        "sleep 6000",
        "frames idle-blink",
        # typing a short run into the short-ish note, one key every 80 ms
        "framesreset",
        "pace 80 40 type a",
        "sleep 300",
        "frames typing-short",
        # continuous wheel scroll: events every 8 ms for 1.6 s
        "framesreset",
        "pace 8 200 wheel 900 500 24",
        "sleep 600",
        "frames wheel-scroll",
        "shot fps-wheel",
        # one big wheel event (the fling decel is the list's own animation, if any)
        "framesreset",
        "wheel 900 500 1200",
        "sleep 3000",
        "frames fling-bigwheel",
        # sidebar wheel scroll (the Wide layout's desktop sidebar at 1440)
        "framesreset",
        "move 120 400",
        "sleep 200",
        "pace 8 150 wheel 120 400 -30",
        "sleep 500",
        "frames sidebar-wheel",
        # the sidebar toggle's 300 ms slide (the owner's fps 73.9 anecdote in PERFORMANCE.md)
        "framesreset",
        "key cmd-alt-b",
        "sleep 1500",
        "frames sidebar-toggle",
        "framesreset",
        "key cmd-alt-b",
        "sleep 1500",
        "frames sidebar-toggle-back",
        # typing at the end of the 1,000,000-character note
        "key cmd-k",
        "type Perf Million",
        "sleep 600",
        "key enter",
        "sleep 3000",
        "click 700 300",
        "key end",
        "sleep 500",
        "framesreset",
        "pace 80 40 type a",
        "sleep 300",
        "frames typing-million",
        # continuous wheel scroll in the million-character note
        "key cmd-up",
        "sleep 800",
        "framesreset",
        "pace 8 200 wheel 900 500 24",
        "sleep 600",
        "frames wheel-million",
        # block drag glide at 1280x800 (the block-drag.txt geometry, paced instead of benched)
        "resize 1280 800",
        "sleep 1500",
        "key cmd-k",
        "type Perf Million",
        "sleep 600",
        "key enter",
        "sleep 2500",
        "move 450 233",
        "sleep 400",
        "down 355 233",
        "dragby 0 3",
        "dragby 0 3",
        "sleep 300",
        "framesreset",
        "pace 16 60 dragto 355 {233..713}",
        "sleep 800",
        "frames block-drag-glide",
        "up 355 713",
        "key escape",
        "sleep 500",
        "resize 1440 800",
        "sleep 1500",
        # Connections open/close (graph built when a note was opened)
        "key cmd-k",
        "type Connections of this note",
        "sleep 500",
        "framesreset",
        "key enter",
        "sleep 3000",
        "shot fps-connections",
        "frames connections-open",
        "framesreset",
        "key escape",
        "sleep 1500",
        "frames connections-close",
        # Graph: wheel zoom, then a paced pan drag
        "key cmd-k",
        "type Open graph",
        "sleep 500",
        "framesreset",
        "key enter",
        "sleep 5000",
        "shot fps-graph",
        "frames graph-open",
        "framesreset",
        "pace 8 120 wheel 700 400 6",
        "sleep 400",
        "frames graph-wheel",
        "down 700 420",
        "sleep 300",
        "framesreset",
        "pace 16 60 dragto {700..400} {420..320}",
        "sleep 600",
        "frames graph-drag",
        "up 400 320",
        "key escape",
        "sleep 1500",
        # Settings open/close
        "key cmd-k",
        "type Open settings",
        "sleep 500",
        "framesreset",
        "key enter",
        "sleep 2500",
        "shot fps-settings",
        "frames settings-open",
        "framesreset",
        "key escape",
        "sleep 1200",
        "frames settings-close",
        # resize sweeps (the rewrap glide), in a document again
        "key escape",
        "sleep 1000",
        "key cmd-k",
        "type Perf Scroll Note",
        "sleep 600",
        "key enter",
        "sleep 2500",
        "framesreset",
        "pace 16 60 resize {1440..900} 800",
        "sleep 800",
        "frames resize-glide",
        "framesreset",
        "pace 16 60 resize {900..1440} 800",
        "sleep 800",
        "frames resize-back",
    ]
    # Re-activate before each scenario: anything (a screenshot capture, another app on this
    # machine) can resign the window key mid-probe, and an inactive window's frames are
    # throttled to 33 ms by GPUI, which would hide the real cadence.
    expanded = []
    for line in lines:
        if line == "framesreset":
            expanded.append("activate")
        expanded.append(line)
    return "\n".join(expanded) + "\n"


def library(tmp):
    gen = os.path.join(HERE, "gen_library.py")
    lib = os.path.join(tmp, "library")
    subprocess.run([sys.executable, gen, "--vault", "2000", lib], check=True)
    subprocess.run([sys.executable, gen, "--md", lib], check=True)
    with open(os.path.join(lib, "preferences.json"), "w") as fh:
        fh.write('{"english":true,"theme":"craft"}\n')
    # Developer mode (the Perf HUD, hence frame recording) lives in the settings store,
    # as in idle_probe's fixture; seen_version/start_folder keep first-run pages out.
    settings = os.path.join(lib, ".delu", "library")
    os.makedirs(settings, exist_ok=True)
    with open(os.path.join(settings, "preferences.json"), "w") as fh:
        json.dump({"seen_version": "0.2.0", "start_folder": False, "auto_update": False,
                   "developer_mode": True, "getting_started_seen": True}, fh)
    return lib


def parse(text):
    rows = []
    for m in FRAMES.finditer(text):
        row = {"label": m.group("label"), "line": m.group(0)}
        for n in NUM.finditer(m.group("rest")):
            row[n.group("key")] = n.group("val")
        for s in STAT.finditer(m.group("rest")):
            row[s.group("where")] = {k: s.group(k) for k in ("p50", "p95", "p99", "max")}
        missed = re.search(r"missed (\d+) of (\d+)", m.group("rest"))
        if missed:
            row["missed"] = int(missed.group(1))
            row["intervals"] = int(missed.group(2))
        over = re.search(r"cost .*? over (\d+)", m.group("rest"))
        if over:
            row["cost_over"] = int(over.group(1))
        rows.append(row)
    return rows


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("binary")
    ap.add_argument("--out", default=None, help="output dir (default: $PERF_OUT or perf-results/fps-<time>)")
    a = ap.parse_args()
    binary = os.path.abspath(a.binary)
    if b"devtools: cannot read" not in open(binary, "rb").read():
        sys.exit(f"{binary} has no script driver: build it with --features devtools,perf-hud")
    out = a.out or os.environ.get("PERF_OUT") or os.path.join(
        ROOT, "perf-results", "fps-" + time.strftime("%Y%m%dT%H%M%S"))
    os.makedirs(out, exist_ok=True)
    tmp = tempfile.mkdtemp(prefix="delu-fps-")
    try:
        lib = library(tmp)
        script = os.path.join(tmp, "fps.txt")
        open(script, "w").write(scenario_script())
        work = os.path.join(tmp, "work")
        env = dict(os.environ, FDL_BIN=binary, FDL_NOPARK="1", FDL_TIMEOUT="900")
        cmd = [sys.executable, os.path.join(ROOT, "tools", "harness", "run.py"), script, lib, work]
        print("+", " ".join(cmd), flush=True)
        child = subprocess.Popen(cmd, env=env)  # run.py owns the app pid and stops it on every exit
        try:
            child.wait()
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()
        log = open(os.path.join(work, "log"), errors="replace").read()
        rows = parse(log)
        if child.returncode:
            sys.exit(f"fps probe run failed ({child.returncode}); tail:\n{log[-2500:]}")
        if not rows:
            sys.exit(f"no frames lines in the harness log; tail:\n{log[-2500:]}")
        shots = sorted(f for f in os.listdir(work) if f.endswith(".png"))
        for name in shots:
            shutil.copy(os.path.join(work, name), os.path.join(out, name))
        with open(os.path.join(out, "fps.json"), "w") as fh:
            json.dump({"rows": rows, "shots": shots}, fh, indent=2)
        shutil.copy(os.path.join(work, "log"), os.path.join(out, "harness.log"))
        print(f"{'label':<22} {'refresh':>8} {'iv p50/p95/p99':>22} {'missed':>10} {'cost p95':>9} {'over':>5} {'present p95':>11} {'input p95':>10}")
        for r in rows:
            iv = r.get("iv", {})
            cost = r.get("cost", {})
            pres = r.get("present", {})
            inp = r.get("input", {})
            print(f"{r['label']:<22} {r.get('refresh', '?'):>8} "
                  f"{iv.get('p50', '-')+'/'+iv.get('p95', '-')+'/'+iv.get('p99', '-'):>22} "
                  f"{str(r.get('missed', '-'))+'/'+str(r.get('intervals', '-')):>10} "
                  f"{cost.get('p95', '-'):>9} {r.get('cost_over', '-'):>5} {pres.get('p95', '-'):>11} {inp.get('p95', '-'):>10}")
        print("wrote", os.path.join(out, "fps.json"))
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
