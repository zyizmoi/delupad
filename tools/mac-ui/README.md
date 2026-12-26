# Tests of the real Mac app

Short tests that drive Delupad on macOS from outside, with Appium and its [Mac2 driver](https://github.com/appium/appium-mac2-driver) (on Apple's XCTest). They cover what only the real app can show: the menu bar, the window, quitting, the real pasteboard and open panel, and the saved file.

| Flow | What it does | Checks a third argument can break |
|---|---|---|
| `newnote` | writes a note, quits, opens again | `typed saved reopen quit kept` |
| `menu` | Undo and Redo from the menu bar | `typed undo redo` |
| `resize` | narrow, back, full screen, back | `narrow narrow-layout wide full windowed untouched` |
| `drag` | holds a word and drags it | `word-found moved` |
| `firstrun` | the introduction on an empty library, then no introduction the second time | `intro saved quit once` |
| `disk` | opens a Markdown file from the File menu, checks that the bottom bar names its folder, adds a sentence: every other byte stays | `opened place bytes quit bytes-after-quit` |
| `outside` | another program changes the open note, once while it is still and once while you type | `typed shown seen mid-typing merged merged-stays` |
| `clipboard` | Edit › Copy and Paste through the Mac's pasteboard | `typed copied pasted` |
| `trash` | deletes a note from its menu and restores it from Trash | `typed deleted restored` |
| `move` | drags a note's row and a folder's row onto a folder in the sidebar, and two ticked cards on a folder page, each taken back with Undo; moves the open note with Connections showing, then into a second main folder | `docked row-moved row-undone folder-moved folder-undone both-moved both-undone listed open-moved listed-moved open-undone listed-undone quit second-listed second-moved` |
| `hold` | holds a card to see what it is connected with, goes on to the Graph, and comes back with Esc and with Back | `docked folder-page held-open held-named graph escape-page escape-folder graph-again back-page back-folder` |

`move` and `hold` start from two notes that link each other and two empty folders. They widen the window to 1000 points or more, because a narrower one has its sidebar in a drawer whose rows take no drop. They save a picture after every step to `fail/steps/`, so that the run script copies them out: look at them.

Renaming a note by its title is not here: `render_tests/title_file.rs` already drives it through the whole window on real files.

They open the app and type into it, so they only run in a **throwaway macOS virtual machine** and refuse anywhere else. Each run uses a fresh copy of a sample library, keeps keys in memory and needs no AI key.

## Set up the machine once

- Xcode, its licence accepted and `xcodebuild -runFirstLaunch` done
- Node, then `npm install -g appium` and `appium driver install mac2`
- the permissions in the driver's [getting started guide](https://github.com/appium/appium-mac2-driver/blob/master/docs/getting-started/index.md)
- no notifications on screen: a banner over a button takes the click, and Appium still reports success

Tried on 23 Dec 2026 with macOS 26.6 (guest), Xcode 27.3, Node 24, Appium 4.1.0 and mac2 5.6.1.

## Run

Build a debug app and bundle it (`cargo build -p delu-pad`, then `scripts/dev-bundle.sh`), copy the bundle and this folder into the machine, then:

```sh
appium server -a 127.0.0.1 &
DELUPAD_APP="$HOME/Delupad Dev.app" node flows.mjs
```

`node flows.mjs <flow> <runs>` runs one flow (or `all`) several times and prints one line per flow. A third argument breaks one check on purpose, to prove it can fail: `node flows.mjs newnote 1 reopen`. The exit code is 1 when a run fails. Every run goes to `results.jsonl` and pictures of failures to `fail/`, both under `~/delupad-ui` (`DELUPAD_UI_DIR`).

## Writing more

- Find controls by name. The names are the ones a screen reader gets, so a test that cannot name a control has found a fault in the app.
- Judge a note by its saved file. Its title and paragraphs are in the accessibility tree too (a text area named `Note`): use them to find a note and to wait for it to redraw.
- Match `value` whole. A text operator on it (`ENDSWITH`, `CONTAINS`) ends the app: XCTest runs it inside the app, and a heading's value is its level, a number.
- In the app's own menus, click a row by its rectangle (`macos: click`). On 23 Dec, `element.click` on one took 53 seconds and did nothing.
- Wait for something you can name before the next key: the window redraws after the file changes, and a key sent in between is lost.
- Paste long text into system panels. Appium types one key every 0.2 s, and a typed path once outlasted a call's three minutes.
