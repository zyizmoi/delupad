# Brand asset inventory

Every place the Delu Pad logo is used, its source and how to regenerate it. One command rebuilds the files below from the SVG masters in `design/logo/svg/` and `design/logo/icons/`:

```sh
scripts/brand-assets.sh     # needs ImageMagick and python3 with Pillow; no network
cargo xtask guard brand      # CI step "brand": no retired icon hash, no "d" tile, every file present
```

After a logo change: edit the master SVG, re-export `design/logo/icons/app-icon-1024.png` (the kit's own PNG master), run the script, re-render the mockup frames that show the sidebar tile (`design/design-notes.md`), commit.

## In the app and mockups

| Asset | Used by | Source | Regenerate |
|---|---|---|---|
| `app/assets/branding/delu-pad-symbol-small.svg` | Sidebar library tile, 22 px (`app/src/delu_shell.rs`), light and dark | `svg/delu-pad-symbol-small-color.svg` | brand-assets.sh |
| `apps/delu-pad/assets/branding/delu/{pad,ear,eyes-shut,eyes-open}.svg` | The live mark: the small symbol split into flat one-colour layers so the app can tint, pose and animate it (`apps/delu-pad/src/delu_face.rs`; sidebar tile, touch sidebar, phone library). Eyes open only during a moment; at rest it is the small symbol | `svg/delu-pad-symbol-small-color.svg` | drawn by hand from the master; redraw if the master's geometry changes |
| `app/assets/branding/app-icon.png` (1024) | In-app About box (`settings.rs`), window icon (`main.rs`), macOS .icns (`release.sh`, `preview.sh`), Linux icons | `icons/app-icon-1024.png` | brand-assets.sh |
| `app/assets/branding/app-icon-dev.png` | Preview builds (`scripts/preview.sh`); ribbon at the bottom right, clear of the turned corner | `app-icon.png` | brand-assets.sh (`app/tools/branding/dev_icon.py`) |
| Mockups: `design/mockup.html`, `mockup-mobile.html`, `mockup-ideas.build.mjs` (and its output), `docs/brief.html` | Sidebar tile (`#i-logo` and `#i-logo-s` symbols, small drawing at 24 px and below) | `svg/delu-pad-symbol-*-color.svg` | edit by hand; frames re-rendered with headless Chromium |
| Rendered frames: `design/desktop-main.png`, `desktop-palette.png`, `dark.png`, `mobile/*-library.png`, 18 `ideas/desktop-*.png` | Design reference | the mockups | commands in `design/design-notes.md` |
| `README.md` header | Repo front page | `png/delu-pad-horizontal-color-1600.png` | none (kit file) |

## macOS, Windows, Linux

| Asset | Used by | Source | Regenerate |
|---|---|---|---|
| `.icns` (16 to 512 at 1x and 2x) | App bundle, built at release time by `app/scripts/release.sh`; the preview bundle by `preview.sh` (dev icon) | `app-icon.png` | built per release with sips and iconutil |
| `app/assets/branding/app-icon.ico` (16, 20, 24, 32, 40, 48, 64, 128, 256) | Windows exe resource (`build.rs`), installer icon (`delu-pad.iss`); 40 px and below use the small drawing | `icons/app-icon.svg`, `icons/app-icon-small.svg` | brand-assets.sh |
| `app/packaging/windows/wizard-logo.bmp` (64 x 64) | Windows installer wizard, small image | `svg/delu-pad-symbol-color.svg` | brand-assets.sh |
| Linux hicolor PNGs 16 to 512, `.desktop` `Icon=` | `package-linux.sh`, `package-appimage.sh` | `app-icon.png` | built per release |
| DMG background | No logo on it; the app icon is placed by Finder | | |

There is no menu bar or tray icon, splash screen or empty-state art that shows the old mark. The Quiet hamster and `quiet-q` art were removed before this change; `check-brand.sh` fails if their hashes return.

## Web

| Asset | Used by | Source | Regenerate |
|---|---|---|---|
| `app/web/icons/favicon.svg`, `favicon.ico` (16, 32, 48), `favicon-16.png`, `favicon-32.png` | Browser tab (`index.html` links; `build.sh` also copies `favicon.ico` to the site root) | `icons/favicon.*` | brand-assets.sh |
| `apple-touch-icon.png`, `icon-192.png`, `icon-512.png`, `icon-maskable-512.png` | Home-screen icon, `manifest.webmanifest` | `app-icon.png` | brand-assets.sh (`app/web/make-icons.py`) |
| `mask-icon.svg` | Safari pinned tab | `svg/delu-pad-symbol-black.svg` | brand-assets.sh |
| `og-image.png` (1200 x 630) | Link previews (`og:image`) | `svg/delu-pad-horizontal-color.svg` on paper | brand-assets.sh |
| `theme-color` meta, manifest colours | Paper `#f9f6f1` light, `#15120f` dark | DESIGN.md tokens | by hand |

The pear pad reads on light and dark tab strips, so the SVG favicon has no dark variant: the guide forbids recolouring.

## Android

| Asset | Used by | Source | Regenerate |
|---|---|---|---|
| `mipmap-*/ic_launcher_foreground.png` (108 dp, mdpi to xxxhdpi) | Adaptive icon foreground over `@color/paper` | `icons/android-foreground.svg` | brand-assets.sh |
| `mipmap-*/ic_launcher.png` (48 dp) | Launcher on Android 7 and older; also the round icon below API 26 | `icons/app-icon.svg` | brand-assets.sh |
| `drawable/ic_launcher_monochrome.xml` | Themed icon, Android 13+ (`mipmap-anydpi-v26/ic_launcher.xml`) | `svg/delu-pad-symbol-black.svg` | brand-assets.sh |
| `android:roundIcon` | Round-mask launchers; the adaptive icon is masked by the system | adaptive icon | |

The app posts no notifications, so there is no small notification icon.

## Licence

All of these are project artwork under the MIT licence (`app/THIRD_PARTY.md`). Quiet's licence does not cover its name or icon, and none of Quiet's art ships any more.
