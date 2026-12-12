# Delu Pad for the web

The website's example notebooks (`site/public/notebooks/`, not in this repo) run Delu Pad itself, compiled for wasm32. The web and desktop apps share their source. GPUI's single-threaded web backend in `vendor/gpui/crates/gpui_platform_web` builds on the stable toolchain.

## Platform differences

- **Files.** The web library lives in memory (`delu_doc::vfs`). Desktop delegates to `std::fs`. The browser unpacks a library bundle on startup. Edits are journalled (`delu_doc::vfs_journal`) and saved behind the scenes (`src/web/storage.rs`, `src/web/persist.js`) to the browser's private file system (OPFS), or to a real folder opened with "Open folder…" in Chromium; later visits load that instead of the bundle. Query paths through `PathExt` (e.g. `p.fs_exists()`), since native `Path` methods query the real filesystem. Use `fs_is_absolute()` because `Path::is_absolute()` always returns false on wasm32-unknown-unknown. Pictures are fetched on first display, so until then they don't exist: check `vfs::lazy(p)` beside `p.fs_is_file()` where a missing file would be dropped.
- **Time and processes.** Use `web_time::{Instant, SystemTime}`, which maps to std on desktop. In a browser, `std::time::Instant::now()` panics, and the clock starts at 0 when the page loads, so `Instant::now() - d` panics during the first `d`: keep "long ago" as `None` or use `checked_sub`. Similarly, use `vfs::temp_dir()` and `vfs::process_id()` in place of `std::env::temp_dir()` and `std::process::id()`. Clippy denies those std calls in the wasm32 build (`clippy.toml`), and both `scripts/check.sh` (when the target is installed) and CI on every push to main lint that build, so a std time where core's `vfs` hands out `web_time` fails there too.
- **Fonts.** The browser cannot enumerate system fonts, and asking for a family it doesn't have panics (so the Chinese punctuation face, `ui::CJK_PUNCT_FONT`, is off). The page draws with the embedded Delu fonts (`assets/fonts/delu`) and uses browser fallback for Chinese (`CanvasFontFallback::EmojiAndCjk`). Arabic and Hebrew have no Canvas path (Arabic joins), so `assets/fonts/script` carries two small subsets, embedded for wasm only and registered on the first note that shows the script (`src/script_fonts.rs`); a Latin page never parses them. Vendor patch 0029 maps `.SystemUIFont` to the app's UI font.
- **Images.** The bundle excludes `.assets/`. Images sit alongside it and download on first display via `vfs::add_lazy`, with a loading indicator while pending.
- **Shortcuts.** Mac browsers use macOS bindings (⌘), and other platforms use PC bindings (`shortcuts::mac()`).
- **Startup.** The web app opens on Home (desktop reopens the last document), so visitors see the whole notebook first. The page measures its own startup (`performance.mark`s in `platforms/web/index.html` and `apps/delu-pad/src/startup.rs`); `__delu.startup()` in a debug-api build returns every phase, and a debug build logs one summary line. `docs/architecture/PERFORMANCE.md` (Web startup) has the numbers and the budget.
- Global hotkeys, automatic updates, printing, system notifications, Quick Look and Show in Finder are desktop-only. The web entry point is `src/web.rs`.

## Build

Install the target with `rustup target add wasm32-unknown-unknown`, the wasm-bindgen-cli version matching Cargo.lock with `cargo install wasm-bindgen-cli --version <version> --root ~/.local/wasm-bindgen-<version>`, and Binaryen for `wasm-opt`.

```sh
platforms/web/build.sh site/public/demo          # Production: web profile and wasm-opt -Oz (a few minutes)
FAST=1 platforms/web/build.sh <directory>        # Debugging: release profile, skip wasm-opt
```

The page CSP (`connect-src` in `index.html`) names the hosted Delu Sync origin and, in quick builds only, loopback. A browser build reaches a self-hosted Delu Sync server at another address only when its origin is added at build time, space-separated, as plain `http(s)://host[:port]` origins:

```sh
DELU_WEB_CONNECT_ORIGINS="https://sync.example.com" platforms/web/build.sh <directory>
```

Settings › Sync › Delu Sync › Advanced says so plainly, so an unlisted own-server address never fails silently.

The generated `site/public/demo/` directory stays outside version control and deploys with the site (`cd site && npx wrangler@4 deploy`). Compressed transfers are about 7 MB of Wasm (Brotli) and 2 MB of fonts. The fonts are embedded in the Wasm (`assets/fonts/delu`) and registered with the text system before the first frame, so startup waits on no font request: the page preloads only the Wasm and the library bundle, and the dev server `scripts/web-serve.py` (started by `scripts/web-dev.sh`) marks every response no-cache (QA 56 E1) while the Wasm URL carries a content hash. The site's home page prefetches the Wasm when idle.

### No service worker

The web build has no service worker, and does not need one: the app is a static bundle, the Wasm URL carries a content hash (`build.sh`), and `_headers` makes the page and its JS glue revalidate on every load. A worker is the one thing that can keep an old `index.html` or glue beside a newer Wasm; that pairing fails at instantiate time with a WebAssembly LinkError (QA 57 on a leftover origin at `127.0.0.1:8791`). So `index.html` asks `navigator.serviceWorker.getRegistrations()` on every load, and when an origin still holds a registration (from an older build, another app, or a proxy) it unregisters it, deletes the origin's Cache Storage (only worker caches: IndexedDB and localStorage hold the user's library and settings and are left alone), and reloads once into the network build. The reloaded page deletes caches once more, because the old worker can re-add its navigation cache while the reload passes through it. The cleanup is small, runs in a fresh page only, and is inert on a clean origin. Do not add a caching worker later without folding the build hash into its cache name and deleting old caches on activate.

## Example libraries

Persona materials live in the private `marketing/mock-users/<name>/` directory. For each library:

1. Build the folder as a user has it with the persona's `build_library.sh`: her vault (Markdown, pictures in `.attachments/` by relative links) is a folder opened in place. `WEB=1 QMD_REPO=<this checkout>` readies it for the web: pictures as 1400 px JPEGs with their links rewritten, and preferences in English without the update check or the quick-note hotkey.
2. Set the top-level order with `platforms/web/curate.py <library> "<top-level-name>" …` before anything opens it: Home and the sidebar list folders newest first, and the script dates the folders in that order. Han Meimei's leads with `Index Blue "Signals & Clocks" "Old Medicine" "Manuscripts & Murals" "Maps & Cities" Seeing "Natural History" Journal`, as in the README's picture.
3. Open it once with a devtools build (`tools/harness/run.py` with `FDL_LIB_NAME="Delu Notes"`, the web build's folder name), which writes `.delu/library/` (the order kept in `.delu/library/meta`, the hotkey off in `shortcuts.json`). Bundle that copy, without `.delu/library/local/` and the window size in `.delu/library/settings.json`.
4. Run `platforms/web/bundle.py <library> site/public/demo/libraries/<name>.qmdb`. It copies the pictures (`.assets/` and every other picture) to `libraries/<name>/` and lists them for fetching on first display. Bundles are zlib-compressed (they start with `QMZ1`) because static hosting does not compress `.qmdb`. `--inline-pictures` packs the pictures inside instead, for a bundle unpacked onto a disk (the first-launch demo of the desktop and Android builds, `platforms/web/demo_bundle.py`).

Open a library at `/demo/?lib=<name>`. To add a persona, generate the bundle, add an `index.html` modeled on an existing notebook and a 1280×800 devtools screenshot named `home.webp` in `site/public/notebooks/<name>/`, and add the entry to `notebooks/data.js`. The home page currently shows only Han Meimei (one `article.showcase` in `main.live`).

## Website

- `site/public/index.html` opens with the title, introduction and downloads. Next comes "Browse someone's notebook": a heading, one line of introduction, and Han Meimei's window right under it (the site shows this one example). Each persona's own page `site/public/notebooks/<name>/index.html` uses the same layout for one notebook.
- Window styling follows measurements from a macOS 26 screenshot: continuous corners with a 23 pt curve (visually about a 16 pt radius), 14 pt traffic lights spaced 23 pt apart, with the first center at (26.75, 23.75). The webpage draws the controls. The web app reserves 92 pt as on macOS (`theme::TRAFFIC_LIGHTS_W`).
- On desktop, a window loads the app at `/demo/?lib=<name>` when it enters the viewport; nothing loads with the page itself. Only one instance runs at a time. Starting another releases the offscreen one, which restarts on return. A transparent overlay lets the wheel scroll the page. A press removes the overlay and is handed to the app, whichever button it is (holding the wheel to pan a board works too). Moving the pointer out of the window restores it. Mobile shows `home.webp`.
- `site/public/window-resize.js` supplies resize behavior and styles. White outer handles resize the centered window horizontally on either side and vertically at the bottom. Double-click a handle to reset. Minimum size is 560×420. On first appearance the window briefly narrows and springs back, with a hint below. Resizing once sets `demo-resized` in localStorage to suppress the hint. These controls are desktop-only.
- The top GitHub button initially displays 1.9k stars, then fetches the live count from GitHub and caches it in the browser for one hour.
- The footer has another group of download buttons (`section.cta`).
- Persona descriptions in five languages live in `site/public/notebooks/data.js`.
