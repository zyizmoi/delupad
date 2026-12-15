# DMG window background: picked concept

The owner picked concept B, "Ruled margin", with one change: the sleeping
face above the arrow (both eyes and the mouth) is out, and concept A's three
rising z's take its place. Everything else from B stays: the ruled lines on
`--paper-2`, the leader arrow with its pear dot, the caption, and the colours.

The z's climb in even steps from the Delupad icon (left) towards the arrow
(centre), in B's ink (`#443F39`). The ruled lines stop short of the cascade
and no line touches a z, so no halo is needed behind them; the cascade also
stays clear of both icons, their Finder captions (y 262-282, kept on plain
paper) and the arrow at y 190.

Concepts A ("Asleep, with a trail", previously wired) and C ("Pear swoosh")
were not picked; their files are removed. Their previews and test images
from the previous round remain untouched in `target/dmg-previews/`.

`../dmg-background.svg` is the wired final artwork (this folder's
`concept-b-ruled-margin.svg` is its source copy; keep the two in sync).
Render the shipped TIFF with:

```sh
platforms/macos/render-dmg-background.sh
```

Finder over a picture background always uses a light window with black icon
captions, in both system appearances (see `../dmgtools/README.md`), so the
surface stays light warm paper, as in every concept.
