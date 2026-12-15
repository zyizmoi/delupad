# Vendored DMG layout tools (dev-only)

`make-dmg.sh` writes the installer window's `.DS_Store` directly with these
two Python packages instead of scripting Finder. They run only at packaging
time on the build Mac; nothing here ships in the app or the disk image.

| Package | Pinned version | Licence | Wheel SHA-256 |
|---|---|---|---|
| `ds_store` | 1.3.4 | MIT (`LICENSE-ds_store.txt`) | `6d8ae662921846c96b03c244a92aab19a5b4fb3d9cada118fc83cace9250f049` |
| `mac_alias` | 2.2.4 | MIT (`LICENSE-mac_alias.txt`) | `c20f95f75d7f966dd8ea2f84c317d4ff4abee0db9cc8a13b454891c15aa04226` |

Sources: <https://github.com/dmgbuild/ds_store> and
<https://github.com/dmgbuild/mac_alias> (PyPI wheels `ds_store-1.3.4-py3-none-any.whl`,
`mac_alias-2.2.4-py3-none-any.whl`). Both are by Alastair Houghton (mac_alias
2.2.4 also Russell Keith-Magee); see the licence files. Both require Python
3.11 or later (`Requires-Python: >=3.11`); the build uses the system `python3`.

Vendored minimum: the package modules only (`ds_store/__main__.py`, the CLI
entry point, is omitted). One local change: each `__init__.py` falls back to
the pinned version string when the package is not installed as a distribution
(`importlib.metadata.version` would otherwise raise). Everything else is
byte-identical to the wheels above.

To update: download the new wheels from PyPI, verify their SHA-256 against
the table, replace the package files and licences, and update this table.

Why vendored, not pip at build time: the release path must work offline and
give the same layout on every run. A pinned vendored copy cannot drift or
fail to download mid-release.

## Method and citations

- The record set (`vSrn`, `bwsp`, `icvp`, `icvl`, per-file `Iloc`) and the
  `backgroundImageAlias` construction follow dmgbuild's `core.py`
  (<https://github.com/dmgbuild/dmgbuild>), the established direct-writer tool;
  see <https://dmgbuild.readthedocs.io>. The `ds_store` documentation
  (<https://ds-store.readthedocs.io>) describes the same approach: Finder
  Apple Events are unreliable (the `.DS_Store` may not be flushed) and need
  automation permission, while a written `.DS_Store` is deterministic and
  GUI-free.
- The background alias locating fields follow a Finder-made record, as
  documented field by field in Saffsanity/sill's `FinderAlias.swift`
  (<https://github.com/Saffsanity/sill>): volume mountpoint `/Volumes/<name>`
  (tag 19), the volume-relative target path `/.background/background.tiff`
  (tag 18), the carbon path `Delupad:.background:\0background.tiff` (tag 2)
  and the plain filename. `write-dmg-dsstore.py` sets those fields
  explicitly; no build-machine path is written into the image.
  `check-dmg-dsstore.py` asserts them exactly.
- Finder label colours over a picture background: setting a background
  picture forces the Finder window to light mode, so icon captions are drawn
  black in both light and dark system appearance, and the icon-view plist
  has no label-colour field. Documented with the same constraint by Trilium's
  DMG background notes:
  <https://github.com/TriliumNext/Trilium/blob/main/apps/desktop/electron-forge/dmg-background/README.md>.
  The Delupad background surface therefore stays light warm paper, with the
  caption zones kept plain.
