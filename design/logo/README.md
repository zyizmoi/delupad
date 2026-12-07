# Delu Pad logo

The logo is a dreaming pad: the pear tile the app already uses, fast asleep, with its eyes shut, a small round mouth and one corner turned down.

<p><picture>
  <source media="(prefers-color-scheme: dark)" srcset="png/delu-pad-horizontal-on-dark-1600.png">
  <source media="(prefers-color-scheme: light)" srcset="png/delu-pad-horizontal-color-1600.png">
  <img src="png/delu-pad-horizontal-color-1600.png" alt="Delu Pad logo">
</picture></p>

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
| Symbol, worried | Inside the app only: Delu as a character when something went wrong (§7). Never as the logo | `svg/delu-pad-symbol-worried-*.svg`, `svg/delu-pad-symbol-small-worried-*.svg` |

Each version comes in these colourways:

- `color`: pear pad, ink name. For paper and other light backgrounds.
- `on-dark`: pear pad, pale name. For ink and other dark backgrounds.
- `black` and `white`: one colour, for print, stamps and photos.
- `night` (symbol only): ink pad, pear face. An alternative look, not the default.

`png/` holds raster copies. `icons/` holds the app icon, favicon and Android sources. `board/presentation.html` shows the logo in use; its web address and handle are placeholders. `concepts/` keeps the four exploration rounds; round 4 is the face study that added the mouth.

The SVG files are the masters. The name is set in Bricolage Grotesque Bold (SIL OFL, bundled in `app/assets/fonts/delu/`) and converted to outlines, so no file needs the font installed. Do not retype the name.

**Light and dark pages.** A page whose background follows the reader's system theme (a GitHub README, any Markdown file GitHub renders) shows the lockup through a `<picture>`: the `on-dark` file when the reader's system is dark, the `color` file when it is light, and the `color` file again as the `<img>` fallback, with the same `alt` and the same width. `README.md` and this page do that. It is [GitHub's own pattern](https://github.blog/changelog/2022-08-15-specify-theme-context-for-images-in-markdown-ga/), supported in Markdown files since 15 August 2022:

```html
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="png/delu-pad-horizontal-on-dark-1600.png">
  <source media="(prefers-color-scheme: light)" srcset="png/delu-pad-horizontal-color-1600.png">
  <img src="png/delu-pad-horizontal-color-1600.png" alt="Delu Pad" width="320">
</picture>
```

Frames of both themes: [docs/screenshots/readme-logo/](../../docs/screenshots/readme-logo/).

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
| Orca's sidebar and tabs for this repo | `icons/app-icon.svg` | `logo.png` at the repository root (256 × 256) |

On a full-bleed icon the pad fills the tile and the space behind the turned corner is paper, as if the next page shows through. On Android the pad sits at 48 dp of 108 on a paper background, so it stays whole under a round mask.

`app-icon-dev.png` is `app-icon.png` with a blue "dev" ribbon across the bottom-right corner, drawn by `app/tools/branding/dev_icon.py`. The turned corner is at the top right, so the ribbon stays clear of it.

Every installed copy of every asset, and the one command that regenerates them, are listed in [INVENTORY.md](INVENTORY.md).

## 6. Don'ts

- Don't stretch, rotate or recolour the logo.
- Don't open the eyes, change or remove the mouth, add other features or move the corner. The worried symbol (§7) is the one other face that is drawn, and it is not the logo.
- Don't add shadows, outlines, gradients or glows.
- Don't change the spacing between the pad and the name.
- Don't place it on a busy background without a plain panel behind it.

## 7. The worried face

![Delu, worried](svg/delu-pad-symbol-worried-color.svg)

Delu has one other face: worried, for the moment something it tried went wrong (a read that failed, a model it could not reach, a voice note it could not file). It is the logo with **one soft wave** for a mouth in place of the "o", and nothing else changed. It is face E ("Wave") of the round-4 study (`concepts/round-4/explorations-4.png`, `e2-wave-*.svg`); face C, the little "o", is the logo.

- **Files:** `svg/delu-pad-symbol-worried-color.svg` and `-black.svg`, and for 24 px and below `svg/delu-pad-symbol-small-worried-color.svg` and `-black.svg`. Pad, corner and eyes are the same paths as the symbol they stand beside; `scripts/brand-assets.sh` refuses to run if they drift apart.
- **The wave:** the study's centre line (`M108 181 C116 168 124 170 129 178 S142 188 149 175`, 12 thick, round ends), moved up 2 with the eye line and converted to an outline so it can be cut out of a one-colour pad. The small drawing is the same wave 1.6 times the size and 18 thick, centred where the small "o" is (128, 188), so it still reads as a wave at 14 px.
- **Where it is used:** in the app only, and only where Delu is a character: in one colour, tinted with the ink of the text beside it, like the standard mark. The installed copies are `apps/delu-pad/assets/icons/delu-mark-error.svg` (the still mark; the code switches between it and `delu-mark.svg`) and `apps/delu-pad/assets/branding/delu/mouth-wave.svg` (the live pad's mouth layer). How it moves, and what counts as "went wrong", is in [design/motion.md](../motion.md) §5, "Worried".
- **Where it is not:** the app icon, the favicon, the wordmark lockups, the website, print. The logo does not worry. There is no error colour either: the worried face is ink, never red.

## 8. Open items

- No trademark search has been done.
- The mouth was added on 4 December 2026. Every file in this folder has it, and so does every installed copy listed in [INVENTORY.md](INVENTORY.md): `scripts/brand-assets.sh` now also cuts the app's own mark from the masters (the live mark layers and the one-colour `delu-mark` icon), the mockups and their rendered frames are redrawn, and the motion spec ([design/motion.md](../motion.md) §5, "The mouth") says how the mouth behaves in each pose.
- In the app, the colour logo is the app's identity only (app icon, About, the library tile). Where Delu is an agent or a character it is the one-colour symbol, tinted with the ink of the text beside it ([design/motion.md](../motion.md) §5, "One colour where Delu is a character").
- The live pad uses the small drawing at every size, including the 96 px hello on the first-run page; the kit asks for the regular symbol above 24 px. Layers cut from the regular symbol would fix that.
