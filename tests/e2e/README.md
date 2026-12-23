# End-to-end tests of the web build

Whole flows in a real browser, driven by real mouse, touch and key events. Delupad draws on one
canvas, so the tests read places and text from `window.__delu`, which only the quick web build has
(`apps/delu-pad/src/delu_reader/debug.rs`). It is never used to act.

Not part of the Rust build and not run in CI.

## Run

```sh
(cd tests/e2e && npm ci && npm run browsers)    # once; about 400 MB of Chromium
FAST=1 platforms/web/build.sh target/e2e-web    # from the repo root
tests/e2e/run.sh target/e2e-web                 # builds nothing; exit code 0 only if all passed
```

`run.sh` serves the folder on the first free port from 8863 to 8866 (or on `E2E_PORT`), runs up to four browsers, ends
the server, and prints one line per test and then only the failures, each with its line and trace
(`npx playwright show-trace <trace.zip>`, https://playwright.dev/docs/trace-viewer). Arguments after
the folder go to Playwright: `run.sh target/e2e-web rename --repeat-each=20`.

The whole set takes about 40 s and up to 5.6 GB of memory with four browsers, or 2 min and 2 GB
with one (`run.sh <folder> --workers=1`), on an M-series Mac.

## The flows

Every test also fails on a page error, a wasm panic, a crash or a console error, and compares the
stored files after it: a note the flow did not name must be the same bytes, with none added or gone
(CONSTITUTION Article 7).

| File in `flows/` | What it does |
| --- | --- |
| `keeps-words` | a typed note is there after a reload |
| `delete-restore` | delete a note, restore it from Trash, byte for byte |
| `delete-keys` | the key typed after a delete changes no file; undo brings the note back |
| `rename-links` | `[[` link, follow it and go back, find a note in the palette, rename and see the link follow |
| `title-rename` | a word typed into an empty title and erased renames nothing; a half-typed title moves nothing until Return, then the link follows |
| `title-reload` | a reload while a title is half typed: the file keeps its name and the letters come back (a known fault) |
| `toggle` | a Toggle folded by a click writes nothing, stays folded after a reload, and Find opens it |
| `move` | move a note to another folder from its menu |
| `markdown` | headings, lists, to-dos and quotes typed as shortcuts; tick a box; reload |
| `slash` | a code block from the `/` menu |
| `highlight` | highlight words and write a note on them; reload |
| `paste` | a formatted page from the clipboard: list, table, formula |
| `drag-undo`, `drag-blocks` | a word, a block by its handle, several paragraphs; undo |
| `drag-paragraphs` | two held paragraphs sit under the pointer and drop between paragraphs |
| `undo-redo` | back and forth through edits |
| `comments` | dismiss, undo, pin and accept; reload |
| `graph` | confirm a link in Connections |
| `settings` | theme, text size and page width after a reload |
| `second-tab` | a second tab changes nothing, and takes over when the first closes or crashes |
| `versions` | restore an earlier version, take it back with Undo and with the keys |
| `copy` | Copy as Markdown: title and text; paste it into a new note |
| `download` | a Markdown export is a browser download, alone and as a zip with its pictures; a picture saved from the viewer |
| `consent`, `no-provider` | no words sent without a yes, none with no provider |
| `check-me`, `refused` | a read and a reply; the provider answers 401, 429, 500 |
| `touch` | the phone layout at 390 x 844: make a note, hold a word, drag it, undo, Connections; fold a Toggle by a tap |
| `screenshot` | off unless `E2E_SHOT=1`: one picture, compared on the machine that wrote it |

Find in note is only how `toggle` reaches folded words. The app's own tests check what it finds, and
the one thing a browser could add, its own find bar taking the key, does not happen in a headless one.

A test marked `test.fail` records a fault in the app, with the reason: it passes while the fault is
there and turns red when it is fixed, which is when the mark comes off. Marked today:

- `title-reload`: the letters of a half-typed title do not come back after a reload. They are kept
  in `.delu/library/local/<device id>/titles/`, and the web build does not keep its device id, so
  every page load makes a new one. The desktop app keeps its id.

## Rules

- Act only with Playwright's mouse, touch and keys (the phone's hold and drag go through the
  browser's input protocol). `__delu` is for finding and reading.
- Wait on state (`expect.poll`, `waitForFunction`), never for a length of time.
- No retries (`retries: 0`): a flaky test must show.
- Each test has a fresh browser context, so no notes or settings carry over.
- No network. `support/fake-ai.ts` answers the model calls inside the browser and cuts every other
  request off the page's origin. No key, no proxy, no open port.
- A new flow imports `test` and `open` from `support/test.ts`, and names the files it means to change
  with `library.touched(...)`.

## What these cannot see

Anything outside the browser build: native menus, windows, files on disk, the keychain, system
input methods, phone keyboards and a real phone's touch screen. The web build also differs from the
desktop app in storage, fonts and GPU backend (`platforms/web/README.md`).
