#!/usr/bin/env python3
"""Cuts the PWA icons in platforms/web/icons/ from assets/branding/app-icon.png (needs Pillow).
The maskable icon keeps the artwork inside the central 80 % safe zone on the paper colour."""
from pathlib import Path
from PIL import Image
here = Path(__file__).resolve().parent
src = Image.open(here.parent.parent / "apps/delu-pad/assets/branding/app-icon.png").convert("RGBA")
out = here / "icons"; out.mkdir(exist_ok=True)
for n in (192, 512):
    src.resize((n, n), Image.LANCZOS).save(out / f"icon-{n}.png")
src.resize((180, 180), Image.LANCZOS).save(out / "apple-touch-icon.png")
m = Image.new("RGBA", (512, 512), (0xf9, 0xf6, 0xf1, 255))
art = src.resize((410, 410), Image.LANCZOS)
m.alpha_composite(art, (51, 51))
m.save(out / "icon-maskable-512.png")
