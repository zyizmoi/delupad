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
    # the palette frames search "che": the mockup lists these two notes beside "Flat hunt"
    for folder, title, body in (("Essays", "Checklist before publishing", "Read it aloud once more, then publish."), ("Reading notes", "Cheap talk and costly signals", "Signals only mean something when they cost.")):
        with open(f"{stage}/lib/{folder}/{title}.md", "w", encoding="utf-8") as f:
            f.write(f"# {title}\n\n{body}\n")
    subprocess.run([sys.executable, here + "/bundle.py", stage + "/lib", out], check=True)
    # a second pack for the palette frames: only the three notes of the mockup match "che"
    def sub(path, a, b):
        t = open(path, encoding="utf-8").read().replace(a, b)
        open(path, "w", encoding="utf-8").write(t)
    sub(note, "spaces attached", "spaces included")
    sub(stage + "/lib/Welcome to Delu Pad.md", "Check me", "Ask")
    sub(stage + "/lib/Parking, March notes.md", "land was cheap", "land was low-priced")
    sub(stage + "/lib/Reading notes/Shoup \u2014 The High Cost of Free Parking.md", "to check against", "to test against")
    sub(stage + "/lib/Life admin/Flat hunt \u2014 shortlist.md", "Not doing the permit lottery again.\n", "Not doing the permit lottery again. Check the Meyer St flat on Saturday.\n")
    sub(stage + "/lib/Life admin/Flat hunt \u2014 shortlist.md", "\nCheck the Meyer St flat on Saturday.\n", "\n")
    subprocess.run([sys.executable, here + "/bundle.py", stage + "/lib", out.replace(".qmdb", "-pal.qmdb")], check=True)
finally:
    shutil.rmtree(stage, ignore_errors=True)
