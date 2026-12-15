"""最近访问时间 keeps the lists still: what is opened moves only when its folder is shown again.

Build with --features devtools, then run this file. Each case runs in a temporary
library (Project/{Alpha, Beta, Gamma, Delta}, last modified in that order, newest first) where
Project's page picks 最近访问时间 (Last visited) first:

  click     Delta (the last row) clicked in the sidebar (Project unfolded there, its page opened from its card) stays the last row, Gamma too
  reenter   the same, then Project shown again: Delta moves to the top of its page (the sidebar keeps its own order)
  default   a library never sorted lists by hand (手动排序): Delta clicked stays where it was

The rows are read as drawn from the `row` step's list of the rows it could see (the last step
looks for a row that is not there, so the run ends with exit code 3). Pass case names to run
only those. Screenshots are left in the printed folder.
"""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent))
from app_launch import app_env, resolve_binary
work = Path(tempfile.mkdtemp(prefix="delu-sort-stable-"))
PREFS = json.dumps({"appearance": "light", "english": True, "language": "en", "seen_version": "9.9.9", "auto_update": False, "quick_hotkey": False})
NAMES = ["Alpha", "Beta", "Gamma", "Delta"]
PROBE = "hoverrow __rows__"
# A folder row in the sidebar only unfolds it (the Delu sidebar), and a card on the folder's page opens its note.
# So the folder's page is opened from the palette (it is where the sort is picked); it opens with its row unfolded.
OPEN = "key cmd-k\nwait 300\ntype Project\nwait 600\nkey enter\nwait 800\n"
# back from the note to the page (the top bar's Back, \u2318[): the folder is shown again
AGAIN = "key cmd-[\nwait 800\n"
VISITED = "anchor page-view\nwait 300\nrow Last visited\nwait 500\nkey escape\nwait 300\n"


def run(name, script):
    """The script on a fresh library; the four pages' rows in the order the sidebar drew them."""
    out = work / name
    lib = out / "lib"
    (lib / ".delu/library").mkdir(parents=True)
    (lib / ".delu/library" / "preferences.json").write_text(PREFS)
    (lib / "Project").mkdir()
    now = time.time()
    for i, t in enumerate(NAMES):
        f = lib / "Project" / f"{t}.xml"
        f.write_text(f"<title>{t}</title>\n<p>{t} text</p>\n")
        os.utime(f, (now - 3600 * (i + 1), now - 3600 * (i + 1)))
    (out / "home").mkdir()
    (out / "s.txt").write_text("resize 1300 850\nwait 300\nmove 700 500\nwait 1200\n" + script + "\n" + PROBE + "\n")
    binary = resolve_binary()
    env = {"HOME": str(out / "home"), "DELU_HOME": str(lib), "FDL_SCRIPT": str(out / "s.txt"), "FDL_SHOTS": str(out),
           "PATH": "/usr/bin:/bin", "FDL_NOBLINK": "1", "FDL_ANIMATE": "1"}
    if "TMPDIR" in os.environ: env["TMPDIR"] = os.environ["TMPDIR"]
    env = app_env(env)
    code = subprocess.run(binary, env=env, cwd=out, stdout=open(out / "log", "w"), stderr=subprocess.STDOUT, timeout=180).returncode
    log = (out / "log").read_text(errors="replace")
    seen = re.search(r'titled "__rows__"; shown: (\[.*\])', log)
    assert code == 3 and seen, f"exit {code}: {log[-800:]}"
    global LOG
    LOG = log
    return [r for r in json.loads(seen.group(1)) if r in NAMES]


LOG = ""


def cards(log):
    """The page's cards by title, in the order drawn (rows of the grid, left to right): where `moveat card:<title>` found each."""
    at = {n: (float(m[-1][1]), float(m[-1][0])) for n in NAMES
          if (m := re.findall(rf'devtools: moveat "card:{n}" at ([\d.]+) ([\d.]+)', log))}
    return sorted(at, key=at.get)


def case_click():
    rows = run("click", OPEN + VISITED + "shot before\nrow Delta\nwait 800\nshot after\n")
    assert rows == NAMES, rows


def case_reenter():
    # The Delu sidebar lists a folder in its own order whatever the page sorts by, so what moves is the page's cards.
    look = "".join(f"moveat card:{n}\nwait 50\n" for n in NAMES)
    rows = run("reenter", OPEN + VISITED + "row Delta\nwait 800\n" + AGAIN + "shot reentered\n" + look)
    assert cards(LOG) == ["Delta", "Alpha", "Beta", "Gamma"], (cards(LOG), LOG[-600:])
    assert rows == NAMES, rows


def case_default():
    before = run("default_before", OPEN)
    rows = run("default", OPEN + "row Delta\nwait 800\nrow Beta\nwait 800\nshot after\n")
    assert rows == before, (before, rows)


CASES = {"click": case_click, "reenter": case_reenter, "default": case_default}
for name in sys.argv[1:] or CASES:
    CASES[name]()
    print("ok", name)
print(work)
