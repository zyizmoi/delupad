# DMG window background concepts

Three takes on the install window, all 640x400 pt with the app icon centred
at (170, 190) and Applications at (470, 190), 128 pt icons (`../dmg-layout.env`).
Finder draws both icons and their captions itself; the captions land about
y 262-282 under each icon, so every concept keeps those zones plain paper.
All artwork is flat project drawing in Delupad tokens (DESIGN.md section 3):
no gradients, shadows or glows, and no other app's installer copied.

Finder over a picture background always uses a light window with black icon
captions, in both system appearances (see `../dmgtools/README.md`), so all
three surfaces stay light warm paper; a dark surface would fight the captions.

| Concept | Idea | Drag cue |
|---|---|---|
| A `concept-a-asleep-trail.svg` | The pad asleep (rising Z marks, dog-ear corner echo) over a pear trail between the icons | Dotted ink path with arrowhead on a pear (`--hl-mark`) trail |
| B `concept-b-ruled-margin.svg` | A ruled note page on `--paper-2`; Delu's sleeping face above a margin leader line | Solid leader line, pear dot at centre, arrowhead |
| C `concept-c-pear-swoosh.svg` | A broad pear swoosh with a crescent moon and stars | Ink arrow on the swoosh |

**Recommended: A.** It is the most Delupad (the asleep pad is the brand mark),
the pear trail reads as "yours, here" in the design language, and the dotted
path plus arrowhead leaves no doubt about the drag direction. B is the
calmest, C the boldest.

`../dmg-background.svg` is the wired copy of A. To switch concepts, copy the
chosen file over it and run `../render-dmg-background.sh`. Render any concept
with:

```sh
platforms/macos/render-dmg-background.sh platforms/macos/dmg-concepts/concept-b-ruled-margin.svg /path/to/out.tiff
```
