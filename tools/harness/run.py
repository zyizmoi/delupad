"""Scripted run of Delupad against a throwaway library.

usage: python3 tools/harness/run.py <script.txt> [lib_dir] [work_dir]
  lib_dir  default: tools/harness/lib_clean  (copied fresh every run, never mutated)
  work_dir default: /tmp/fdl-run             (shots/*.png and `log` land here)
  FDL_BIN  default: target/debug/delu-pad of this checkout
  FDL_LIB_NAME  default: lib (the copy's folder name, shown as its top-level folder's name)
Bench numbers: grep -a bench <work_dir>/log
"""
import os, shutil, subprocess, sys
here = os.path.dirname(os.path.abspath(__file__))
repo = os.path.dirname(os.path.dirname(here))
lib_src = os.path.abspath(sys.argv[2]) if len(sys.argv) > 2 else os.path.join(here, 'lib_clean')
work = os.path.abspath(sys.argv[3]) if len(sys.argv) > 3 else '/tmp/fdl-run'
def _safe_lib(work, name):
    """The library folder inside `work`, refusing any name that could point elsewhere.

    The folder is deleted and recreated on every run, so a bad FDL_LIB_NAME (absolute, with a
    separator, '.', '..') or a work folder outside this repo (target/ included) and the temp
    folders would delete a real library. AGENTS.md: a library path outside target/, the repo and
    $TMPDIR is refused."""
    if (not name or name in ('.', '..') or os.path.isabs(name)
            or '/' in name or '\\' in name or (os.altsep and os.altsep in name)):
        sys.exit(f'FDL_LIB_NAME {name!r} must be a plain folder name')
    work_real = os.path.realpath(work)
    lib_path = os.path.realpath(os.path.join(work_real, name))
    if os.path.dirname(lib_path) != work_real:
        sys.exit(f'library {lib_path} is not directly inside the work folder {work_real}')
    import tempfile
    roots = {os.path.realpath(repo), os.path.realpath(tempfile.gettempdir()),
             os.path.realpath('/tmp')}
    if os.environ.get('TMPDIR'):
        roots.add(os.path.realpath(os.environ['TMPDIR']))
    if not any(lib_path.startswith(r.rstrip(os.sep) + os.sep) for r in roots):
        sys.exit(f'refusing library {lib_path}: outside the repo, target/ and the temp folders')
    return lib_path

lib = _safe_lib(work, os.environ.get('FDL_LIB_NAME') or 'lib')
os.makedirs(work, exist_ok=True)
script = os.path.join(work, 's.txt')
open(script, 'w').write(open(sys.argv[1]).read() + '\nquit\n')
shutil.rmtree(lib, ignore_errors=True); shutil.copytree(lib_src, lib)
# The default is a debug build: it keeps secrets in memory and never opens the real
# keychain. A release binary is for a named speed measurement only (tools/perf,
# cicd/perf.yaml), via FDL_BIN, and still runs with DELU_IN_MEMORY_SECRETS=1 below.
binary = os.environ.get('FDL_BIN') or os.path.join(repo, 'target', 'debug', 'delu-pad')
binary_body = open(binary, 'rb').read()
# Release builds leave the script driver out and would just sit there.
if b'devtools: cannot read' not in binary_body:
    sys.exit(f'{binary} has no script driver: build it with `cargo build --features devtools`')
# A build that predates the forced-memory switch would open the real keychain in a
# release profile; refuse it instead of prompting the owner (guard no-keychain-dev).
if b'DELU_IN_MEMORY_SECRETS' not in binary_body:
    sys.exit(f'{binary} has no in-memory secrets switch: rebuild it from this checkout')
env = {'HOME': os.path.expanduser('~'), 'DELU_HOME': lib, 'FDL_SCRIPT': script,
       'FDL_SHOTS': work, 'PATH': '/opt/homebrew/bin:/usr/bin:/bin',
       # Set here, never inherited: a harness run keeps secrets in memory in every profile.
       'DELU_IN_MEMORY_SECRETS': '1'}
for k in ('FDL_TRACE', 'FDL_FRAMES', 'FDL_NOPARK', 'FDL_WINDOW_CAPTURE', 'FDL_NOBLINK', 'FDL_ANIMATE', 'FDL_RECORD_FPS', 'FDL_RECORD_START', 'TMPDIR', 'DELU_UPDATE_URL', 'DELU_FONT_URL', 'DELU_FONT_DIR', 'DELU_TRIAL_FONTS', 'DELU_FOLDERS', 'DELU_COMPONENTS', 'FDL_TREE_WRITE_DELAY', 'FDL_BASELINE', 'FDL_SUBMIT', 'DELU_PRESENT_SPLIT'):
    if k in os.environ: env[k] = os.environ[k]
# The app is ours alone to stop: its pid is killed on every way out (normal end, timeout, Ctrl-C, SIGTERM,
# SIGHUP), so a probe window never outlives its scene. Nothing else is touched.
import signal
def _exit(signum, _frame): sys.exit(128 + signum)
for s in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT): signal.signal(s, _exit)
print(f'harness binary: {binary} (DELU_IN_MEMORY_SECRETS=1)', file=sys.stderr)
proc = subprocess.Popen(binary, env=env, cwd=work, stdout=open(os.path.join(work, 'log'), 'w'), stderr=subprocess.STDOUT)
# FDL_PIDFILE: the app's pid in a file, for a profiler (`sample $(cat pid) 10`) attached to this run.
# Removed on the way out with the process it named; nothing else is ever written there.
pidfile = os.environ.get('FDL_PIDFILE')
if pidfile:
    with open(pidfile, 'w') as fh:
        fh.write(str(proc.pid))
try:
    code = proc.wait(timeout=int(os.environ.get('FDL_TIMEOUT', '600')))
except subprocess.TimeoutExpired:
    sys.exit(f'delu-pad ran past FDL_TIMEOUT; stopped (pid {proc.pid})')
finally:
    if proc.poll() is None:
        proc.terminate()
        try: proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill(); proc.wait()
    if pidfile:
        try: os.remove(pidfile)
        except OSError: pass
# 3: a `row` / `anchor` step found nothing to click (the reason is in the log).
if code: sys.exit(f'delu-pad exited with {code}; see {os.path.join(work, "log")}')
