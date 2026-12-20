#!/usr/bin/env python3
"""Stages the demo library with the content the mobile mockup shows and packs it as <out>.qmdb.

Used by the dev build only (platforms/web/build.sh with FAST=1) to check the mockup-mobile.html frames: open the page with
?lib=delu-phone (390 px frames, an abridged essay and only the #cities tag) or ?lib=delu-tablet (the full
essay). Both carry the mockup's Argue-back thread on the fallacy note, only the three essays the library
lists, and last-changed times (.web/times) so the rows read "2 min ago", "yesterday" and a date the same way
on every run. Add ?scroll=<px> to put the document at a fixed scroll position. The release build never
contains this.

usage: platforms/web/parity_variant.py <library dir> <out.qmdb> [phone|tablet]
"""
import datetime, glob, os, re, shutil, subprocess, sys, tempfile

src, out = sys.argv[1:3]
kind = sys.argv[3] if len(sys.argv) > 3 else "phone"
here = os.path.dirname(os.path.abspath(__file__))
stage = tempfile.mkdtemp()
USER_REPLY = "The motive is the story, though. It is why reform stalls."
AI_REPLY = ("That is a claim about incentives, and a fair one. The sentence as written is about character. "
            "Which one do you want to defend?")
try:
    shutil.copytree(src, stage + "/lib", dirs_exist_ok=True)
    lib = stage + "/lib"
    essays = lib + "/Essays"
    keep = {"Stop making cities build parking.md", "In defence of boring software.md", "Why I quit tracking habits.md"}
    for f in os.listdir(essays):
        if f.endswith(".md") and f not in keep:
            os.remove(os.path.join(essays, f))
    order = lib + "/.delu/folder-order"
    if os.path.exists(order):  # the mockup has Essays open and Reading notes closed
        t = open(order, encoding="utf-8").read().replace("Reading notes +\n", "Reading notes\n").replace("Essays\nEssays/*", "Essays +\nEssays/*", 1)
        open(order, "w", encoding="utf-8").write(t)
    note = essays + "/Stop making cities build parking.md"
    if kind == "phone" and os.path.exists(lib + "/.web/home"):
        os.remove(lib + "/.web/home")  # the phone opens on its library, not on a note
    if kind == "phone":
        text = open(note, encoding="utf-8").read()
        text = text.replace("tags: [cities, housing]", "tags: [cities]")
        text = text.replace(" A café owes so many per hundred square metres, an apartment so many per bedroom, a bowling alley so many per lane.", "")
        text = text.replace("And the bill is real even though nobody is handed it:", "And the bill is real:")
        text = text.replace(", so the fear of chaos looks overblown.", ".")
        open(note, "w", encoding="utf-8").write(text)
    # the Argue-back thread of the mockup: your answer, then Delu's
    for path in glob.glob(lib + "/.delu/annotations/*.jsonl"):
        t = open(path, encoding="utf-8").read()
        t = re.sub(
            r'\{"id": "(01JET5W3CQ8M2K4N6P7R9S0TVR)", "by": "user", "body": "[^"]*", "at": (@NOW-\d+@)\}',
            lambda m: ('{"id": "%s", "by": "user", "body": "%s", "at": @NOW-120000@}, '
                       '{"id": "01JET5W3CQ8M2K4N6P7R9S0TVS", "by": "ai", "model": "claude-sonnet-4-5", "body": "%s", "at": @NOW-90000@}')
            % (m.group(1), USER_REPLY, AI_REPLY), t)
        open(path, "w", encoding="utf-8").write(t)
    # last-changed times, in ms before now
    today = datetime.date.today()
    nov28 = datetime.date(today.year if today > datetime.date(today.year, 11, 28) else today.year - 1, 11, 28)
    days = max((today - nov28).days, 3)
    times = {
        "Essays/Stop making cities build parking.md": 2 * 60_000,
        "Essays/In defence of boring software.md": 86_400_000 + 1_000,
        "Essays/Why I quit tracking habits.md": days * 86_400_000,
    }
    os.makedirs(lib + "/.web", exist_ok=True)
    open(lib + "/.web/times", "w", encoding="utf-8").write("".join("%s\t%d\n" % kv for kv in times.items()))
    subprocess.run([sys.executable, here + "/bundle.py", lib, out], check=True)
    # a second pack for the palette frames: the mockup lists these two notes beside "Flat hunt" for "che",
    # and only those three notes match
    for folder, title, body in (("Essays", "Checklist before publishing", "Read it aloud once more, then publish."), ("Reading notes", "Cheap talk and costly signals", "Signals only mean something when they cost.")):
        with open(f"{lib}/{folder}/{title}.md", "w", encoding="utf-8") as f:
            f.write(f"# {title}\n\n{body}\n")
    def sub(path, a, b):
        t = open(path, encoding="utf-8").read().replace(a, b)
        open(path, "w", encoding="utf-8").write(t)
    sub(note, "spaces attached", "spaces included")
    sub(lib + "/Welcome to Delupad.md", "Check me", "Ask")
    sub(lib + "/Parking, March notes.md", "land was cheap", "land was low-priced")
    sub(lib + "/Reading notes/Shoup \u2014 The High Cost of Free Parking.md", "to check against", "to test against")
    sub(lib + "/Life admin/Flat hunt \u2014 shortlist.md", "Not doing the permit lottery again.\n", "Not doing the permit lottery again. Check the Meyer St flat on Saturday.\n")
    sub(lib + "/Life admin/Flat hunt \u2014 shortlist.md", "\nCheck the Meyer St flat on Saturday.\n", "\n")
    subprocess.run([sys.executable, here + "/bundle.py", lib, out.replace(".qmdb", "-pal.qmdb")], check=True)
finally:
    shutil.rmtree(stage, ignore_errors=True)
