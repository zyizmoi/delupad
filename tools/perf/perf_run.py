#!/usr/bin/env python3
"""The perf DAG's steps (the local perf run), one subcommand each. Results go to $PERF_OUT (default
perf-results/<stamp> under the repository root); `report` judges them against .config/budgets.json,
writes report.json and diff.txt beside them and exits 1 when a budget is over.

  perf_run.py idle  --binary delu-pad              idle CPU and footprint, 2k and 15k notes
  perf_run.py bench --binary delu-pad-devtools     typing, scroll, open-a-note and search frames
  perf_run.py graph                                delu-graph benches when the crate exists
  perf_run.py web                                  records that web typing is a manual check
  perf_run.py counts                               per-scene frame times and per-view render counts of bench.json
  perf_run.py counts                               per-scene frame times and per-view render counts from bench.json
  perf_run.py report                               budgets, JSON report, diff against the last run

The native app is launched here and only here: by idle_probe.py and the harness run.py, each with
a temporary DELU_HOME (a synthetic library), and each stops only the pid it started.
macOS only. See CONSTITUTION.md Articles 2 and 4.
"""
import argparse
import datetime
import json
import os
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
BUDGETS = os.path.join(ROOT, ".config", "budgets.json")
# `devtools.rs` prints p99 in both brackets; older lines have neither. The step's p99 is not used
# by a metric, the frame's is kept for the shells table.
BENCH = re.compile(
    r'bench "(?P<label>[^"]+)" x(?P<n>\d+):(?: frame mean [\d.]+ drops \d+ over 8\.3 \d+:)? step \[p50 (?P<sp50>[\d.]+) p95 (?P<sp95>[\d.]+)(?: p99 [\d.]+)? max (?P<smax>[\d.]+)\]'
    r' frame \[p50 (?P<fp50>[\d.]+) p95 (?P<fp95>[\d.]+)(?: p99 (?P<fp99>[\d.]+))? max (?P<fmax>[\d.]+)\]')
# The root's own render time and the per-view counts, which only a devtools build (render-counts) prints.
ROOT_TIME = re.compile(r'root render \[p50 (?P<rp50>[\d.]+) p95 (?P<rp95>[\d.]+)(?: p99 [\d.]+)? max (?P<rmax>[\d.]+)\]')
COUNTS = re.compile(r' renders (?P<renders>\{[^}]*\}) reused (?P<reused>\{[^}]*\}) draws (?P<draws>[\d.]+)')
IDLE = re.compile(r'devtools: idle (?P<ms>\d+)ms draws (?P<draws>\d+) renders (?P<renders>\{[^}]*\}) reused (?P<reused>\{[^}]*\})')


# What a save cost the window's thread (devtools build): "start" and "land" are the two halves of a background
# save, "flush" a save made on the window's thread (autosave.rs).
AUTOSAVE = re.compile(r'devtools: autosave main (?P<what>start|land|flush) (?P<ms>[\d.]+) ms')


def counts(text):
    """`{Editor: 1, Workspace: 0.5}` as a dict of view name to renders per step."""
    return {k.strip(): float(v) for k, v in (p.split(":") for p in text.strip("{}").split(",") if ":" in p)}


def out_dir(create=True):
    d = os.environ.get("PERF_OUT")
    if not d:
        stamp = os.environ.get("PERF_STAMP") or datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
        d = os.path.join(ROOT, "perf-results", stamp)
    if create:
        os.makedirs(d, exist_ok=True)
    return d


def save(name, data):
    path = os.path.join(out_dir(), name)
    with open(path, "w") as fh:
        json.dump(data, fh, indent=2, sort_keys=True)
        fh.write("\n")
    print("wrote", path)


def idle(a):
    rows = {}
    # large = 2,000 notes, stress = 15,000 (idle_probe.py SCENES). Each gets a fresh synthetic
    # library in a temp folder; the probe sets DELU_HOME to it and stops only its own app.
    plan = [("large", a.warmup, a.seconds), ("stress", a.warmup, max(a.seconds, 60))]
    for scene, warmup, seconds in plan:
        cmd = [sys.executable, os.path.join(HERE, "idle_probe.py"), os.path.abspath(a.binary), scene, "--release-ok",
               "--warmup", str(warmup), "--seconds", str(seconds), "--hidden-seconds", str(a.hidden_seconds),
               "--settle-threshold-pct", str(a.settle_threshold_pct),
               "--settle-consecutive-seconds", str(a.settle_consecutive_seconds),
               "--settle-timeout-seconds", str(a.settle_timeout_seconds)]
        print("+", " ".join(cmd), flush=True)
        # stderr is inherited (it streams into the CI step log); stdout is the JSON rows, echoed as they arrive.
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, text=True)
        lines = []
        for line in proc.stdout:
            print(line, end="", flush=True)
            lines.append(line)
        if proc.wait():
            sys.exit(f"idle probe failed for {scene} (exit {proc.returncode})")
        for line in lines:
            row = json.loads(line)
            row.pop("samples_cpu_mib", None)
            state = row.get("state")
            if state:
                rows.setdefault(scene, {})[state] = row
            else:
                rows.setdefault(scene, {}).update(row)
    save("idle.json", {"scenes": rows, "binary": os.path.abspath(a.binary),
                       "warmup_s": a.warmup,
                       "settle": {"threshold_pct": a.settle_threshold_pct,
                                  "consecutive_seconds": a.settle_consecutive_seconds,
                                  "timeout_seconds": a.settle_timeout_seconds},
                       "note": "large = 2,000 notes, stress = 15,000; CPU 100 % is one core; footprint is the macOS physical footprint; each window is measured only after CPU stays under the settle threshold for the consecutive window (see idle_probe.py), and settle_seconds is that wait"})


def run_script(binary, script, lib, work):
    env = dict(os.environ, FDL_BIN=os.path.abspath(binary), DELU_ALLOW_RELEASE_BINARY='1')
    cmd = [sys.executable, os.path.join(ROOT, "tools", "harness", "run.py"), script, lib, work]
    print("+", " ".join(cmd), flush=True)
    # run.py owns the app's pid and stops it on SIGTERM; a signal to this script reaches it in the finally below.
    child = subprocess.Popen(cmd, env=env)   # its output goes to the step log, not into a pipe
    try:
        child.wait()
    finally:
        if child.poll() is None:
            child.terminate()
            try: child.wait(timeout=15)
            except subprocess.TimeoutExpired:
                child.kill(); child.wait()
    r = child
    log = os.path.join(work, "log")
    text = open(log, errors="replace").read() if os.path.exists(log) else ""
    print(f"--- {os.path.basename(script)}: harness log ({len(text)} chars), tail ---\n{text[-1500:]}", flush=True)
    if r.returncode:
        sys.exit(f"{script} failed ({r.returncode})")
    out = []
    saves = []   # main-thread ms of each save: start plus land, or a flush alone
    for line in text.splitlines():
        a = AUTOSAVE.search(line)
        if a:
            ms = float(a["ms"])
            if a["what"] == "land" and saves:
                saves[-1] += ms
            else:
                saves.append(ms)
        m = BENCH.search(line)
        if m:
            row = {k: (v if k == "label" else float(v)) for k, v in m.groupdict().items()}
            r, c = ROOT_TIME.search(line), COUNTS.search(line)
            if r:
                row.update({k: float(v) for k, v in r.groupdict().items()})
            if c:
                row.update(renders=counts(c["renders"]), reused=counts(c["reused"]), draws=float(c["draws"]))
            out.append(row)
        i = IDLE.search(line)
        if i:
            out.append({"label": "idle %sms" % i["ms"], "idle_ms": int(i["ms"]), "draws": int(i["draws"]),
                        "renders": counts(i["renders"]), "reused": counts(i["reused"])})
    if saves:
        out.append({"label": "autosave main", "saves": len(saves), "autosave_main_max_ms": max(saves)})
    return out


def need_canvas(rows):
    """The graph scene is only a measure if it reached the Graph page: GraphCanvas must render in its drag steps.
    A devtools build prints the counts; a build without them has nothing to check."""
    counted = [r for r in rows if "renders" in r and r["label"].startswith(("dragto", "wheel", "pinch"))]
    if counted and not any("GraphCanvas" in r["renders"] for r in counted):
        sys.exit("the graph scene never reached the Graph page: GraphCanvas is not in any step's render counts "
                 "(did the palette's Enter open something else, or does the vault have no connected notes?)")
    return rows


def graph_vault(tmp, gen):
    """A 500-note vault, linked, for the Graph canvas bench."""
    vault = os.path.join(tmp, "graph-vault")
    subprocess.run([sys.executable, gen, "--vault", "500", vault], check=True)
    return vault


def bench(a):
    tmp = tempfile.mkdtemp(prefix="delu-perf-")
    try:
        gen = os.path.join(ROOT, "tools", "perf", "gen_library.py")
        lib = os.path.join(tmp, "library")           # "Perf Million" (1,000,000 characters: typing and scroll) and "Perf Scroll Note"
        subprocess.run([sys.executable, gen, "--md", lib], check=True)
        with open(os.path.join(lib, "preferences.json"), "w") as fh:
            fh.write('{"english":true,"theme":"craft"}\n')
        vault = os.path.join(tmp, "vault")           # 5,000 notes plus one 10,000-word note (open, search)
        subprocess.run([sys.executable, gen, "--vault", str(a.notes), vault], check=True)
        words = " ".join(["word%d" % (i % 997) for i in range(10000)])
        with open(os.path.join(vault, "Perf Ten Thousand Words.md"), "w") as fh:
            fh.write("# Perf Ten Thousand Words\n\n" + "\n\n".join(words[i:i + 600] for i in range(0, len(words), 600)) + "\n")
        with open(os.path.join(vault, "Perf Short.md"), "w") as fh:
            fh.write("# Perf Short\n\nA short note to switch to.\n")
        ex = os.path.join(ROOT, "tools", "harness", "examples")
        scenes = {
            "typing_scroll": lambda: run_script(a.binary, os.path.join(ex, "readme-performance.txt"), lib, os.path.join(tmp, "w1")),
            # a realistic long note (headings, lists, code, tables, photos): mouse wheel, fast flick, trackpad swipes
            "note_scroll": lambda: run_script(a.binary, os.path.join(ex, "perf-note-scroll.txt"), lib, os.path.join(tmp, "w0")),
            # the 1,000,000-character note and a typical 5 KB note (B7): same wheel steps in both directions
            "note_scroll_million": lambda: run_script(a.binary, os.path.join(ex, "perf-scroll-million.txt"), lib, os.path.join(tmp, "w6")),
            "note_scroll_5kb": lambda: run_script(a.binary, os.path.join(ex, "perf-scroll-5kb.txt"), lib, os.path.join(tmp, "w7")),
            "open": lambda: run_script(a.binary, os.path.join(ex, "perf-open.txt"), vault, os.path.join(tmp, "w2")),
            "search": lambda: run_script(a.binary, os.path.join(ex, "perf-search.txt"), vault, os.path.join(tmp, "w3")),
            # the Graph canvas on a 500-note vault: wheel and pinch zoom, drag pan (the canvas is its own view)
            "graph_canvas": lambda: need_canvas(run_script(a.binary, os.path.join(ex, "perf-graph.txt"), graph_vault(tmp, gen), os.path.join(tmp, "w4"))),
            # the app shell: hover, sidebar scroll and toggle, folder toggle, palette, blink window, settled window
            "shell": lambda: run_script(a.binary, os.path.join(ex, "perf-shell.txt"), vault, os.path.join(tmp, "w5")),
        }
        wanted = [s for s in (a.scenes.split(",") if a.scenes else scenes) if s]
        unknown = [s for s in wanted if s not in scenes]
        if unknown:
            sys.exit("unknown bench scenes: " + ", ".join(unknown) + " (known: " + ", ".join(scenes) + ")")
        result = {name: scenes[name]() for name in wanted}
        result["note"] = "frame = synchronous window.draw after the step; open and search are the first frame after Enter or a keystroke, not the time until background work finishes"
        save("bench.json", result)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def graph(_a):
    crate = os.path.join(ROOT, "crates", "delu-graph")
    if not os.path.isdir(crate):
        save("graph.json", {"status": "skipped", "reason": "crates/delu-graph is not in the tree yet"})
        return
    r = subprocess.run(["cargo", "bench", "-p", "delu-graph"], cwd=ROOT, capture_output=True, text=True)
    open(os.path.join(out_dir(), "graph.txt"), "w").write(r.stdout + r.stderr)
    print(r.stdout + r.stderr, end="", flush=True)   # also in the step log
    save("graph.json", {"status": "ok" if r.returncode == 0 else "failed", "exit": r.returncode, "log": "graph.txt"})
    if r.returncode:
        sys.exit("cargo bench -p delu-graph failed; see graph.txt")


def web(_a):
    steps = ("Manual: reading frame times needs a browser with DevTools, which this run does not drive. "
             "Build the release web app (scripts/web-build.sh), serve target/web-release, open it in a browser, "
             "open a 10k-word note, type 100 characters, read the frame times from the DevTools Performance panel, "
             "and record P95 under web.typing_frame_ms in the PR. Budget: 16 ms per frame (CONSTITUTION Article 4).")
    save("web.json", {"status": "manual", "how": steps})


def metrics(idle_j, bench_j):
    m = {}
    scenes = (idle_j or {}).get("scenes", {})
    for scene, tag in (("large", "2k"), ("stress", "15k")):
        v = scenes.get(scene, {}).get("visible")
        if v:
            m["idle.cpu_pct." + tag] = v["cpu"]
            m["idle.footprint_mib." + tag] = v["footprint_mib"]
        settles = [row["settle_seconds"] for row in scenes.get(scene, {}).values()
                   if isinstance(row, dict) and "settle_seconds" in row]
        if settles:
            m["idle.settle_seconds." + tag] = max(settles)
    hidden = [s["hidden"]["cpu"] for s in scenes.values() if "hidden" in s]
    if hidden:
        m["idle.cpu_pct.hidden"] = max(hidden)
    wakeups = [row["wakeups_per_s"] for s in scenes.values() for row in s.values()
               if isinstance(row, dict) and "wakeups_per_s" in row]
    if wakeups:
        m["idle.wakeups_per_s"] = max(wakeups)
    for s in scenes.values():
        for k in ("added_seconds", "renamed_seconds"):
            if k in s:
                m["external_change." + k] = s[k]
    runs = (bench_j or {}).get("typing_scroll", [])
    for r in runs:
        if r["label"].startswith("type"):
            m["latency.typing_p95_ms"] = r["fp95"]
        # The key event's own handling (not the frame): it was 261 ms for want of a per-edit sync of the whole note.
        # Typing only: a backspace step on the off-screen bench window also draws inside the step.
        if r["label"].startswith("type"):
            m["latency.typing_step_p95_ms"] = r["sp95"]
        if r["label"].startswith("wheel"):
            m["latency.scroll_p95_ms"] = r["fp95"]
    def p95(vals):
        v = sorted(vals)
        return v[round((len(v) - 1) * 0.95)] if v else None
    saves = [r["autosave_main_max_ms"] for r in (bench_j or {}).get("typing_scroll", []) if r["label"] == "autosave main"]
    if saves:
        m["latency.autosave_main_ms"] = max(saves)
    scroll = [r["fp95"] for scene in ("note_scroll", "note_scroll_million", "note_scroll_5kb")
              for r in (bench_j or {}).get(scene, []) if r["label"].startswith("wheel")]
    if scroll:
        m["latency.note_scroll_p95_ms"] = max(scroll)
    for scene, tag in (("shell", "shell"), ("graph_canvas", "graph")):
        idles = [r for r in (bench_j or {}).get(scene, []) if r.get("idle_ms") == 5000]
        if idles:
            m[tag + ".idle_draws"] = idles[-1]["draws"]
    after = [r for r in (bench_j or {}).get("shell", []) if r.get("idle_ms") == 6000]
    if after:
        m["shell.idle_after_typing_draws"] = after[-1]["draws"]
    pan = [r["fp50"] for r in (bench_j or {}).get("graph_canvas", []) if r["label"].startswith("dragto")]
    hover = [r["fp50"] for r in (bench_j or {}).get("shell", []) if r["label"].startswith("move")]
    if pan:
        m["graph.pan_frame_p95_ms"] = p95(pan)
    if hover:
        m["shell.hover_frame_p95_ms"] = p95(hover)
    for key, name in (("latency.open_note_ms", "open"), ("latency.search_keystroke_ms", "search")):
        vals = [r["sp50"] + r["fp50"] for r in (bench_j or {}).get(name, [])]
        if vals:
            m[key] = round(statistics.median(vals), 3)
    return m


# Every metric metrics() can produce, by the result file it comes from. A measured or
# stated budget among these that the run did not produce is reported missing and fails
# the report, so a lost bench.json cannot pass silently — but only when that file was
# part of this run: the file exists, or a required metric comes from it. A run that
# never probed a source (main CI's idle-only perf-report: no bench.json and no bench
# metric in --required) is not missing that source's metrics.
PRODUCED = {
    "idle.cpu_pct.2k": "idle.json", "idle.cpu_pct.15k": "idle.json",
    "idle.footprint_mib.2k": "idle.json", "idle.footprint_mib.15k": "idle.json",
    "idle.settle_seconds.2k": "idle.json", "idle.settle_seconds.15k": "idle.json",
    "idle.cpu_pct.hidden": "idle.json", "idle.wakeups_per_s": "idle.json",
    "external_change.added_seconds": "idle.json", "external_change.renamed_seconds": "idle.json",
    "latency.typing_p95_ms": "bench.json", "latency.typing_step_p95_ms": "bench.json",
    "latency.scroll_p95_ms": "bench.json", "latency.autosave_main_ms": "bench.json",
    "latency.note_scroll_p95_ms": "bench.json", "latency.open_note_ms": "bench.json",
    "latency.search_keystroke_ms": "bench.json", "shell.idle_draws": "bench.json",
    "graph.idle_draws": "bench.json", "shell.idle_after_typing_draws": "bench.json",
    "graph.pan_frame_p95_ms": "bench.json", "shell.hover_frame_p95_ms": "bench.json",
}

# What report requires when --required is not given: the full perf DAG's set
# (the local perf run runs idle and bench, then report with no --required).
DEFAULT_REQUIRED = ["idle.cpu_pct.2k", "idle.cpu_pct.15k", "idle.settle_seconds.2k",
                    "idle.settle_seconds.15k", "latency.typing_p95_ms",
                    "latency.typing_step_p95_ms", "latency.open_note_ms",
                    "latency.search_keystroke_ms"]


def missing_metrics(m, budgets, required, sources):
    """Required metrics with no value, plus binding (measured or stated) budgets
    metrics() could produce from a source this run included but did not. `sources`
    are the result files present in this run; a required metric's source counts as
    included too, so the full perf DAG still fails when its bench.json is lost."""
    expected = set(sources) | {PRODUCED[k] for k in required if k in PRODUCED}
    binding = [k for k, b in budgets.items()
               if PRODUCED.get(k) in expected and isinstance(b, dict)
               and b.get("status") in ("measured", "stated")]
    return sorted({k for k in required + binding if k not in m})


def verdict(value, budget):
    """ok, OVER (above max), UNDER (below min) or "no budget"."""
    lo = budget.get("min") if budget else None
    hi = budget.get("max") if budget else None
    if lo is None and hi is None:
        return "no budget"
    if hi is not None and value > hi:
        return "OVER"
    if lo is not None and value < lo:
        return "UNDER"
    return "ok"


def load(name):
    p = os.path.join(out_dir(False), name)
    return json.load(open(p)) if os.path.exists(p) else None


def report(_a):
    budgets = json.load(open(BUDGETS))
    idle_j, bench_j = load("idle.json"), load("bench.json")
    graph_j, web_j = load("graph.json"), load("web.json")
    m = metrics(idle_j, bench_j)
    rows, failed = [], False
    for key, value in sorted(m.items()):
        b = budgets.get(key)
        v = verdict(value, b)
        failed |= v in ("OVER", "UNDER")
        rows.append({"metric": key, "value": value, "max": b.get("max") if b else None,
                     "min": b.get("min") if b else None, "status": b["status"] if b else None, "verdict": v})
    required = [k for k in _a.required.split(",") if k] if _a.required else DEFAULT_REQUIRED
    sources = {name for name, data in (("idle.json", idle_j), ("bench.json", bench_j),
                                       ("graph.json", graph_j), ("web.json", web_j)) if data is not None}
    missing = missing_metrics(m, budgets, required, sources)
    failed |= bool(missing)
    # Diff against the last run (perf-results/latest.json), then make this run the latest.
    latest = os.path.join(ROOT, "perf-results", "latest.json")
    previous = json.load(open(latest)) if os.path.exists(latest) else None
    diff = []
    if previous:
        for r in rows:
            old = previous.get("metrics", {}).get(r["metric"])
            if old is not None:
                diff.append("%-30s %10.3f -> %10.3f  (%+.3f)" % (r["metric"], old, r["value"], r["value"] - old))
    body = {"when": datetime.datetime.now().isoformat(timespec="seconds"), "metrics": m, "verdicts": rows,
            "missing": missing, "graph": graph_j, "web": web_j, "failed": failed, "previous_run": previous.get("when") if previous else None}
    save("report.json", body)
    text = "\n".join("%-30s %12s  max %-8s min %-8s %-9s %s" % (r["metric"], r["value"], r["max"], r["min"], r["status"], r["verdict"]) for r in rows)
    print(text)
    if missing:
        print("missing metrics:", ", ".join(missing))
    note = "\n".join(diff) if diff else "no earlier run to diff against"
    open(os.path.join(out_dir(), "diff.txt"), "w").write(note + "\n")
    print("\ndiff against the last run:\n" + note)
    os.makedirs(os.path.dirname(latest), exist_ok=True)
    shutil.copy(os.path.join(out_dir(), "report.json"), latest)
    if failed:
        sys.exit("perf: a budget is over (or under its min) or a metric is missing")


def counts_table(_a):
    """Prints, per scene, each bench step's frame p50 and p95 and the renders and reuses per view."""
    for scene, runs in (load("bench.json") or {}).items():
        if not isinstance(runs, list):
            continue
        print("##", scene)
        for r in runs:
            if r.get("idle_ms"):
                print("  %-28s draws %d  renders %s  reused %s" % (r["label"], r["draws"], r["renders"], r["reused"]))
            else:
                print("  %-28s frame p50 %.2f p95 %.2f  root p95 %s  renders %s  reused %s" % (
                    r["label"][:28], r["fp50"], r["fp95"], r.get("rp95", "-"), r.get("renders", "-"), r.get("reused", "-")))


def _on_signal(signum, _frame):
    sys.exit(128 + signum)   # unwinds through the finally blocks that stop the app


def main():
    for s in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(s, _on_signal)
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("idle")
    p.add_argument("--binary", required=True)
    p.add_argument("--warmup", type=int, default=30)
    p.add_argument("--seconds", type=int, default=60)
    p.add_argument("--hidden-seconds", type=int, default=15)
    p.add_argument("--settle-threshold-pct", type=float, default=0.5)
    p.add_argument("--settle-consecutive-seconds", type=int, default=5)
    p.add_argument("--settle-timeout-seconds", type=int, default=180)
    p.set_defaults(fn=idle)
    p = sub.add_parser("bench")
    p.add_argument("--binary", required=True)
    p.add_argument("--notes", type=int, default=5000)
    p.add_argument("--scenes", default="", help="comma-separated subset of bench scenes (default: all)")
    p.set_defaults(fn=bench)
    p = sub.add_parser("report")
    p.add_argument("--required", default="", help="comma-separated metrics that must be present (default: the idle and latency set the nightly perf DAG produces)")
    p.set_defaults(fn=report)
    sub.add_parser("web").set_defaults(fn=web)
    sub.add_parser("counts").set_defaults(fn=counts_table)
    a = ap.parse_args()
    if sys.platform != "darwin" and a.cmd in ("idle", "bench"):
        ap.error("the probes need macOS")
    a.fn(a)


if __name__ == "__main__":
    main()
