"""The rest of docs/architecture/PERFORMANCE.md's folder-page and memory library, on top of gen_library.py --vault and gen_gallery.py.

usage: python3 tools/perf/gen_scenarios.py <library dir>
Writes into the library:
  Data/Long document.md          1 MB of paragraphs under 2,000 headings, a table every tenth section
  Gallery/Many photos.md         the first 30 of Gallery's photos in one note
"""
import os, random, sys

lib = os.path.abspath(sys.argv[1])
r = random.Random(7)
words = 'alpha beta gamma delta sidebar render layout cache import export library folder board table quarter week month 文档 布局 缓存 侧栏 表格'.split()

os.makedirs(os.path.join(lib, 'Data'), exist_ok=True)
out, n = ['# Long document\n'], 0
while n < 1_000_000:
    out.append(f'\n## Section {len(out)}\n')
    for _ in range(8):
        p = ' '.join(r.choice(words) for _ in range(r.randrange(30, 90))) + '.'
        out.append('\n' + p + '\n'); n += len(p)
    if len(out) % 10 == 0:
        out.append('\n| a | b | c |\n|---|---|---|\n' + ''.join(f'| {r.random():.3f} | {r.choice(words)} | {i} |\n' for i in range(12)))
open(os.path.join(lib, 'Data', 'Long document.md'), 'w').write(''.join(out))

gallery = os.path.join(lib, 'Gallery')
open(os.path.join(gallery, 'Many photos.md'), 'w').write('# Many photos\n\nThirty photos in one note.\n' + ''.join(f'\n## Photo {i}\n\n![p{i}](img/p{i}.jpg)\n' for i in range(30)))

print(f'wrote Data/Long document.md, Gallery/Many photos.md in {lib}')
