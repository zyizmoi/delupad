#!/usr/bin/env python3
"""Fill a copy of the demo library with small notes so the sidebar's counts match
design/mockup.html (Essays 7, Reading notes 38, Life admin 12, Journal 214).
usage: web/demo_filler.py <library dir>   (run on a staging copy; never committed)
"""
import datetime, os, sys

root = sys.argv[1]

def put(folder, name, text):
    os.makedirs(os.path.join(root, folder), exist_ok=True)
    path = os.path.join(root, folder, name + '.md')
    if not os.path.exists(path):
        open(path, 'w').write(text + '\n')

def count(folder):
    d = os.path.join(root, folder)
    return len(os.listdir(d)) if os.path.isdir(d) else 0

essays = ['The case for slow software', 'Notes on a small kitchen', 'What a library is for', 'Four ways to read a map']
for t in essays:
    if count('Essays') < 7: put('Essays', t, '---\nstatus: idea\n---\n\nA first paragraph, to be written.')

authors = ['Alexander', 'Berger', 'Caro', 'Didion', 'Eco', 'Fisher', 'Graeber', 'Hirschman', 'Ingold', 'Judt', 'Kay', 'Lessig']
works = ['A Pattern Language', 'Ways of Seeing', 'The Power Broker', 'Slouching Towards Bethlehem', 'The Name of the Rose', 'Capitalist Realism', 'Debt', 'Exit, Voice, and Loyalty', 'Lines', 'Postwar', 'The Dream Machine', 'Code']
i = 0
while count('Reading notes') < 38:
    a, w = authors[i % 12], works[(i * 5) % 12]
    put('Reading notes', f'{a} — {w}' + ('' if i < 12 else f' ({i // 12 + 1})'), f'Notes on {w}.')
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
    def anchor(quote):
        p = next(p for p in paras if quote in p)
        i = p.index(quote)
        return {'exact': quote, 'prefix': p[max(0, i - 32):i], 'suffix': p[i + len(quote):i + len(quote) + 32], 'start': i, 'end': i + len(quote)}
    def ann(n, kind, quote, title, body, state='open', fallacy=None, sources=(), replies=(), mins=2):
        a = {'id': '01JET5W3CQ8M2K4N6P7R9S0TV' + 'ABCDE'[n], 'note_id': ESSAY_ID, 'kind': kind, 'by': 'ai', 'model': 'claude-sonnet-4-5',
             'anchor': anchor(quote), 'title': title, 'body': body, 'severity': 'medium', 'state': state, 'replies': list(replies),
             'at': '@NOW-%d@' % (mins * 60000), 'updated_at': '@NOW-%d@' % (mins * 60000)}
        if fallacy: a['fallacy_name'] = fallacy
        if sources: a['sources'] = list(sources)
        return {'type': 'created', 'event_id': 'ev%d' % n, 'at': a['at'], 'annotation': a}
    events = [
        ann(0, 'counterpoint', 'They are closer to folklore, copied from one city’s code into the next for seventy years.', 'Quotas have a source',
            'Many quotas trace back to the ITE Parking Generation surveys. The samples are small and suburban, but they are data. “Folklore” hands a critic an easy rebuttal.'),
        ann(1, 'assumption', 'developers will build exactly as much parking as their tenants are willing to pay for.', 'The developer carries the cost',
            'This holds only if the developer carries the whole cost of building too little. If tenants park on the next street instead, the neighbours pay and the developer does not. Are you also arguing that kerb parking should be priced?'),
        ann(2, 'fallacy', 'Opponents of reform mostly just want to protect their own free spot at the kerb.', 'Motive is not an answer',
            'Their motive does not make the spillover worry false. Answer the claim first.', fallacy='appeal_to_motive',
            replies=[{'id': '01JET5W3CQ8M2K4N6P7R9S0TVR', 'by': 'user', 'body': 'Fair, but the spillover data is thin.', 'at': '@NOW-60000@'}]),
        ann(3, 'contradiction', 'I would happily rent a flat without one.', 'Contradicts an earlier note',
            'Both can be true if your point is choice. Which do you mean?', state='pinned',
            sources=[{'note_id': FLAT_ID, 'block_id': 'b1', 'quote': 'No off-street parking is a dealbreaker. Not doing the permit lottery again.'}]),
    ]
    out = os.path.join(root, '.delu', 'annotations')
    os.makedirs(out, exist_ok=True)
    open(os.path.join(out, ESSAY_ID + '.jsonl'), 'w').write(''.join(re.sub(r'"(@NOW-\d+@)"', r'\1', json.dumps(e, ensure_ascii=False)) + '\n' for e in events))
