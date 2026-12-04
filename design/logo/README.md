# Delu Pad logo

The logo is a dreaming pad: the pear tile the app already uses, fast asleep, with its eyes shut, a small round mouth and one corner turned down.

![Delu Pad logo](png/delu-pad-horizontal-color-1600.png)

## 1. The idea

"Delu" is short for delulu. The pad is happily off in its own head (the shut eyes and the small open mouth of someone fast asleep), and the turned-down corner is how you mark a page you mean to come back to. The corner is the only writing cue. There is no pen, pencil or line of text in the mark.

## 2. Versions and files

| Version | Use it for | Files |
|---|---|---|
| Horizontal | The default wherever the name is needed | `svg/delu-pad-horizontal-*.svg` |
| Stacked | Square or narrow spaces | `svg/delu-pad-stacked-*.svg` |
| Symbol | App icon, favicon, avatar, the sidebar tile | `svg/delu-pad-symbol-*.svg` |
| Symbol, small | Any symbol drawn at 24 px or below | `svg/delu-pad-symbol-small-*.svg` |
| Wordmark | Next to an app icon that already shows the symbol | `svg/delu-pad-wordmark-*.svg` |

Each version comes in these colourways:

- `color`: pear pad, ink name. For paper and other light backgrounds.
- `on-dark`: pear pad, pale name. For ink and other dark backgrounds.
- `black` and `white`: one colour, for print, stamps and photos.
- `night` (symbol only): ink pad, pear face. An alternative look, not the default.

`png/` holds raster copies. `icons/` holds the app icon, favicon and Android sources. `board/presentation.html` shows the logo in use; its web address and handle are placeholders. `concepts/` keeps the four exploration rounds; round 4 is the face study that added the mouth.

The SVG files are the masters. The name is set in Bricolage Grotesque Bold (SIL OFL, bundled in `app/assets/fonts/delu/`) and converted to outlines, so no file needs the font installed. Do not retype the name.

## 3. Clear space and size

- **Clear space:** keep a margin on every side equal to the turned corner, which is about a third of the pad's width. The margin scales with the logo.
- **Smallest symbol:** 16 px on screen, 6 mm in print. At 24 px and below use the `symbol-small` drawing. Its eyes are heavier, its mouth is a larger dot and its corner is larger.
- **Smallest horizontal logo:** 120 px wide on screen, 30 mm in print.

## 4. Colour

All values are tokens from [DESIGN.md](../../DESIGN.md) §3.

| Part | Token | HEX | RGB |
|---|---|---|---|
| Pad | `--hl` (pear) | `#ede94e` | 237, 233, 78 |
| Turned corner | `--hl-edge` | `#c9c510` | 201, 197, 16 |
| Eyes and mouth | `--hl-ink` | `#292807` | 41, 40, 7 |
| Name on light | `--ink` | `#1c1712` | 28, 23, 18 |
| Name on dark | `--ink` (dark theme) | `#eae7e2` | 234, 231, 226 |
| App icon corner, launcher background | `--paper` | `#f9f6f1` | 249, 246, 241 |

CMYK and Pantone values are not chosen yet. For print, have the printer match the HEX values.

Approved pairs: `color` on paper or white, `on-dark` on ink or black, `black` on any light background, `white` on any dark background or a calm area of a photo. Do not put the pear pad on a pear background.

## 5. App icons

| Platform | Source | Installed at |
|---|---|---|
| macOS, Windows, Linux, in-app | `icons/app-icon.svg` | `app/assets/branding/app-icon.png`, `app-icon-dev.png`, `app-icon.ico` |
| Windows sizes of 40 px and below | `icons/app-icon-small.svg` | inside `app-icon.ico` |
| Android adaptive icon | `icons/android-foreground.svg` on `@color/paper` | `app/android/app/src/main/res/mipmap-*/` |
| Web and installable web app | cut from `app-icon.png` by `app/web/make-icons.py` | `app/web/icons/` |
| Browser tab | `icons/favicon.svg`, `icons/favicon.ico` | `app/web/icons/`, linked from `app/web/index.html` |

On a full-bleed icon the pad fills the tile and the space behind the turned corner is paper, as if the next page shows through. On Android the pad sits at 48 dp of 108 on a paper background, so it stays whole under a round mask.

`app-icon-dev.png` is `app-icon.png` with a blue "dev" ribbon across the bottom-right corner, drawn by `app/tools/branding/dev_icon.py`. The turned corner is at the top right, so the ribbon stays clear of it.

Every installed copy of every asset, and the one command that regenerates them, are listed in [INVENTORY.md](INVENTORY.md).

## 6. Don'ts

- Don't stretch, rotate or recolour the logo.
- Don't open the eyes, change or remove the mouth, add other features or move the corner.
- Don't add shadows, outlines, gradients or glows.
- Don't change the spacing between the pad and the name.
- Don't place it on a busy background without a plain panel behind it.

## 7. Open items

- No trademark search has been done.
- The mouth was added on 4 December 2026. Every file in this folder has it. The installed copies listed in [INVENTORY.md](INVENTORY.md) still show the earlier drawing without a mouth until `scripts/brand-assets.sh` is run and the hand-drawn copies are redrawn: the live mark layers, the `delu-mark` icon, the mockups and their rendered frames, the Android themed icon and the Safari mask icon. The motion spec ([design/motion.md](../motion.md)) describes the face as pad, corner and eyes, and has no pose for the mouth yet.
