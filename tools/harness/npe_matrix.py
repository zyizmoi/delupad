#!/usr/bin/env python3
"""The note page's pixel matrix: one scenario set, two builds, every shot compared.

A/B counterpart of `tools/harness/compare.py` for the offscreen capture
(`apps/delu-pad/src/app/offscreen_capture.rs`, `NPE_SHOT`): the same scenarios run against two
test binaries built from two commits, each shot is compared pixel by pixel, and the report is a
markdown table. Needs Pillow.

usage: python3 tools/harness/npe_matrix.py <bin_a> <bin_b> [--work DIR] [--only SUBSTR]
                                               [--jobs N]
  bin_*  delu-pad test binaries (`cargo test -p delu-pad --bin delu-pad --no-run` prints the
         path; or its JSON output's "executable")
  work   default /tmp/npe-matrix (a/, b/ and diff-*.png land here)
  only   run the scenarios whose name contains this
  jobs   captures in flight at once (default 4)

Exit status 1 when any shot differs or is missing.
"""
import concurrent.futures as futures
import os
import shutil
import subprocess
import sys
from PIL import Image, ImageChops

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
FIXTURES = os.path.join(HERE, 'npe_lib')
WORK = '/tmp/npe-matrix'

# ---- the scenario set

SIZES = {'1440': (1440, 900), '1000': (1000, 900), '760': (760, 900), '390': (390, 844)}
LOOKS = ('light', 'dark')
NOTES = ('Blocks', 'Chinese', 'RTL', 'Tall', 'Tall RTL')


def scenarios():
    out = []

    def add(name, note, size, look, **env):
        out.append((name, dict(NPE_NOTE=note, NPE_SIZE='%dx%d' % SIZES[size], NPE_LOOK=look, **env)))

    # Every block kind, both languages, at the four widths and both looks.
    for note in NOTES:
        for size in SIZES:
            for look in LOOKS:
                add('blocks-%s-%s-%s' % (note.lower().replace(' ', '-'), size, look), note, size, look)

    # The 1M-character note: the page, and deep inside it.
    for size in ('1440', '1000'):
        for look in LOOKS:
            add('million-%s-%s-top' % (size, look), 'Perf Million', size, look)
            for px_down in (6000, 60000, 300000):
                add('million-%s-%s-%d' % (size, look, px_down), 'Perf Million', size, look, NPE_SCROLL_PX=px_down)

    # A block taller than the page, cut mid-row: the first and last rows are partly clipped.
    for size in ('1440', '760', '390'):
        for look in LOOKS:
            for px_down in (7, 13, 19, 41, 97, 1003):
                add('tall-%s-%s-%d' % (size, look, px_down), 'Tall', size, look, NPE_SCROLL_PX=px_down)
            add('tall-rtl-%s-%s-13' % (size, look), 'Tall RTL', size, look, NPE_SCROLL_PX=13)

    # A selection and a caret spanning or just outside the window; find hits at its edges.
    for size in ('1440', '390'):
        for look in LOOKS:
            for px_down in (13, 97, 1003):
                add('sel-window-%s-%s-%d' % (size, look, px_down), 'Tall', size, look,
                    NPE_SCROLL_PX=px_down, NPE_SELECT='window')
                add('find-window-%s-%s-%d' % (size, look, px_down), 'Tall', size, look,
                    NPE_SCROLL_PX=px_down, NPE_FIND='window')
                add('caret-offtop-%s-%s-%d' % (size, look, px_down), 'Tall', size, look,
                    NPE_SCROLL_PX=px_down, NPE_CARET='off-top')
                add('caret-offbottom-%s-%s-%d' % (size, look, px_down), 'Tall', size, look,
                    NPE_SCROLL_PX=px_down, NPE_CARET='off-bottom')
            add('sel-bytes-%s-%s' % (size, look), 'Tall', size, look, NPE_SELECT='200:9000')

    # The page's chrome around the text: a margin card, a fold, the caret glide and paragraph
    # fog at the three motion levels, and a held text drag's insertion caret.
    for size in ('1440', '390'):
        for look in LOOKS:
            add('margin-comment-%s-%s' % (size, look), 'Blocks', size, look, NPE_MARGIN='comment')
            add('margin-highlight-%s-%s' % (size, look), 'Blocks', size, look, NPE_MARGIN='highlight')
            add('fold-%s-%s' % (size, look), 'Blocks', size, look, NPE_FOLD='1')
            add('find-blocks-%s-%s' % (size, look), 'Blocks', size, look, NPE_FIND='the')
            for level in ('off', 'gentle', 'playful'):
                add('fog-%s-%s-%s' % (level, size, look), 'Blocks', size, look,
                    NPE_MOTION=level, NPE_FOG='1')
                add('glide-%s-%s-%s' % (level, size, look), 'Tall', size, look,
                    NPE_MOTION=level, NPE_GLIDE='1')
                add('drag-%s-%s-%s' % (level, size, look), 'Blocks', size, look,
                    NPE_MOTION=level, NPE_DRAG='1')
    return out


# ---- the library

def build_library(work):
    lib = os.path.join(work, 'lib')
    if os.path.isdir(lib):
        shutil.rmtree(lib)
    shutil.copytree(FIXTURES, lib)
    gen = os.path.join(work, 'gen')
    if not os.path.isdir(gen):
        subprocess.run([sys.executable, os.path.join(REPO, 'tools/perf/gen_library.py'), '--md', gen],
                       check=True, stdout=subprocess.DEVNULL)
    shutil.copy(os.path.join(gen, 'Perf Million.md'), os.path.join(lib, 'Perf Million.md'))
    return lib


# ---- the runs

def run(binary, lib, side, work, name, env):
    out = os.path.join(work, side, name + '.png')
    if os.path.exists(out):
        return out
    e = dict(os.environ, NPE_SHOT=out, NPE_LIB=lib)
    e.update({k: str(v) for k, v in env.items()})
    done = subprocess.run([binary, 'note_page_offscreen', '--test-threads=1'],
                          env=e, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    if done.returncode != 0:
        tail = done.stderr.decode('utf-8', 'replace').strip().splitlines()[-6:]
        print('%s (%s) failed:\n  %s' % (name, side, '\n  '.join(tail)), flush=True)
        return None
    return out


def main():
    args = [a for a in sys.argv[1:] if not a.startswith('--')]
    if len(args) < 2:
        print(__doc__)
        return 2
    bins = args[:2]
    global WORK
    only = None
    jobs = 4
    for i, a in enumerate(sys.argv):
        if a == '--work':
            WORK = sys.argv[i + 1]
        elif a == '--only':
            only = sys.argv[i + 1]
        elif a == '--jobs':
            jobs = int(sys.argv[i + 1])
    os.makedirs(WORK, exist_ok=True)
    lib = build_library(WORK)
    cases = [c for c in scenarios() if only is None or only in c[0]]
    print('%d scenarios x 2 builds, library %s' % (len(cases), lib), flush=True)

    for side, binary in zip('ab', bins):
        os.makedirs(os.path.join(WORK, side), exist_ok=True)
        with futures.ThreadPoolExecutor(max_workers=jobs) as pool:
            todo = [pool.submit(run, binary, lib, side, WORK, name, env) for name, env in cases]
            for i, f in enumerate(futures.as_completed(todo), 1):
                f.result()
                if i % 20 == 0 or i == len(todo):
                    print('  %s: %d/%d' % (side, i, len(todo)), flush=True)

    bad = 0
    rows = []
    for name, env in cases:
        a = os.path.join(WORK, 'a', name + '.png')
        b = os.path.join(WORK, 'b', name + '.png')
        if not (os.path.exists(a) and os.path.exists(b)):
            print('%s: missing' % name)
            bad += 1
            rows.append((name, 'missing', ''))
            continue
        ia, ib = Image.open(a).convert('RGB'), Image.open(b).convert('RGB')
        if ia.size != ib.size:
            print('%s: size %s vs %s' % (name, ia.size, ib.size))
            bad += 1
            rows.append((name, 'size', ''))
            continue
        d = ImageChops.difference(ia, ib)
        n = sum(1 for p in d.getdata() if max(p) > 8)
        box = d.getbbox()
        if n:
            print('%s: %d pixels differ in %s' % (name, n, box))
            bad += 1
            d.point(lambda v: 255 if v > 8 else 0).save(os.path.join(WORK, 'diff-%s.png' % name))
            rows.append((name, '%d px' % n, str(box)))
        else:
            rows.append((name, 'identical', ''))

    print('\n| capture | result | bounds |')
    print('|---|---|---|')
    for name, result, box in rows:
        print('| %s | %s | %s |' % (name, result, box))
    print('\n%d of %d identical' % (len(rows) - bad, len(rows)))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
