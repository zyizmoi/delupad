# /// script
# requires-python = ">=3.10"
# dependencies = ["fonttools==4.60.1"]
# ///
"""Draws the README's performance figure: docs/screenshots/readme/performance*.svg.

    uv run tools/perf/readme_figure.py

The numbers below are the only place they are typed. Change them only for a new measurement of
Delupad itself (docs/development/profiling.md says how), together with the baseline in CONSTITUTION.md
and .config/budgets.json. Text is drawn as outlines, because GitHub shows an SVG without its fonts.
"""
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[2]
FONTS = ROOT / "apps/delu-pad/assets/fonts/delu"
OUT = ROOT / "docs/screenshots/readme"

STATS = [  # number, unit, what it is, the conditions
    ("55", "MB", "installed on a Mac", "17.7 MB download"),
    ("129", "MB", "of memory", "all features enabled"),
    ("0.03", "%", "processor use", "at rest, 2,000 notes"),
    ("10.9", "ms", "to open a note", "in a library of 5,000"),
]
BARS = [  # what, the conditions, milliseconds
    ("Typing", "in a note of a million characters", 4.4),
    ("Scrolling", "through the same note", 4.2),
]
FRAMES = [(1000 / 120, "8.3 ms", "one frame at 120 Hz"), (1000 / 60, "16.7 ms", "one frame at 60 Hz")]

# design/design-notes.md, section 3
THEMES = {
    "light": dict(paper="#f9f6f1", rule="#dedad2", track="#e7e3da", ink="#1c1712", ink2="#443f39", ink3="#66615a"),
    "dark": dict(paper="#15120f", rule="#282520", track="#221f1a", ink="#eae7e2", ink2="#c0bdb8", ink3="#95928b"),
}


class Face:
    def __init__(self, name):
        self.font = TTFont(FONTS / name)
        self.glyphs, self.cmap = self.font.getGlyphSet(), self.font.getBestCmap()
        self.em = self.font["head"].unitsPerEm
        self.tag, self.used = name.split("-")[1][0].lower(), {}

    def width(self, text, size):
        return sum(self.glyphs[self.cmap[ord(c)]].width for c in text) * size / self.em

    def draw(self, text, x, y, size, fill, anchor="start"):
        k = size / self.em
        if anchor == "end":
            x -= self.width(text, size)
        at, uses = 0, []
        for c in text:
            glyph = self.glyphs[self.cmap[ord(c)]]
            if c != " ":
                key = f"{self.tag}{ord(c):x}"
                if key not in self.used:
                    pen = SVGPathPen(self.glyphs, ntos=lambda v: str(round(v)))
                    glyph.draw(pen)
                    self.used[key] = pen.getCommands()
                uses.append(f'<use href="#{key}" x="{at:g}"/>')
            at += glyph.width
        return f'<g fill="{fill}" transform="translate({x:.1f} {y:.1f}) scale({k:.5f} -{k:.5f})">{"".join(uses)}</g>'

    def defs(self):
        return "".join(f'<path id="{key}" d="{d}"/>' for key, d in self.used.items())


def rect(x, y, w, h, fill, r=0):
    return f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" rx="{r}" fill="{fill}"/>'


def figure(t, narrow, bold, plain):
    w, pad = (420, 24) if narrow else (900, 40)
    out, inner = [], w - 2 * pad
    if narrow:
        y = pad
        for number, unit, what, when in STATS:
            out.append(bold.draw(number, pad, y + 34, 38, t["ink"]))
            out.append(bold.draw(unit, pad + bold.width(number, 38) + 6, y + 34, 19, t["ink2"]))
            out.append(plain.draw(what, pad + 172, y + 17, 17, t["ink"]))
            out.append(plain.draw(when, pad + 172, y + 38, 15, t["ink3"]))
            y += 62
        y += 6
    else:
        col = (inner + 28) / len(STATS)
        for i, (number, unit, what, when) in enumerate(STATS):
            x = pad + i * col
            if i:
                out.append(rect(x - 24, pad + 2, 1, 92, t["rule"]))
            out.append(bold.draw(number, x, pad + 40, 48, t["ink"]))
            out.append(bold.draw(unit, x + bold.width(number, 48) + 7, pad + 40, 22, t["ink2"]))
            out.append(plain.draw(what, x, pad + 70, 18, t["ink"]))
            out.append(plain.draw(when, x, pad + 92, 15, t["ink3"]))
        y = pad + 124
    out.append(rect(pad, y, inner, 1, t["rule"]))
    y += 28 if narrow else 34

    # Bars share one scale, which ends at one 60 Hz frame.
    left = pad if narrow else pad + 270
    span = w - pad - left
    scale = span / FRAMES[-1][0]
    top = y
    step = 66 if narrow else 48
    rows = []
    for what, when, ms in BARS:
        bar = y + 30 if narrow else y
        if narrow:
            rows.append(plain.draw(what, pad, y + 16, 17, t["ink"]))
            rows.append(plain.draw(when, pad + plain.width(what, 17) + 8, y + 16, 14, t["ink3"]))
        else:
            rows.append(plain.draw(what, pad, y + 12, 18, t["ink"]))
            rows.append(plain.draw(when, pad, y + 31, 14, t["ink3"]))
        rows.append(rect(left, bar, span, 18, t["track"], 4))
        rows.append(rect(left, bar, ms * scale, 18, t["ink"], 4))
        rows.append(bold.draw(f"{ms} ms", left + ms * scale + 9, bar + 14.5, 15, t["ink"]))
        y += step
    y += 0 if narrow else 4
    out += rows
    for at, short, long in FRAMES:
        x = left + at * scale
        for i in range(len(BARS)):  # a tick across each bar, so a line never crosses the labels
            bar = top + i * step + (30 if narrow else 0)
            out.append(rect(x - (2 if at == FRAMES[-1][0] else 1), bar - 4, 2, 26, t["ink3"]))
        out.append(bold.draw(short, x, y + 14, 14, t["ink2"], "end"))
        out.append(plain.draw(long, x, y + 32, 14, t["ink3"], "end"))
    h = y + 32 + pad - 8
    body = "".join(out)
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h:.0f}" viewBox="0 0 {w} {h:.0f}">'
            f'<rect x=".5" y=".5" width="{w - 1}" height="{h - 1:.0f}" rx="12" fill="{t["paper"]}" stroke="{t["rule"]}"/>'
            f"<defs>{bold.defs()}{plain.defs()}</defs>{body}</svg>\n")


def main():
    for theme, tokens in THEMES.items():
        for narrow in (False, True):
            path = OUT / f"performance{'-narrow' if narrow else ''}-{theme}.svg"
            bold, plain = Face("BricolageGrotesque-W600.ttf"), Face("BricolageGrotesque-Regular.ttf")
            path.write_text(figure(tokens, narrow, bold, plain), encoding="utf-8")
            print(path.relative_to(ROOT), path.stat().st_size)


if __name__ == "__main__":
    main()
