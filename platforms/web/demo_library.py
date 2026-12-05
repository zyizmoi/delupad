#!/usr/bin/env python3
"""Stages the show-off library (platforms/web/delu-demo, about 150 plain Markdown notes) with what Delu
would have left behind after a few weeks of use, so it looks alive before any AI call:

- margin notes and contradictions as annotation sidecars (.delu/annotations/<note id>.jsonl)
- proposed relations in the decision log (.delu/graph/relations.jsonl, docs/spec/specs/idea-visualisation.md 8.3)
- four pinned notes (.delu/library/meta/demoseed.json, a device file like any other device's)
- last-changed times from each note's "created" date, so Today is not the whole library

The notes themselves are copied as they are. Every quote a sidecar or a proposal uses is checked against
its note first, and so is every [[wikilink]]: a quote or link that no longer matches fails here, not in the app.

usage: platforms/web/demo_library.py <dest dir>            for the web bundle: times stay "@NOW-<ms>@" and
                                                           .web/times, which src/web.rs turns into real times
       platforms/web/demo_library.py <dest dir> --native   for a folder the Mac app opens: real times, file mtimes
       platforms/web/demo_library.py --check               only the checks

The web bundle is packed by platforms/web/build.sh (FAST=1) as libraries/delu-demo.qmdb: ?lib=delu-demo, or
'just web-demo' (scripts/web-demo.sh). 'just dev-demo' (scripts/mac-demo.sh) stages it into target/demo-home.
"""
import datetime, hashlib, json, os, re, shutil, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, "delu-demo")
MODEL = "mock"
MIN, HOUR, DAY = 60_000, 3_600_000, 86_400_000

ESSAY = "Essays/A street is a room without a ceiling.md"
LIVELY = "Cities/Against the lively street.md"
SLEEP = "Essays/Sleep is not a debt you can repay.md"
LIE_IN = "Sleep/The weekend lie-in works.md"
TALENT = "Essays/Talent is a rumour.md"
SEE_BETTER = "Drawing/Some people just see better.md"
SLOW = "Essays/Slowness is a feature.md"
CALL = "Ines/The call that could not wait.md"
RULES = "Sleep/Rules for the bedroom.md"
EIGHT = "Ines/Eight hours apart.md"
AGAINST = "Snailbox/Snailbox, the case against.md"
IDEA = "Snailbox/Snailbox, the idea.md"

# (note, kind, quote, title, body, extras). Delu's words: a title of at most 8 words, a body of at most 60.
# "ago" is how long before now the note was made, in ms. A contradiction names the earlier note and its quote.
MARGIN = [
    (ESSAY, "counterpoint", "People sit where there are places to sit, and they stay where other people are already staying.",
     "Seats, or what the seats face?",
     "Your own count has a square with thirty places to sit and three people after dark. Seats may be necessary without being enough.",
     {"ago": 3 * MIN}),
    (ESSAY, "evidence_gap", "Streets with seating see less crime than streets without it.",
     "Which study?",
     "The next sentence says you read this somewhere. A reader cannot check somewhere, and the section rests on it.",
     {"ago": 3 * MIN, "question": "Where did you read it?"}),
    (ESSAY, "assumption", "Put a bench outside every third doorway and the street would look after itself.",
     "Who looks after the bench?",
     "This holds only if somebody maintains the bench and nobody objects to who sits on it. Councils take benches out for that reason. Are you arguing they are wrong to?",
     {"ago": 2 * MIN}),
    (ESSAY, "fallacy", "Every city I have loved had benches, so benches are what make a city lovable.",
     "Loved cities are a small sample",
     "The cities you loved are the ones you chose to stay in. A city you left after a day may have had benches too.",
     {"ago": 2 * MIN, "fallacy": "hasty_generalisation", "question": "What would a counterexample look like?",
      "replies": [("user", "Cathedral Square. Thirty benches and I do not love it. Noted.", 1 * MIN)]}),
    (ESSAY, "contradiction", "Give me the loud street. A still street is a street with no one looking after it.",
     "Contradicts an earlier note",
     "Both can be true if one is a street to visit and the other a street to live on.",
     {"ago": 2 * MIN, "state": "pinned", "question": "Which street is this essay about?",
      "source": (LIVELY, "The still street is the one I trust. On the still street I sleep.")}),
    (ESSAY, "highlight", "a street is a room without a ceiling", "", "", {"ago": 4 * MIN, "user": True}),
    (ESSAY, "comment", "a street is a room without a ceiling", "", "Title? Or is it too pleased with itself.", {"ago": 4 * MIN, "user": True}),
    (SLEEP, "contradiction", "A long morning in bed at the weekend does not repay the sleep lost in the week.",
     "Contradicts an earlier note",
     "Both can be true if feeling level and being sharp are different things.",
     {"ago": 2 * DAY, "question": "Which one does Monday measure?",
      "source": (LIE_IN, "A long morning in bed at the weekend repays the sleep lost in the week.")}),
    (SLEEP, "steelman", "A debt is something you can settle.",
     "The case for calling it a debt",
     "Strongest opposing case, not a verdict: part of the loss does come back after recovery nights, so a debt repaid at a poor rate may describe it better than no debt at all.",
     {"ago": 2 * DAY}),
    (TALENT, "contradiction", "Nobody is born seeing better than anybody else.",
     "Contradicts an earlier note",
     "Both can be true if seeing is partly a head start and mostly practice.",
     {"ago": 5 * DAY, "question": "How much of the gap do you think practice closes?",
      "source": (SEE_BETTER, "Ines saw better than I did when we were seven, before either of us had practised anything.")}),
    (TALENT, "question", "Nothing about my eyes changed. I just looked for longer.",
     "Is looking longer the skill?",
     "If looking for longer is what changed in you, was the child at the other end of the table simply looking for longer too?",
     {"ago": 5 * DAY}),
    (SLOW, "contradiction", "A message that waits a week means more than a message that arrives at once.",
     "Contradicts an earlier note",
     "Both can be true if what a message means depends on what it is for.",
     {"ago": 9 * DAY, "question": "Is this a claim about ordinary weeks only?",
      "source": (CALL, "If that call had waited a week it would have meant nothing. It mattered because it came at once.")}),
    (RULES, "contradiction", "The phone sleeps in the kitchen. No exceptions, not even for good news.",
     "Contradicts an earlier note",
     "One of these is the rule and the other is what you do.",
     {"ago": 12 * DAY, "question": "Which do you want to keep?",
      "source": (EIGHT, "I sleep with the phone on the pillow and the ringer on, because her working day is my night.")}),
    (AGAINST, "contradiction", "People love the idea of writing letters far more than they love writing letters.",
     "Contradicts an earlier note",
     "Both can be true if missing post and writing post are two different appetites.",
     {"ago": 6 * DAY, "question": "Which of the two would somebody pay for?",
      "source": (IDEA, "Snailbox is post for people who miss post: you write when you like, and it is delivered next Sunday.")}),
]

# (relation, first note, second note, quote in the first, quote in the second, Delu's one-line reason, ms ago).
# For supports and expands_on the first note is the one that backs up or expands on the second.
PROPOSED = [
    ("supports", "Cities/Corner shops are infrastructure.md", ESSAY,
     "The woman at the corner shop knows who belongs on the block and who is lost.",
     "A street is watched by the people who use it, or it is not watched at all.",
     "Both say a street is watched by its ordinary users. Is the shop the evidence the essay leans on?", 40 * MIN),
    ("expands_on", "Snailbox/Delay as a design material.md", SLOW,
     "Delay is a material, like wood. You can cut it to length.",
     "The wait is not a cost of the letter. The wait is the letter.",
     "One calls delay a material, the other calls the wait the letter. Is this the same claim with the feeling taken out?", 38 * MIN),
    ("pulls_against", "Drawing/The 6 a.m. sketch.md", "Sleep/Early rising is overrated.md",
     "The hour before eight in the morning is the only honest drawing hour I have.",
     "I have kept a record, and no drawing I made before eight in the morning was worth keeping.",
     "One note calls the early hour the only honest one, the other keeps nothing drawn in it. Which holds?", 36 * MIN),
    ("same_question", "Essays/Friendship is mostly logistics.md", "Snailbox/Snailbox, the case against.md",
     "What do I actually owe a friend who is far away?",
     "What does a far-away friend actually need from me?",
     "Both ask what distance asks of a friend, one from each end. Is it one question?", 34 * MIN),
    ("supports", "Cities/Night walk, Harbour Street.md", "Cities/The bench test.md",
     "I counted four benches between the ferry and the bakery, and every one of them had somebody on it at eleven at night.",
     "Count the benches on a street and you have counted how long the street expects you to stay.",
     "A night count of full benches beside a rule about counting them. Is the walk the first result of the test?", 32 * MIN),
]

# The sidebar's Pinned list, top first.
PINNED = [ESSAY, "Ines/Ines.md", "Snailbox/Snailbox, the idea.md", "Sleep/Sleep log, November.md"]
# Changed a moment ago, whatever their "created" says: (path, ms ago).
RECENT = [(ESSAY, 2 * MIN), ("Essays/Cities should build for the tired.md", 50 * MIN), ("Ines/Visit to Lisbon, plan.md", 3 * HOUR)]
DIRECTED = {"supports", "expands_on"}
# A pulls_against or contradicts key would be read too, but a tension you only named has no passages to show side by
# side, so the library's tensions are all contradictions Delu found (above) or proposes (below).
RELATION_KEYS = ("supports", "expands_on", "pulls_against", "same_question", "related", "up", "contradicts", "elaborates")


def fail(msg):
    sys.exit("demo_library: " + msg)


def read_notes(root):
    notes = {}
    for d, dirs, files in os.walk(root):
        dirs[:] = sorted(x for x in dirs if not x.startswith("."))
        for f in sorted(files):
            if f.endswith(".md"):
                p = os.path.join(d, f)
                notes[os.path.relpath(p, root).replace(os.sep, "/")] = open(p, encoding="utf-8").read()
    return notes


def split(text):
    """(frontmatter without the fences, body, char offset of the body in the note)."""
    m = re.match(r"---\n(.*?\n)---\n", text, re.S)
    return (m.group(1), text[m.end():], m.end()) if m else ("", text, 0)


def note_id(text):
    m = re.search(r"^id: *(\S+)$", split(text)[0], re.M)
    return m.group(1) if m else None


def created(text):
    m = re.search(r"^created: *(\d{4})-(\d\d)-(\d\d)$", split(text)[0], re.M)
    return datetime.datetime(int(m.group(1)), int(m.group(2)), int(m.group(3)), 18, 0) if m else None


def resolve(notes, name):
    """A wikilink target as the app resolves it: a path, or a file name without its extension, any case."""
    want = name.strip().lower()
    hits = [p for p in notes if p[:-3].lower() == want or p[:-3].lower().rsplit("/", 1)[-1] == want]
    return min(hits, key=lambda p: (p.count("/"), len(p))) if hits else None


def check(notes):
    for path, text in notes.items():
        for target in re.findall(r"\[\[([^\]]+)\]\]", text):
            name, _, _alias = target.partition("|")
            name, _, heading = name.partition("#")
            to = resolve(notes, name)
            if not to:
                fail(f"{path}: [[{target}]] points at no note")
            if heading and not re.search(r"^#+ +" + re.escape(heading.strip()) + r" *$", notes[to], re.M):
                fail(f"{path}: [[{target}]]: {to} has no heading '{heading}'")
        for key in RELATION_KEYS:
            if re.search(rf"^{key}:", split(text)[0], re.M) and not re.search(rf'^{key}:\n(  - "\[\[[^\]]+\]\]"\n)+', split(text)[0], re.M):
                fail(f"{path}: {key}: is not a list of quoted wikilinks")
    ids = [note_id(t) for t in notes.values() if note_id(t)]
    if len(ids) != len(set(ids)):
        fail("two notes share an id")
    for note, _kind, quote, title, body, x in MARGIN:
        places(notes, note, quote)
        if not note_id(notes[note]):
            fail(f"{note}: a note with margin notes needs an id")
        if len(title.split()) > 8 or len(body.split()) > 60:
            fail(f"margin note '{title}' is too long")
        if "source" in x:
            other, other_quote = x["source"]
            places(notes, other, other_quote)
            if not note_id(notes[other]):
                fail(f"{other}: a note a contradiction quotes needs an id")
    for rel, a, b, qa, qb, reason, _ago in PROPOSED:
        places(notes, a, qa), places(notes, b, qb)
        if len(reason) > 140 or "\n" in reason:
            fail(f"reason too long: {reason}")
        # a note that already has its id is not rewritten when Delu first reads it, so the proposal's basis holds
        for n in (a, b):
            if not note_id(notes[n]):
                fail(f"{n}: a note in a proposal needs an id")
    for p in PINNED + [r[0] for r in RECENT]:
        if p not in notes:
            fail(f"no such note: {p}")


def places(notes, path, quote):
    """Char offsets of the quote in the whole note; it must be there once."""
    text = notes.get(path) or fail(f"no such note: {path}")
    if text.count(quote) != 1:
        fail(f"{path}: the quote must appear exactly once: {quote!r}")
    i = text.index(quote)
    return i, i + len(quote)


def stamp(ago):
    return "@NOW-%d@" % ago


def anchor_in_block(notes, path, quote):
    """The anchor the margin uses: offsets inside the quote's own paragraph of the body (as demo_filler.py)."""
    body = split(notes[path])[1]
    para = next(p for p in body.split("\n\n") if quote in p)
    i = para.index(quote)
    return {"exact": quote, "prefix": para[max(0, i - 32):i], "suffix": para[i + len(quote):i + len(quote) + 32], "start": i, "end": i + len(quote)}


def annotations(notes):
    """Sidecar text by note id: one "created" event a line."""
    out = {}
    for n, (note, kind, quote, title, body, x) in enumerate(MARGIN):
        nid, at = note_id(notes[note]), stamp(x["ago"])
        a = {"id": "01JFDEM0ANN000000000000%03d" % n, "note_id": nid, "kind": kind, "by": "user" if x.get("user") else "ai",
             "anchor": anchor_in_block(notes, note, quote), "title": title, "body": body, "severity": "medium",
             "state": x.get("state", "open"), "at": at, "updated_at": at,
             "replies": [{"id": "01JFDEM0REP000000000000%03d" % n, "by": by, "body": text, "at": stamp(ago)} for by, text, ago in x.get("replies", [])]}
        if not x.get("user"):
            a["model"] = MODEL
        if "fallacy" in x:
            a["fallacy_name"] = x["fallacy"]
        if "question" in x:
            a["question_for_author"] = x["question"]
        if "source" in x:
            other, other_quote = x["source"]
            a["sources"] = [{"note_id": note_id(notes[other]), "block_id": "b1", "quote": other_quote}]
        ev = {"type": "created", "event_id": "demo-ev%d" % n, "at": at, "annotation": a}
        out[nid] = out.get(nid, "") + json.dumps(ev, ensure_ascii=False) + "\n"
    return out


def fnv1a(text):
    h = 0xCBF29CE484222325
    for b in text.encode("utf-8"):
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def edge_id(rel, a, b):
    """delu_graph::EdgeId::derive with no evidence key: undirected relations sort their ends."""
    if rel not in DIRECTED and a > b:
        a, b = b, a
    h = hashlib.sha256()
    for part in (rel, a, b, ""):
        h.update(part.encode("utf-8") + b"\0")
    return h.digest()[:13].hex()


def evidence(notes, path, quote):
    text = notes[path]
    s, e = places(notes, path, quote)
    body_at = split(text)[2]
    # the index of the top-level block the quote is in: the demo notes keep one blank line between blocks
    block = len([c for c in re.split(r"\n{2,}", text[body_at:e]) if c.strip()]) - 1
    return {"note": path, "block": max(block, 0),
            "anchor": {"exact": quote, "prefix": text[max(0, s - 32):s], "suffix": text[e:e + 32], "start": s, "end": e}}


def relations(notes):
    """The decision log: one "proposed" event a line, as delu_graph::check_relation would have written it."""
    out = ""
    for n, (rel, a, b, qa, qb, reason, ago) in enumerate(PROPOSED):
        ev = {"ev": "proposed", "eid": "demo-rel%d" % n, "edge": edge_id(rel, a, b), "type": rel, "a": a, "b": b,
              "evidence": [evidence(notes, a, qa), evidence(notes, b, qb)], "by": "ai", "model": MODEL, "reason": reason,
              "confidence": 9000, "basis": "%016x%016x" % (fnv1a(notes[a]), fnv1a(notes[b])), "at": stamp(ago)}
        out += json.dumps(ev, ensure_ascii=False) + "\n"
    return out


def pins():
    """A device's metadata file: reading merges every device's, so these are pins until someone unpins them."""
    items = {"demo-pin-%d" % i: {"path": [p, 1], "pinned": [True, 1], "pin_order": ["a%d" % i, 1]} for i, p in enumerate(PINNED)}
    return json.dumps({"v": 1, "device": {"id": "demoseed", "name": "Demo seed", "platform": "seed"}, "items": items}, indent=1)


def ages(notes):
    """How long ago each note in a folder last changed, in ms: its "created" evening, a month ago without one."""
    now = datetime.datetime.now()
    out = {}
    for path, text in notes.items():
        if "/" not in path:
            continue  # the notes outside any folder (Inbox, Start here) were touched just now
        made = created(text)
        ago = int((now - made).total_seconds() * 1000) if made else 30 * DAY
        out[path] = max(ago, 6 * HOUR)
    out.update(dict(RECENT))
    return out


def unquote_times(text):
    """A time is written "@NOW-<ms>@" and becomes a bare number: src/web.rs fills it in when the bundle is unpacked."""
    return re.sub(r'"(@NOW-\d+@)"', r"\1", text)


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    native = "--native" in sys.argv
    notes = read_notes(SRC)
    check(notes)
    if "--check" in sys.argv:
        print(f"demo_library: {len(notes)} notes, {len(MARGIN)} margin notes, {len(PROPOSED)} proposals: all quotes and links match")
        return
    if len(args) != 1:
        fail("usage: demo_library.py <dest dir> [--native] | --check")
    dest = os.path.abspath(args[0])
    if os.path.isdir(dest) and os.listdir(dest):
        fail(f"{dest} is not empty: this only writes into a new or empty folder")
    shutil.copytree(SRC, dest, dirs_exist_ok=True, ignore=shutil.ignore_patterns(".DS_Store"))
    files = {".delu/graph/relations.jsonl": relations(notes), ".delu/library/meta/demoseed.json": pins()}
    for nid, text in annotations(notes).items():
        files[f".delu/annotations/{nid}.jsonl"] = text
    now_ms = int(time.time() * 1000)
    for rel, text in files.items():
        text = unquote_times(text)
        if native:  # nothing fills the times in on a real disk
            text = re.sub(r"@NOW-(\d+)@", lambda m: str(now_ms - int(m.group(1))), text)
        path = os.path.join(dest, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        open(path, "w", encoding="utf-8").write(text)
    times = ages(notes)
    if native:
        for rel, ago in times.items():
            t = (now_ms - ago) / 1000
            os.utime(os.path.join(dest, rel), (t, t))
    else:
        os.makedirs(os.path.join(dest, ".web"), exist_ok=True)
        open(os.path.join(dest, ".web/times"), "w", encoding="utf-8").write("".join(f"{p}\t{ago}\n" for p, ago in sorted(times.items())))
    print(f"demo_library: {len(notes)} notes into {dest} ({'real times' if native else 'for the web bundle'})")


if __name__ == "__main__":
    main()
