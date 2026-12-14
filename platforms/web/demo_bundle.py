#!/usr/bin/env python3
"""Pack the demo seed as the first-launch library of the native desktop and Android builds.

`platforms/web/delu-demo` is staged by `demo_library.py --no-delu` (the notes, pins and
last-changed times ship; no annotation sidecars and no relations log, so a fresh install shows
no made-up Delu reads) and packed by `bundle.py --inline-pictures`: the pictures go inside,
because the app unpacks this bundle onto a disk, where there is no lazy fetcher. The result is committed as `apps/delu-pad/demo/demo.qmdb` and embedded in the
desktop binary (`apps/delu-pad/src/welcome.rs`, `include_bytes!`); `scripts/android-build.sh`
copies it into the APK's assets, and a first launch unpacks it into a library named "Demo".

The seed's times keep their `@NOW-<ms>@` form (in `.web/times`); the app fills them in at first
launch, so the demo reads as if it were written over recent months, however old the build is.

usage: platforms/web/demo_bundle.py <out.qmdb>            write the bundle
       platforms/web/demo_bundle.py --verify <file.qmdb>  fail unless <file> matches the seed
"""
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import bundle  # noqa: E402  (beside this script)


def stage(dest):
    """The shipped seed, staged the way the web release build stages it (times as @NOW- markers,
    no Delu sidecars or relations)."""
    subprocess.run([sys.executable, os.path.join(HERE, 'demo_library.py'), dest, '--no-delu'], check=True)


def read(path):
    """A bundle's files by path, inflated."""
    data = open(path, 'rb').read()
    if data.startswith(b'QMZ1'):
        data = zlib.decompress(data[4:])
    files, at = {}, 0
    while at < len(data):
        l = struct.unpack_from('<I', data, at)[0]; at += 4
        p = data[at:at + l].decode(); at += l
        l = struct.unpack_from('<I', data, at)[0]; at += 4
        files[p] = data[at:at + l]; at += l
    return files


def build(out, tmp):
    lib = os.path.join(tmp, 'lib')
    stage(lib)
    bundle.pack(lib, out, inline_pictures=True)
    # The sibling `<name>.seed.json` serves the web page's refresh; this bundle carries the
    # same manifest inside (`.web/seed.json`), which the app checks when it unpacks it.
    sibling = (out[:-len('.qmdb')] if out.endswith('.qmdb') else out) + '.seed.json'
    if os.path.exists(sibling):
        os.remove(sibling)


# A model value that names the stand-in client would show in every card's meta line on a fresh
# install (guard no-mock): the shipped seed never carries one, whatever staging includes.
MOCK_MODEL = re.compile(rb'"model"\s*:\s*"mock"')


def mock_models(files):
    """The bundle files that give an annotation, reply or relation the model `mock`."""
    return sorted(p for p, data in files.items() if MOCK_MODEL.search(data))


def verify(path, tmp):
    """The committed bundle against the seed as it stages now. `.web/times` is relative to
    the day it was packed (a note's age), so its bytes are not compared: its paths are."""
    fresh = os.path.join(tmp, 'fresh.qmdb')
    build(fresh, tmp)
    try:
        committed = read(path)
    except (OSError, zlib.error, struct.error, UnicodeDecodeError) as e:
        print(f'{path} is not a readable bundle: {e}', file=sys.stderr)
        return 1
    now = read(fresh)
    mocked = sorted(set(mock_models(committed)) | set(mock_models(now)))
    if mocked:
        print(f'{path} ships a mock model in {len(mocked)} files: {", ".join(mocked[:10])}', file=sys.stderr)
        return 1
    problems = []
    missing, extra = sorted(set(now) - set(committed)), sorted(set(committed) - set(now))
    problems += [f'missing {p}' for p in missing] + [f'extra {p}' for p in extra]
    for p in sorted(set(now) & set(committed)):
        if p != '.web/times' and now[p] != committed[p]:
            problems.append(f'{p} differs')
    if problems:
        print(f'{path} is not the seed staged now: {len(problems)} differences', file=sys.stderr)
        for p in problems[:10]:
            print(f'  {p}', file=sys.stderr)
        print('Regenerate it: python3 platforms/web/demo_bundle.py apps/delu-pad/demo/demo.qmdb', file=sys.stderr)
        return 1
    print(f'{path}: {len(committed)} files match the seed')
    return 0


def main():
    args = [a for a in sys.argv[1:] if not a.startswith('--')]
    tmp = tempfile.mkdtemp(prefix='delu-demo-bundle.')
    try:
        if '--verify' in sys.argv:
            if len(args) != 1:
                sys.exit('usage: demo_bundle.py --verify <file.qmdb>')
            return verify(args[0], tmp)
        if len(args) != 1:
            sys.exit('usage: demo_bundle.py <out.qmdb> | --verify <file.qmdb>')
        out = args[0]
        os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
        build(out, tmp)
        return 0
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == '__main__':
    sys.exit(main())
