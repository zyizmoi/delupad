# Tests of the real Mac app

Short tests that drive Delupad on macOS from outside, with Appium and its [Mac2 driver](https://github.com/appium/appium-mac2-driver) (on Apple's XCTest). They cover what only the real app can show: the menu bar, the window, quitting and the saved file.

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

`node flows.mjs <flow> <runs>` runs one flow (`newnote`, `menu`, `resize`, `drag`) several times. A third argument breaks one check on purpose, to prove it can fail: `node flows.mjs newnote 1 reopen`. The exit code is 1 when a run fails. Results go to `results.jsonl` and pictures of failures to `fail/`, both under `~/delupad-ui` (`DELUPAD_UI_DIR`).

## Writing more

- Find controls by name. The names are the ones a screen reader gets, so a test that cannot name a control has found a fault in the app.
- Judge a note by its saved file. Its words are not in the accessibility tree.
- In the app's own menus, click a row by its rectangle (`macos: click`). On 23 Dec, `element.click` on one took 53 seconds and did nothing.
