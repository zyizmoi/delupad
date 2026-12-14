#!/usr/bin/env python3
"""Pack a Delupad library folder into one .qmdb bundle for the web build.

A bundle is a run of [u32 LE path length][path][u32 LE data length][data], paths
relative to the library and joined with '/'. src/web.rs unpacks it into memory.
Pictures stay out of the bundle (all of .assets/, and any other picture, e.g. a
vault's .attachments/ that Markdown links to): they are copied next to it, into
<out without .qmdb>/, and listed in the bundle's .web/lazy, so the page fetches
each one when it is first shown (shrink them first: platforms/web/README.md). Absolute
paths into the library (an import writes them) become library-relative. The
bundle itself is `QMZ1` + zlib: a static host serves .qmdb uncompressed.

`--inline-pictures` packs the pictures too and leaves `.web/lazy` empty: the
first-launch bundle of the native and Android builds (platforms/web/demo_bundle.py)
is unpacked onto a disk, where there is no lazy fetcher.

usage: platforms/web/bundle.py <library dir> <out.qmdb> [--inline-pictures]
       platforms/web/bundle.py --check-no-delu <bundle.qmdb>...   fail if any bundle carries
                 Delu annotation sidecars or a relations log (shipped builds must not)
"""
import hashlib, io, json, os, re, shutil, struct, sys, zlib

SKIP = {'.DS_Store'}
PICTURES = ('.jpg', '.jpeg', '.png', '.gif', '.webp')
# The hash of the last shipped welcome note (before the Delu wording, B7-1). A browser
# that has no seed manifest yet may replace a file only when its bytes are one we know.
LEGACY = ['446e72ee3c55a133479bc1549864cf1826aa767b5067a9680e128b7abe216082']


def pack(root, out, inline_pictures=False):
    root = os.path.abspath(root)
    lazy_dir = out[:-len('.qmdb')] if out.endswith('.qmdb') else out + '.files'
    prefixes = {root + '/', os.path.realpath(root) + '/'}
    n = size = 0
    lazy = []
    payload = []  # (library path, packed bytes) of the seed notes, for the manifest
    shutil.rmtree(lazy_dir, ignore_errors=True)

    # Every [[link]] in the welcome note names a note in this library, case-insensitively (audit #33):
    # a broken promise fails the build rather than shipping.
    def check_welcome():
        path = os.path.join(root, 'Welcome to Delupad.md')
        if not os.path.isfile(path):
            return
        text = open(path, encoding='utf-8').read()
        if 'second reader' in text.lower():
            sys.exit(f'bundle: {path}: the old "second reader" wording')
        stems = set()
        for dirpath, _, files in os.walk(root):
            for name in files:
                if name.endswith('.md'):
                    rel = os.path.relpath(os.path.join(dirpath, name), root).replace(os.sep, '/')
                    stems.add(rel[:-3].lower())
                    stems.add(name[:-3].lower())
        for m in re.finditer(r'\[\[([^\]]+)\]\]', text):
            target = m.group(1).split('|')[0].split('#')[0].strip().lower()
            if target and target not in stems:
                sys.exit(f'bundle: {path}: [[{m.group(1)}]] names no .md file')

    check_welcome()

    def put(f, rel, data):
        rel = rel.encode()
        f.write(struct.pack('<I', len(rel)) + rel + struct.pack('<I', len(data)) + data)

    f = io.BytesIO()
    for dirpath, dirs, files in os.walk(root):
        dirs.sort()
        for name in sorted(files):
            if name in SKIP or name.endswith(('.bak', '.lock')): continue
            path = os.path.join(dirpath, name)
            rel = os.path.relpath(path, root).replace(os.sep, '/')
            data = open(path, 'rb').read()
            if not inline_pictures and (rel.startswith('.assets/') or name.lower().endswith(PICTURES)):
                os.makedirs(os.path.dirname(os.path.join(lazy_dir, rel)), exist_ok=True)
                shutil.copyfile(path, os.path.join(lazy_dir, rel))
                lazy.append(rel)
                continue
            if name.endswith(('.md', '.xml')):
                try:
                    text = data.decode()
                except UnicodeDecodeError:
                    # Not UTF-8: packed byte for byte, and the app reports it in its own words
                    # (docs/design/non-utf8-warning.md); decoding it here would rewrite the file.
                    pass
                else:
                    for p in prefixes: text = text.replace(p, '')
                    data = text.encode()
            put(f, rel, data)
            n += 1; size += len(data)
            # Seed-managed: everything but `.web/` metadata and `.delu/` device state.
            # Annotation sidecars and the relations log are seed files too when a bundle
            # carries them (the dev demo): listing them lets a later build that drops them
            # remove untouched copies from a saved library on refresh, instead of leaving
            # made-up reads there forever. A writer's own edits still differ by hash and stay.
            if not rel.startswith('.web/') and (
                not rel.startswith('.delu/')
                or rel.startswith('.delu/annotations/')
                or rel == '.delu/graph/relations.jsonl'
            ):
                payload.append((rel, data))
    put(f, '.web/lazy', '\n'.join(lazy).encode())
    # The seed manifest: the version is the payload's content address, so any seed edit changes it.
    payload.sort(key=lambda e: e[0])
    version = hashlib.sha256(b''.join(p.encode() + b'\0' + d for p, d in payload)).hexdigest()
    manifest = {
        'version': version,
        'files': {p: hashlib.sha256(d).hexdigest() for p, d in payload},
        'legacy': LEGACY,
    }
    put(f, '.web/seed.json', json.dumps(manifest, sort_keys=True, separators=(',', ':')).encode())
    sibling = (out[:-len('.qmdb')] if out.endswith('.qmdb') else out) + '.seed.json'
    with open(sibling, 'w', encoding='utf-8') as m:
        json.dump(manifest, m, indent=2, sort_keys=True)
        m.write('\n')
    raw = f.getvalue()
    open(out, 'wb').write(b'QMZ1' + zlib.compress(raw, 9))
    # The manifest shipped beside it must describe the bytes actually packed (the app trusts it
    # to decide what to replace): read the written bundle back and check every hash.
    probe = raw
    at = 0
    packed = {}
    while at < len(probe):
        l = struct.unpack_from('<I', probe, at)[0]; at += 4
        path = probe[at:at + l].decode(); at += l
        l = struct.unpack_from('<I', probe, at)[0]; at += 4
        packed[path] = probe[at:at + l]; at += l
    for path, digest in manifest['files'].items():
        if hashlib.sha256(packed.get(path, b'')).hexdigest() != digest:
            sys.exit(f'bundle: manifest hash for {path} does not match the packed bytes')
    again = hashlib.sha256(b''.join(p.encode() + b'\0' + packed[p] for p in sorted(manifest['files']))).hexdigest()
    if again != manifest['version']:
        sys.exit('bundle: manifest version does not match the packed bytes')
    print(f'{out}: {n} files, {size / 1e6:.1f} MB ({os.path.getsize(out) / 1e6:.2f} MB packed); '
          + ('pictures inside' if inline_pictures else
             f'{len(lazy)} pictures in {lazy_dir} '
             f'({sum(os.path.getsize(os.path.join(lazy_dir, r)) for r in lazy) / 1e6:.1f} MB)'))

def read_entries(path):
    """A bundle's entry paths, in packed order (QMZ1+zlib or raw)."""
    data = open(path, 'rb').read()
    if data.startswith(b'QMZ1'):
        data = zlib.decompress(data[4:])
    out, at = [], 0
    while at < len(data):
        l = struct.unpack_from('<I', data, at)[0]; at += 4
        out.append(data[at:at + l].decode()); at += l
        l = struct.unpack_from('<I', data, at)[0]; at += 4 + l
    return out


def delu_sidecars(entries):
    """Entries that are made-up Delu reads: annotation sidecars and the relations log."""
    return [p for p in entries
            if p.startswith('.delu/annotations/') or p == '.delu/graph/relations.jsonl']


def check_no_delu(paths):
    """Fail (exit 1) if any named bundle carries Delu sidecars. Returns the offenders."""
    bad = []
    for path in paths:
        for entry in delu_sidecars(read_entries(path)):
            bad.append(f'{path}: {entry}')
    if bad:
        for line in bad:
            print(f'bundle: shipped bundle carries a Delu sidecar: {line}', file=sys.stderr)
        sys.exit(1)
    print(f'bundle: no Delu sidecars in {len(paths)} bundle(s)')
    return bad


if __name__ == '__main__':
    if '--check-no-delu' in sys.argv:
        paths = [a for a in sys.argv[1:] if not a.startswith('--')]
        if not paths:
            sys.exit('usage: bundle.py --check-no-delu <bundle.qmdb>...')
        check_no_delu(paths)
        sys.exit(0)
    args = [a for a in sys.argv[1:] if not a.startswith('--')]
    if len(args) != 2:
        sys.exit('usage: bundle.py <library dir> <out.qmdb> [--inline-pictures] | --check-no-delu <bundle.qmdb>...')
    pack(args[0], args[1], '--inline-pictures' in sys.argv)
