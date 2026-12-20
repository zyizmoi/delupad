#!/usr/bin/env python3
"""Stages the demo library with the notes of design/mockup-ideas.html (links, keys, questions, tags) and packs it
as <out>.qmdb, for checking the mockup-ideas.html frames in the web build: open the page with ?lib=delu-graph.

Used by the dev build only (platforms/web/build.sh with FAST=1, which also turns on the dev-seed feature: a hashing
embedder for Similar and Same question, and Delu's proposals). The release build never has it.

usage: platforms/web/graph_variant.py <library dir> <out.qmdb>
"""
import os, shutil, subprocess, sys, tempfile

src, out = sys.argv[1:3]
here = os.path.dirname(os.path.abspath(__file__))
stage = tempfile.mkdtemp()

NOTES = {
    "Essays/Kerb pricing, a sketch.md": "---\nid: 01JET5W3CQ8M2K4N6P7R9S0TW1\ncreated: 2026-11-02\nexpands_on: [\"[[Stop making cities build parking]]\"]\n---\n# Kerb pricing, a sketch\n\nPrice the kerb properly and the permit schemes can go. Shoup\u2019s number is the one to beat, see [[Shoup \u2014 The High Cost of Free Parking]].\n",
    "Essays/Checklist before publishing.md": "# Checklist before publishing\n\nNext up: [[Stop making cities build parking]], once the sources are checked.\n",
    "Life admin/Permit lottery, how it works.md": "---\nid: 01JET5W3CQ8M2K4N6P7R9S0TW2\ncreated: 2026-03-20\ntags: [housing]\n---\n# Permit lottery, how it works\n\nThe permit is the only thing keeping our street usable for residents.\n",
    "Life admin/Minimum lot sizes are the same trick.md": "---\nid: 01JET5W3CQ8M2K4N6P7R9S0TW3\ncreated: 2026-11-20\n---\n# Minimum lot sizes are the same trick\n\nMinimum lot sizes are the same trick, a rule that makes housing cost more.\n",
    "Reading notes/Buffalo after the minimums.md": "# Buffalo after the minimums\n\nBuffalo dropped its minimums in 2017 and the city kept working. Shoup predicted exactly this, see [[Shoup \u2014 The High Cost of Free Parking]].\n",
    "Journal/Weekly review, 30 Nov.md": "# Weekly review, 30 Nov\n\nFinish the parking draft before Friday. [[Stop making cities build parking]]\n",
    "Journal/Weekly review, 2 Nov.md": "# Weekly review, 2 Nov\n\nWhat was the streak actually for?\n",
}
def check_anchor(text, a):
    """The offsets name the quote in the whole text, as the app counts them (a span that names other words is a bug)."""
    assert text[a["start"]:a["end"]] == a["exact"], "anchor offsets do not hold the quote: " + a["exact"]
    assert text[max(0, a["start"] - 32):a["start"]] == a["prefix"] and text[a["end"]:a["end"] + 32] == a["suffix"]


try:
    shutil.copytree(src, stage + "/lib", dirs_exist_ok=True)
    for rel, text in NOTES.items():
        path = os.path.join(stage, "lib", rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        open(path, "w", encoding="utf-8").write(text)
    def append(rel, text):
        p = os.path.join(stage, "lib", rel)
        with open(p, "a", encoding="utf-8") as f:
            f.write(text)
    # the essay: links out, and the two questions the mockup shows
    append("Essays/Stop making cities build parking.md", "\nWho pays for the kerb?\n")
    shoup = "Reading notes/Shoup \u2014 The High Cost of Free Parking.md"
    t = open(os.path.join(stage, "lib", shoup), encoding="utf-8").read()
    open(os.path.join(stage, "lib", shoup), "w", encoding="utf-8").write("---\nsupports: [\"[[Stop making cities build parking]]\"]\n---\n" + t + "\nFree parking is a subsidy paid by everyone.\n")
    append("Life admin/Newsletter ideas, winter.md", "\nWho actually pays for street parking?\n")
    # two more tensions, as contradiction notes of Delu (design/mockup-ideas.html, Tensions)
    import json, re
    def anchor_of(text, quote):
        """The anchor as the app writes it (delu_annot::Anchor): offsets in chars of the whole file, frontmatter
        included, and up to 32 chars of context each side. The quote must be in the note exactly once."""
        assert text.count(quote) == 1, "the quote must appear once: " + quote
        i = text.index(quote)
        a = {"exact": quote, "prefix": text[max(0, i - 32):i], "suffix": text[i + len(quote):i + len(quote) + 32], "start": i, "end": i + len(quote)}
        check_anchor(text, a)
        return a
    def tension(n, note_id, note_rel, quote, other_id, other_quote, body):
        text = open(os.path.join(stage, "lib", note_rel), encoding="utf-8").read()
        a = {"id": "01JET5W3CQ8M2K4N6P7R9S0TZ" + "ABCDEFGH"[n], "note_id": note_id, "kind": "contradiction", "by": "ai",
             "anchor": anchor_of(text, quote),
             "title": "Contradicts an earlier note", "body": body, "severity": "medium", "state": "open", "replies": [],
             "at": "@NOW-%d@" % (n * 60000 + 120000), "updated_at": "@NOW-%d@" % (n * 60000 + 120000), "model": "claude-sonnet-4-5",
             "sources": [{"note_id": other_id, "block_id": "b1", "quote": other_quote}]}
        ev = {"type": "created", "event_id": "evt%d" % n, "at": a["at"], "annotation": a}
        d = os.path.join(stage, "lib", ".delu", "annotations")
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, note_id + ".jsonl"), "a", encoding="utf-8") as f:
            f.write(re.sub(r'"(@NOW-\d+@)"', r"\1", json.dumps(ev, ensure_ascii=False)) + "\n")
    tension(0, "01JET5W3CQ8M2K4N6P7R9S0TW1", "Essays/Kerb pricing, a sketch.md", "Price the kerb properly and the permit schemes can go.",
            "01JET5W3CQ8M2K4N6P7R9S0TW2", "The permit is the only thing keeping our street usable for residents.", "Both can be true if you mean different streets. Which do you mean?")
    boring = "Essays/In defence of boring software.md"
    habits = "Essays/Why I quit tracking habits.md"
    # an earlier note a contradiction quotes needs its id and a date: the margin card names it
    # "Why I quit tracking habits · 19 Sep" (QA 47 item 6; the base notes carry neither)
    for rel, nid, made, line in ((boring, "01JET5W3CQ8M2K4N6P7R9S0TW4", "2026-11-28", "Pick the dull tool and keep it for ten years."), (habits, "01JET5W3CQ8M2K4N6P7R9S0TW5", "2026-09-19", "I kept the tool for six weeks. Switching is half the fun.")):
        p = os.path.join(stage, "lib", rel)
        t = open(p, encoding="utf-8").read()
        t = t.replace("---\n", "---\nid: " + nid + "\ncreated: " + made + "\n", 1) + "\n" + line + "\n"
        open(p, "w", encoding="utf-8").write(t)
    tension(1, "01JET5W3CQ8M2K4N6P7R9S0TW4", boring, "Pick the dull tool and keep it for ten years.",
            "01JET5W3CQ8M2K4N6P7R9S0TW5", "I kept the tool for six weeks. Switching is half the fun.", "Is the habit tracker an exception, or is the ten-year rule softer than it sounds?")
    subprocess.run([sys.executable, here + "/bundle.py", stage + "/lib", out], check=True)
finally:
    shutil.rmtree(stage, ignore_errors=True)
