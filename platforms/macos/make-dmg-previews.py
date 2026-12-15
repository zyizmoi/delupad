#!/usr/bin/env python3
"""Render composite previews of the DMG install window (not Finder screenshots).

Usage: python3 platforms/macos/make-dmg-previews.py [output-dir]

For each background concept in dmg-concepts/ (plus the wired background),
renders the TIFF with render-dmg-background.sh, then composites the window
frame, the background, the real app icon, the real Applications folder icon
and the captions Finder would draw, in light and dark chrome at 1x and 2x,
into the output directory (default target/dmg-previews/). A footer line in
every PNG says it is a composite. Dark previews keep the light content area:
over a picture background Finder forces a light window with black captions
in both appearances (see dmgtools/README.md).

Needs Pillow (pip install pillow) and the system fonts/icons it reads.
"""

import os
import subprocess
import sys
import tempfile

try:
    from PIL import Image, ImageDraw, ImageFont
except ImportError:
    raise SystemExit("make-dmg-previews.py needs Pillow: pip install pillow")

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))


def read_layout():
    layout = {}
    with open(os.path.join(HERE, "dmg-layout.env"), encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if line and not line.startswith("#"):
                key, _, value = line.partition("=")
                layout[key.strip()] = value.strip()
    return {k: int(v) if v.lstrip("-").isdigit() else v for k, v in layout.items()}


def font(size):
    for path in ("/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/Helvetica.ttc"):
        if os.path.exists(path):
            try:
                return ImageFont.truetype(path, size)
            except OSError:
                continue
    return ImageFont.load_default()


def background_frames(svg_path, work):
    tiff = os.path.join(work, "background.tiff")
    subprocess.run(
        [os.path.join(HERE, "render-dmg-background.sh"), svg_path, tiff],
        check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    frames = {}
    img = Image.open(tiff)
    for scale in (1, 2):
        img.seek(scale - 1)
        frames[scale] = img.convert("RGBA").copy()
    return frames


def folder_icon(work):
    icns = "/System/Library/CoreServices/CoreTypes.bundle/Contents/Resources/ApplicationsFolderIcon.icns"
    png = os.path.join(work, "applications-folder.png")
    subprocess.run(["sips", "-s", "format", "png", icns, "--out", png],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return Image.open(png).convert("RGBA")


def compose(layout, background, app_icon, apps_icon, dark, scale):
    cw, ch = layout["DMG_CONTENT_W"], layout["DMG_CONTENT_H"]
    titlebar = layout["DMG_TITLEBAR_H"]
    margin = 16
    footer = 30
    win_w, win_h = cw, titlebar + ch
    canvas_w = (win_w + 2 * margin) * scale
    canvas_h = (margin + win_h + footer + margin) * scale
    backdrop = (32, 32, 34) if dark else (255, 255, 255)
    canvas = Image.new("RGBA", (canvas_w, canvas_h), backdrop + (255,))
    draw = ImageDraw.Draw(canvas)
    x0, y0 = margin * scale, margin * scale
    radius = 10 * scale
    # Window body (content = the background image).
    draw.rounded_rectangle([x0, y0, x0 + win_w * scale, y0 + win_h * scale],
                           radius=radius, fill=(255, 255, 255, 255))
    bg = background.resize((cw * scale, ch * scale), Image.LANCZOS) if background.size != (cw * scale, ch * scale) else background
    canvas.paste(bg, (x0, y0 + titlebar * scale), bg)
    # Title bar over the top of the window, square bottom edge.
    bar = (58, 58, 60) if dark else (236, 236, 236)
    draw.rectangle([x0, y0, x0 + win_w * scale, y0 + titlebar * scale], fill=bar + (255,))
    # Re-round the top corners after painting the bar.
    draw.rounded_rectangle([x0, y0, x0 + win_w * scale, y0 + titlebar * scale],
                           radius=radius, fill=bar + (255,))
    draw.rectangle([x0, y0 + titlebar * scale - radius, x0 + win_w * scale, y0 + titlebar * scale], fill=bar + (255,))
    draw.line([x0, y0 + titlebar * scale, x0 + win_w * scale, y0 + titlebar * scale],
              fill=((78, 78, 80) if dark else (216, 216, 216)) + (255,), width=max(1, scale))
    # Traffic lights.
    dot = 12 * scale
    cy = y0 + titlebar * scale // 2
    lights = [(255, 95, 87), (254, 188, 46), (40, 200, 64)]
    if dark:
        lights = [tuple(int(c * 0.72) for c in rgb) for rgb in lights]
    for i, rgb in enumerate(lights):
        cx = x0 + (20 + i * 20) * scale
        draw.ellipse([cx - dot // 2, cy - dot // 2, cx + dot // 2, cy + dot // 2], fill=rgb + (255,))
    # Centred volume name.
    title = layout["DMG_VOLUME_NAME"]
    title_font = font(13 * scale)
    ink = (255, 255, 255) if dark else (29, 29, 31)
    tw = draw.textlength(title, font=title_font)
    draw.text((x0 + win_w * scale // 2 - tw / 2, cy - 8 * scale), title, font=title_font, fill=ink + (255,))
    # Icons at their layout centres, captions below in black (both appearances).
    icon = layout["DMG_ICON_SIZE"] * scale
    for name, icon_img, cx_pt in (
        (title + ".app", app_icon, layout["DMG_APP_X"]),
        ("Applications", apps_icon, layout["DMG_APPS_X"]),
    ):
        cy_pt = layout["DMG_APP_Y"] if name.endswith(".app") else layout["DMG_APPS_Y"]
        resized = icon_img.resize((icon, icon), Image.LANCZOS)
        cx, cyp = x0 + cx_pt * scale, y0 + titlebar * scale + cy_pt * scale
        canvas.paste(resized, (cx - icon // 2, cyp - icon // 2), resized)
        label = "Delupad" if name.endswith(".app") else "Applications"
        label_font = font(13 * scale)
        lw = draw.textlength(label, font=label_font)
        label_y = cyp + icon // 2 + 8 * scale
        draw.text((cx - lw / 2, label_y), label, font=label_font, fill=(0, 0, 0, 255))
    # Footer disclaimer on the backdrop.
    note = "Composite preview - not a Finder screenshot"
    note_font = font(11 * scale)
    note_colour = (190, 190, 194) if dark else (110, 110, 115)
    nw = draw.textlength(note, font=note_font)
    draw.text(((canvas_w - nw) / 2, y0 + win_h * scale + 7 * scale), note, font=note_font, fill=note_colour + (255,))
    return canvas


README = """# DMG window previews (composites, not Finder screenshots)

These PNGs are **composites**: a drawn window frame, the rendered background,
the real app icon and Applications folder icon, and the captions Finder
would draw, assembled by `platforms/macos/make-dmg-previews.py`. No Finder
window was opened or screenshotted. Colours and spacing approximate Finder;
the committed layout values are in `platforms/macos/dmg-layout.env` and are
what `platforms/macos/check-dmg.sh` asserts inside the real disk images.

Dark previews keep the light content area on purpose: over a picture
background Finder forces a light window with black icon captions in both
system appearances (see `platforms/macos/dmgtools/README.md`).

Concepts: A asleep-trail (recommended, wired), B ruled-margin, C pear-swoosh.
The `.dmg` files beside these previews are real disk images built from a
stand-in fixture app bundle (the ad-hoc signed test app the beta-host tests
use), one per concept, each passing `platforms/macos/check-dmg.sh`.
"""


def main(argv):
    out_dir = argv[1] if len(argv) > 1 else os.path.join(ROOT, "target", "dmg-previews")
    os.makedirs(out_dir, exist_ok=True)
    layout = read_layout()
    app_icon = Image.open(os.path.join(ROOT, "design/logo/icons/app-icon-1024.png")).convert("RGBA")
    concepts = [
        ("concept-a-asleep-trail", os.path.join(HERE, "dmg-concepts/concept-a-asleep-trail.svg")),
        ("concept-b-ruled-margin", os.path.join(HERE, "dmg-concepts/concept-b-ruled-margin.svg")),
        ("concept-c-pear-swoosh", os.path.join(HERE, "dmg-concepts/concept-c-pear-swoosh.svg")),
    ]
    with tempfile.TemporaryDirectory(prefix="delu-dmg-previews.") as work:
        apps_icon = folder_icon(work)
        for name, svg in concepts:
            frames = background_frames(svg, work)
            for dark in (False, True):
                for scale in (1, 2):
                    img = compose(layout, frames[scale], app_icon, apps_icon, dark, scale)
                    mode = "dark" if dark else "light"
                    out = os.path.join(out_dir, "%s-%s-%dx.png" % (name, mode, scale))
                    img.save(out)
                    print(out)
    with open(os.path.join(out_dir, "README.md"), "w", encoding="utf-8") as fh:
        fh.write(README)
    print(os.path.join(out_dir, "README.md"))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
