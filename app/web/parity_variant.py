#!/usr/bin/env python3
"""Stages the demo library as the phone mockup sets its essay (design/mockup-mobile.html shows an
abridged first paragraph and only the #cities tag at 390 px) and packs it as <out>.qmdb.

Used by the dev build only (web/build.sh with FAST=1) to check design/mobile/phone-*.png: open the
page with ?lib=delu-phone. The release build never contains it.

usage: web/parity_variant.py <library dir> <out.qmdb>
"""
import os, shutil, subprocess, sys, tempfile

src, out = sys.argv[1:3]
here = os.path.dirname(os.path.abspath(__file__))
stage = tempfile.mkdtemp()
try:
    shutil.copytree(src, stage + "/lib", dirs_exist_ok=True)
    note = stage + "/lib/Essays/Stop making cities build parking.md"
    text = open(note, encoding="utf-8").read()
    text = text.replace("tags: [cities, housing]", "tags: [cities]")
    text = text.replace(" A café owes so many per hundred square metres, an apartment so many per bedroom, a bowling alley so many per lane.", "")
    text = text.replace("And the bill is real even though nobody is handed it:", "And the bill is real:")
    text = text.replace(", so the fear of chaos looks overblown.", ".")
    open(note, "w", encoding="utf-8").write(text)
    subprocess.run([sys.executable, here + "/bundle.py", stage + "/lib", out], check=True)
finally:
    shutil.rmtree(stage, ignore_errors=True)
