#!/usr/bin/env python3
"""Re-cut DeluSymbols' key glyphs to the metric budget used by every key hint.

The source is the original Inter subset kept in tools/fonts/data. Each symbol keeps its
outline height and is compressed horizontally only when its ink would exceed the budget:
a 0.43-em outline inside a 0.6-em advance, with a 1 px left bearing at 10 px. That leaves a
visible gap between a Geist Mono key and a fallback symbol, which the design has. The OFL
name-table entries and licence file stay.

Run from the repository root: python3 tools/fonts/recut-symbols.py
"""

from pathlib import Path

from fontTools.pens.recordingPen import RecordingPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

SOURCE = Path("tools/fonts/data/DeluSymbols-upstream.ttf")
TARGET = Path("apps/delu-pad/assets/fonts/delu/DeluSymbols.ttf")
UPEM = 2048
INK_CEILING = 880  # 0.43 em: leaves room for bearings inside a 0.6-em cell at 10 px
ADVANCE = 1228  # 0.5996 em, inside Geist Mono's 0.6-em cell
BEARING = 205  # 1 px at 10 px; the right bearing leaves a gap before the next glyph


def main() -> None:
    font = TTFont(SOURCE)
    glyf = font["glyf"]
    hmtx = font["hmtx"]
    for name in font.getGlyphOrder():
        if name == ".notdef":
            continue
        glyph = glyf[name]
        ink = glyph.xMax - glyph.xMin
        scale = min(1.0, INK_CEILING / ink) if ink else 1.0
        pen = RecordingPen()
        glyph.draw(pen, glyf)
        out = TTGlyphPen(None)
        matrix = (scale, 0, 0, 1, BEARING - glyph.xMin * scale, 0)
        pen.replay(TransformPen(out, matrix))
        cut = out.glyph()
        cut.recalcBounds(glyf)
        width = cut.xMax - cut.xMin
        assert width <= INK_CEILING, (name, width)
        assert width + BEARING <= ADVANCE, (name, width)
        glyf[name] = cut
        hmtx[name] = (ADVANCE, BEARING)

    # Geist Mono's 1.005 / -0.295 em: one line box for a mono run and its symbol fallback.
    ascent = round(1.005 * UPEM)
    descent = -round(0.295 * UPEM)
    font["hhea"].ascent = ascent
    font["hhea"].descent = descent
    os2 = font["OS/2"]
    os2.sTypoAscender = ascent
    os2.sTypoDescender = descent
    os2.usWinAscent = ascent
    os2.usWinDescent = -descent
    font["head"].yMax = max(g.yMax for g in glyf.values() if hasattr(g, "yMax"))
    font["head"].yMin = min(g.yMin for g in glyf.values() if hasattr(g, "yMin"))
    names = {n.nameID: str(n) for n in font["name"].names if n.nameID in (13, 14)}
    assert "OPEN FONT LICENSE" in names[13].upper()
    assert "scripts.sil.org/OFL" in names[14]
    font.save(TARGET)

    cut = TTFont(TARGET)
    cmap = cut.getBestCmap()
    for char in "⌘⇧⌥⌃↩↵⎋⌫⌦⇥←↑→↓":
        name = cmap[ord(char)]
        advance = cut["hmtx"][name][0] / cut["head"].unitsPerEm
        assert advance <= 0.6, (char, advance)
        print(f"U+{ord(char):04X} {char} advance {advance:.3f} em")


if __name__ == "__main__":
    main()