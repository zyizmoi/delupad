#!/usr/bin/env python3
"""Fill a copy of the demo library with small sample notes so the sidebar matches
design/mockup.html: Essays 7, Reading notes 38, Life admin 12, Journal 214, Inbox 3, and 412 files in all
(the mockup's groups add up to 274; the other 138 sit in an Archive folder that .delu/folder-order hides from the tree).
usage: platforms/web/demo_filler.py <library dir> [--native]   (run on a staging copy; never committed)
--native: for a real disk (scripts/mac-dev.sh). The sidecars' "@NOW-<ms>@" times, which the web build fills in when it
unpacks the bundle (src/web.rs), become real times here, as demo_library.py --native does.
"""
import datetime, os, sys, time

args = [a for a in sys.argv[1:] if not a.startswith('--')]
native = '--native' in sys.argv
root = args[0]

def put(folder, name, text):
    os.makedirs(os.path.join(root, folder), exist_ok=True)
    path = os.path.join(root, folder, name + '.md')
    if not os.path.exists(path):
        open(path, 'w').write(text + '\n')

def count(folder):
    d = os.path.join(root, folder)
    return len(os.listdir(d)) if os.path.isdir(d) else 0


# Inbox is the notes outside any folder: three, as in the mockup ("Cities and cars" moves into Essays)
car = os.path.join(root, 'Cities and cars.md')
if os.path.exists(car):
    os.makedirs(os.path.join(root, 'Essays'), exist_ok=True)
    os.replace(car, os.path.join(root, 'Essays', 'Cities and cars.md'))

essays = ['Notes on slow software', 'The case for small teams', 'What a good manual feels like']
for t in essays:
    if count('Essays') < 7: put('Essays', t, f'# {t}\n\nA draft to come back to. The argument is still three bullet points.\n\n- the claim\n- the strongest objection\n- what I would change my mind for')

authors = ['Jane Jacobs', 'Donald Shoup', 'Christopher Alexander', 'Italo Calvino', 'Annie Dillard', 'Rebecca Solnit', 'Oliver Burkeman', 'Cal Newport', 'Ursula Le Guin', 'Edward Tufte', 'Kevin Kelly', 'James Scott']
works = ['The Edge of the City', 'A Pattern Language', 'Invisible Cities', 'Pilgrim at Tinker Creek', 'Wanderlust', 'Four Thousand Weeks', 'Deep Work', 'The Dispossessed', 'The Visual Display of Quantitative Information', 'Out of Control', 'Seeing Like a State', 'The Death of Distance', 'Streets for People', 'How Buildings Learn', 'The Timeless Way of Building', 'Walkable City', 'Happy City', 'The Option of Urbanism', 'Suburban Nation']
i = 0
while count('Reading notes') < 38:
    a, w = authors[i % len(authors)], works[(i * 7) % len(works)]
    t = f'{a} \u2014 {w}' if i < len(works) else f'{a} \u2014 {w}, chapter {i // len(works) + 1}'
    put('Reading notes', t, f'# {t}\n\nA few lines kept while reading.\n\n> One passage worth copying out.')
    i += 1

# 138 more files, kept in a folder the tree does not list
topics = ['Roadmap', 'Retro', 'Standup', 'Interview', 'Planning', 'Offsite', 'Budget', 'Release', 'Hiring', 'Reading group', 'Design review', 'Customer call', 'Workshop', 'Demo day']
i = 0
while count('Archive') < 138:
    t = f'{topics[i % len(topics)]} notes, week {i // len(topics) + 1}'
    put('Archive', t, f'# {t}\n\nShort notes from the meeting. Nothing to follow up.')
    i += 1

chores = ['Passport renewal', 'Dentist, March', 'Tax return', 'Car insurance', 'Boiler service', 'Library card', 'Gym membership', 'Phone plan', 'Bike repair', 'Council tax', 'Dry cleaning']
for t in chores:
    if count('Life admin') < 12: put('Life admin', t, 'To do.')

d = datetime.date(2026, 5, 7)
while count('Journal') < 214:
    put('Journal', d.isoformat(), f'Notes for {d.strftime("%A")}.')
    d -= datetime.timedelta(days=1)

# ---- the margin of "Stop making cities build parking": sidecar notes as in design/mockup.html
import json, re
ESSAY_ID, FLAT_ID = '01JET5W3CQ8M2K4N6P7R9S0TVX', '01JET5W3CQ8M2K4N6P7R9S0TVY'
essay_path = os.path.join(root, 'Essays', 'Stop making cities build parking.md')
if os.path.exists(essay_path):
    text = open(essay_path).read()
    body = text.split('---\n', 2)[2] if text.startswith('---') else text
    paras = [p for p in body.split('\n\n')]
    def block_hash(text, pos):
        # delu_annot::block_hash: FNV-1a 64 of the trimmed run of non-blank lines holding `pos`.
        lines, at = [], 0
        for line in text.split('\n'):
            lines.append((at, at + len(line), not line.strip()))
            at += len(line) + 1
        idx = next((i for i, (_s, e, _b) in enumerate(lines) if pos <= e), None)
        if idx is None or lines[idx][2]:
            block = ''
        else:
            lo = idx
            while lo > 0 and not lines[lo - 1][2]:
                lo -= 1
            hi = idx
            while hi + 1 < len(lines) and not lines[hi + 1][2]:
                hi += 1
            block = text[lines[lo][0]:lines[hi][1]]
        h = 0xCBF29CE484222325
        for b in block.strip().encode('utf-8'):
            h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
        return 'fnv1a:%016x' % h
    def anchor(quote):
        p = next(p for p in paras if quote in p)
        i = p.index(quote)
        # The hash an AI-made card would carry, so typing in a seeded quote goes Stale.
        return {'exact': quote, 'prefix': p[max(0, i - 32):i], 'suffix': p[i + len(quote):i + len(quote) + 32], 'start': i, 'end': i + len(quote),
                'block_hash': block_hash(text, text.index(quote))}
    def ann(n, kind, quote, title, body, state='open', fallacy=None, sources=(), replies=(), mins=2, user=False):
        a = {'id': '01JET5W3CQ8M2K4N6P7R9S0TV' + 'ABCDEFG'[n], 'note_id': ESSAY_ID, 'kind': kind, 'by': 'user' if user else 'ai',
             'anchor': anchor(quote), 'title': title, 'body': body, 'severity': 'medium', 'state': state, 'replies': list(replies),
             'at': '@NOW-%d@' % (mins * 60000), 'updated_at': '@NOW-%d@' % (mins * 60000)}
        if not user: a['model'] = 'claude-sonnet-4-5'
        if fallacy: a['fallacy_name'] = fallacy
        if sources: a['sources'] = list(sources)
        return {'type': 'created', 'event_id': 'ev%d' % n, 'at': a['at'], 'annotation': a}
    events = [
        ann(0, 'counterpoint', 'They are closer to folklore, copied from one city’s code into the next for seventy years.', 'Quotas have a source',
            'Many quotas trace back to the ITE *Parking Generation* surveys. The samples are small and suburban, but they are data. “Folklore” hands a critic an easy rebuttal.'),
        ann(1, 'assumption', 'developers will build exactly as much parking as their tenants are willing to pay for.', 'The developer carries the cost',
            'This holds only if the developer carries the whole cost of building too little. If tenants park on the next street instead, the neighbours pay and the developer does not. Are you also arguing that kerb parking should be priced?'),
        ann(2, 'fallacy', 'Opponents of reform mostly just want to protect their own free spot at the kerb.', 'Motive is not an answer',
            'Their motive does not make the spillover worry false. Answer the claim first.', fallacy='appeal_to_motive',
            replies=[{'id': '01JET5W3CQ8M2K4N6P7R9S0TVR', 'by': 'user', 'body': 'Fair, but the spillover data is thin.', 'at': '@NOW-60000@'}]),
        ann(3, 'contradiction', 'I would happily rent a flat without one.', 'Contradicts an earlier note',
            'Both can be true if your point is choice. Which do you mean?', state='pinned',
            sources=[{'note_id': FLAT_ID, 'block_id': 'b1', 'quote': 'No off-street parking is a dealbreaker. Not doing the permit lottery again.'}]),
        # the author's own pear highlight and the margin note on it
        ann(4, 'highlight', 'everyone pays for parking whether or not they drive', '', '', mins=3, user=True),
        ann(5, 'comment', 'everyone pays for parking whether or not they drive', '', 'Pull-quote? Find the cost-per-space source first.', mins=3, user=True),
    ]
    out = os.path.join(root, '.delu', 'annotations')
    os.makedirs(out, exist_ok=True)
    sidecar = ''.join(re.sub(r'"(@NOW-\d+@)"', r'\1', json.dumps(e, ensure_ascii=False)) + '\n' for e in events)
    if native:  # nothing fills the times in on a real disk
        now_ms = int(time.time() * 1000)
        sidecar = re.sub(r'@NOW-(\d+)@', lambda m: str(now_ms - int(m.group(1))), sidecar)
    open(os.path.join(out, ESSAY_ID + '.jsonl'), 'w').write(sidecar)
