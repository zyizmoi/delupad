#!/usr/bin/env python3
"""Compares a web screenshot with a frame of design/mobile/ or design/ideas/ (design-notes 11.14).

The frames are not kept in git: render the ones you need first (design/design-notes.md; `node design/mockup-ideas.build.mjs --shots=<id>` for design/ideas/), into those two git-ignored folders.

usage: design-diff.py <frame> <screenshot.png> [--out pair.png] [--mask x0,y0,x1,y1]... [--keep-lights]

<frame> is a design/ideas frame (desktop-tensions, settings-connections: the screenshot is the page at 1440x1100) or "<size>-<screen>" (phone-writing, tablet-portrait-card, ...). The screenshot is the
page at the frame's logical size (390x844, 820x1180, 1180x820) at scale 1. The frame's screen is
cut out of the bezel and reduced to the same size. Both images are blurred (Gaussian 2.2 px) and a
pixel counts only when no shift of the other image by up to 2 px makes it match (24 per channel),
so antialiasing and 1-2 px glyph offsets drop out (docs/spec/design-parity.md). --mask hides a box
(logical px) in both images: the mockup's own status bar, home indicator and keyboard sketch.
Needs numpy, scipy and Pillow. Prints "frame: size raw real" and writes the pair image
(design | web | real difference in red).
"""
import sys
import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter

DESIGN = __file__.rsplit("/scripts/", 1)[0] + "/design/mobile/"
# frame prefix -> (logical size, screen origin and scale inside the PNG)
SIZES = {
    "phone": ((390, 844), 68, 2.0),
    "tablet-portrait": ((820, 1180), 57, 1.5),
    "tablet-landscape": ((1180, 820), 57, 1.5),
}


IDEAS = __file__.rsplit("/scripts/", 1)[0] + "/design/ideas/"


def design_screen(frame):
    # design/ideas/<frame>.png: desktop frames are 2x with the window at 48 px, 1440x1100 logical
    if frame.startswith(("desktop-", "settings-")):
        im = Image.open(f"{IDEAS}{frame}.png").convert("RGB")
        return im.crop((48, 48, 2928, 2248)).resize((1440, 1100), Image.LANCZOS)
    if frame.startswith("ideas:"):
        return Image.open(f"{IDEAS}{frame[6:]}.png").convert("RGB")
    for prefix, ((w, h), off, scale) in SIZES.items():
        if frame.startswith(prefix + "-"):
            im = Image.open(f"{DESIGN}{frame}.png").convert("RGB")
            box = (off, off, off + round(w * scale), off + round(h * scale))
            return im.crop(box).resize((w, h), Image.LANCZOS)
    raise SystemExit(f"unknown frame {frame}")


def main(argv):
    frame, shot = argv[0], argv[1]
    out = argv[argv.index("--out") + 1] if "--out" in argv else None
    masks = [tuple(map(int, argv[i + 1].split(","))) for i, a in enumerate(argv) if a == "--mask"]
    # The desktop mockups draw a Mac window; the web build draws no traffic-light dots (design::chrome),
    # so their box (x 20..92, y 15..29 of the 44 px title row) is hidden in both images.
    if frame.startswith(("desktop-", "settings-")) and "--keep-lights" not in argv:
        masks.append((20, 15, 92, 29))
    d = design_screen(frame)
    w = Image.open(shot).convert("RGB")
    if w.size != d.size:
        w = w.resize(d.size, Image.LANCZOS)
    A, B = np.asarray(w).astype(np.float32), np.asarray(d).astype(np.float32)
    keep = np.ones(A.shape[:2], bool)
    for x0, y0, x1, y1 in masks:
        keep[y0:y1, x0:x1] = False
    raw = (np.abs(A - B).max(axis=2) > 24) & keep
    blur = lambda X: np.stack([gaussian_filter(X[:, :, c], 2.2) for c in range(3)], 2)
    Ab, Bb = blur(A), blur(B)
    h, wd = A.shape[:2]
    best = np.full((h, wd), 1e9, np.float32)
    Bp = np.pad(Bb, ((2, 2), (2, 2), (0, 0)), mode="edge")
    for dy in range(-2, 3):
        for dx in range(-2, 3):
            best = np.minimum(best, np.abs(Ab - Bp[2 + dy : 2 + dy + h, 2 + dx : 2 + dx + wd]).max(axis=2))
    real = (best > 24) & keep
    n = int(keep.sum())
    print(f"{frame}: {wd}x{h} raw {raw.sum()} ({100 * raw.sum() / n:.2f}%) real {real.sum()} ({100 * real.sum() / n:.3f}%)")
    if out:
        vis = (0.35 * A + 0.65 * 255).astype(np.uint8)
        vis[real] = [255, 0, 0]
        gap = np.full((h, 6, 3), 255, np.uint8)
        pair = np.concatenate([B.astype(np.uint8), gap, A.astype(np.uint8), gap, vis], axis=1)
        Image.fromarray(pair).save(out)


if __name__ == "__main__":
    main(sys.argv[1:])
