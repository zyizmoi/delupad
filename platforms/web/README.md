# Delupad for the web

The website's example notebooks (the website lives in its own repository, not this one) run Delupad itself, compiled for wasm32. The web and desktop apps share their source. GPUI's single-threaded web backend in `vendor/gpui/crates/gpui_platform_web` builds on the stable toolchain.

## Platform differences

- **Files.** The web library lives in memory (`delu_doc::vfs`). Desktop delegates to `std::fs`. The browser unpacks a library bundle on startup. Edits are journalled (`delu_doc::vfs_journal`) and saved behind the scenes (`src/web/storage.rs`, `src/web/persist.js`) to the browser's private file system (OPFS), or to a real folder opened with "Open folder…" in Chromium; later visits load that instead of the bundle. Query paths through `PathExt` (e.g. `p.fs_exists()`), since native `Path` methods query the real filesystem. Use `fs_is_absolute()` because `Path::is_absolute()` always returns false on wasm32-unknown-unknown. Pictures are fetched on first display, so until then they don't exist: check `vfs::lazy(p)` beside `p.fs_is_file()` where a missing file would be dropped.
- **Time and processes.** Use `web_time::{Instant, SystemTime}`, which maps to std on desktop. In a browser, `std::time::Instant::now()` panics, and the clock starts at 0 when the page loads, so `Instant::now() - d` panics during the first `d`: keep "long ago" as `None` or use `checked_sub`. Similarly, use `vfs::temp_dir()` and `vfs::process_id()` in place of `std::env::temp_dir()` and `std::process::id()`. Clippy denies those std calls in the wasm32 build (`clippy.toml`), and both `scripts/check.sh` (when the target is installed) and CI on every push to main lint that build, so a std time where core's `vfs` hands out `web_time` fails there too.
- **Fonts.** The browser cannot enumerate system fonts, and asking for a family it doesn't have panics (so the Chinese punctuation face, `ui::CJK_PUNCT_FONT`, is off). The page draws with the embedded Delu fonts (`assets/fonts/delu`) and uses browser fallback for Chinese (`CanvasFontFallback::EmojiAndCjk`). Arabic and Hebrew have no Canvas path (Arabic joins), so `assets/fonts/script` carries two small subsets, embedded for wasm only and registered on the first note that shows the script (`src/script_fonts.rs`); a Latin page never parses them. Vendor patch 0029 maps `.SystemUIFont` to the app's UI font.
- **Images.** The bundle excludes `.assets/`. Images sit alongside it and download on first display via `vfs::add_lazy`, with a loading indicator while pending.
- **Shortcuts.** Mac browsers use macOS bindings (⌘), and other platforms use PC bindings (`shortcuts::mac()`).
- **Startup.** The web app opens on Home (desktop reopens the last document), so visitors see the whole notebook first. The page measures its own startup (`performance.mark`s in `platforms/web/index.html` and `apps/delu-pad/src/startup.rs`); `__delu.startup()` in a debug-api build returns every phase, and a debug build logs one summary line. The budget is in `.config/budgets.json`.
- Global hotkeys, automatic updates, printing, system notifications, Quick Look and Show in Finder are desktop-only. The web entry point is `src/web.rs`.

## Build

Install the target with `rustup target add wasm32-unknown-unknown`, the wasm-bindgen-cli version matching Cargo.lock with `cargo install wasm-bindgen-cli --version <version> --root ~/.local/wasm-bindgen-<version>`, and Binaryen for `wasm-opt`.

```sh
platforms/web/build.sh <directory>               # Production: web profile and wasm-opt -Oz (a few minutes)
FAST=1 platforms/web/build.sh <directory>        # Debugging: release profile, skip wasm-opt
```

Delu Sync is switched off in the web build (`apps/delu-pad/src/delu_sync/gate.rs`): Settings shows its rows as “Coming soon” and no sync runs, and the web build has no git sync either. What follows is build plumbing for when that gate opens.

The page CSP (`connect-src` in `index.html`) names no Delu Sync origin and, in quick builds only, loopback. A browser build reaches a Delu Sync server at another address only when its origin is added at build time, space-separated, as plain `http(s)://host[:port]` origins:

```sh
DELU_WEB_CONNECT_ORIGINS="https://sync.example.com" platforms/web/build.sh <directory>
```

The website (its own repository) does not embed or serve the app, and no web release is hosted today; the output directory is for a host the maintainer picks. Compressed transfers are about 7 MB of Wasm (Brotli) and 2 MB of fonts. The fonts are embedded in the Wasm (`assets/fonts/delu`) and registered with the text system before the first frame, so startup waits on no font request: the page preloads only the Wasm and the library bundle, and the dev server `scripts/web-serve.py` (started by `scripts/web-dev.sh`) marks every response no-cache (QA 56 E1) while the Wasm URL carries a content hash.
### No service worker

The web build has no service worker, and does not need one: the app is a static bundle, the Wasm URL carries a content hash (`build.sh`), and `_headers` makes the page and its JS glue revalidate on every load. A worker is the one thing that can keep an old `index.html` or glue beside a newer Wasm; that pairing fails at instantiate time with a WebAssembly LinkError (QA 57 on a leftover origin at `127.0.0.1:8791`). So `index.html` asks `navigator.serviceWorker.getRegistrations()` on every load, and when an origin still holds a registration (from an older build, another app, or a proxy) it unregisters it, deletes the origin's Cache Storage (only worker caches: IndexedDB and localStorage hold the user's library and settings and are left alone), and reloads once into the network build. The reloaded page deletes caches once more, because the old worker can re-add its navigation cache while the reload passes through it. The cleanup is small, runs in a fresh page only, and is inert on a clean origin. Do not add a caching worker later without folding the build hash into its cache name and deleting old caches on activate.

## Example libraries

Persona materials live in the private `marketing/mock-users/<name>/` directory. For each library:

1. Build the folder as a user has it with the persona's `build_library.sh`: her vault (Markdown, pictures in `.attachments/` by relative links) is a folder opened in place. `WEB=1 QMD_REPO=<this checkout>` readies it for the web: pictures as 1400 px JPEGs with their links rewritten, and preferences in English without the update check or the quick-note hotkey.
2. Set the top-level order with `platforms/web/curate.py <library> "<top-level-name>" …` before anything opens it: Home and the sidebar list folders newest first, and the script dates the folders in that order. Han Meimei's leads with `Index Blue "Signals & Clocks" "Old Medicine" "Manuscripts & Murals" "Maps & Cities" Seeing "Natural History" Journal`, as in the README's picture.
3. Open it once with a devtools build (`tools/harness/run.py` with `FDL_LIB_NAME="Delu Notes"`, the web build's folder name), which writes `.delu/library/` (the order kept in `.delu/library/meta`, the hotkey off in `shortcuts.json`). Bundle that copy, without `.delu/library/local/` and the window size in `.delu/library/settings.json`.
4. Run `platforms/web/bundle.py <library> <directory>/libraries/<name>.qmdb`. It copies the pictures (`.assets/` and every other picture) to `libraries/<name>/` and lists them for fetching on first display. Bundles are zlib-compressed (they start with `QMZ1`) because static hosting does not compress `.qmdb`. `--inline-pictures` packs the pictures inside instead, for a bundle unpacked onto a disk (the first-launch demo of the desktop and Android builds, `platforms/web/demo_bundle.py`).

Open a library at `/demo/?lib=<name>`. The notebook pages, their screenshots and the persona list live in the website repository.
