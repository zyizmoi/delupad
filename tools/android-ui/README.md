# Tests of the real Android app

Short tests that drive Delupad on a real phone from outside, with Appium and its [UiAutomator2 driver](https://github.com/appium/appium-uiautomator2-driver). They cover what only a phone can show: its own keyboard, the Back gesture, shared storage, the system clipboard, turning the screen, and leaving and ending the app. A note is judged by its saved file and by the names a screen reader gets.

| Flow | What it does | Checks a third argument can break |
|---|---|---|
| `newnote` | writes a note, reads its file with the app in front (new, then changed), leaves, ends the app, opens it again | `typed new-file changed-file left saved reopen kept` |
| `link` | Return in the title, two links closed, a link picked from `@`, Return and a list ended by Return, each with the next keys right behind, as key events with no pause between them | `title typed letters` |
| `selection` | holds a word, drags the handle, Aa, Bold, Undo | `typed bar handle-shown bold handle undo` |
| `back` | the Back gesture from the comments sheet, the drawer, Settings and a note, until the phone's home screen | `keyboard card drawer about settings note out` |
| `drawer` | opens a note from the drawer, switches library and back | `drawer opened switched returned` |
| `clipboard` | pastes what another app copied, then Copy all | `pasted copied` |
| `rotate` | turns the phone on its side and back while typing: the line stays in view | `turned caret typed caret-typing upright caret-back saved` |
| `title` | the bar over the keyboard in the title, then a new title renames the file | `bar renamed content` |
| `resume` | leaves in the middle of a word and comes back | `left-mid-word shown word` |

Every flow that leaves the app can also break `left`.

## What it does to the phone

- Delupad opens the note that was last open. Every flow first goes from there to the library's own screen: the drawer, the library button if another library is chosen, then the library's row. If the screen has no way there, the flow fails without a tap.
- It types into the notes of one library (`QA library`) and checks that library is the chosen one before it types. Notes are titled `trial …`. A run that passes removes its own; a failed run's stay.
- Before every tap, swipe or key it looks, in the same shell command on the phone, that the app's window has the focus and that neither the notification shade nor a banner covers it. For a tap or a swipe, the frontmost window that takes touches at that point must also be the app's or the keyboard's: system windows that take no focus, such as Android's clipboard preview, can cover a button. If not, the run stops with `STOP` and nothing more is touched.
- The driver installs three helper apps: `io.appium.settings`, `io.appium.uiautomator2.server` and `io.appium.uiautomator2.server.test`. To take them off, `adb uninstall` each.
- The first session, which installs them, also grants them permissions, adds them to the battery optimisation exceptions and lets `io.appium.settings` mock the location. Once they are on the phone the tests skip that set-up (`skipDeviceInitialization`, `skipServerInstallation`, an empty `mockLocationApp`). Take the helpers off after upgrading the driver, so that it installs the new ones.
- Every session sets the phone's `hidden_api_policy` settings and deletes them at its end. No capability turns this off (`ignoreHiddenApiPolicyError` only ignores a failure to set them). A run that is cut leaves them at 1: see below.
- The clipboard flow replaces the phone's clipboard and empties it at the end. It never reads the clipboard: the driver's `getClipboard` switches the phone to Appium's keyboard to do that and leaves it among the enabled ones. What was copied is read by pasting it.
- The rotation flow locks and turns the screen, and puts back what was set.
- It changes no keyboard: the phone's own one is what is tested.

After a run that was cut (a killed shell, a pulled cable):

```sh
for k in hidden_api_policy hidden_api_policy_p_apps hidden_api_policy_pre_p_apps; do adb shell settings delete global $k; done
adb shell settings put system accelerometer_rotation 1   # if you use auto-rotate
```

## Set up once

- Node, a JDK (`JAVA_HOME`) and the Android SDK's platform and build tools (`ANDROID_HOME`), as the driver's [getting started guide](https://github.com/appium/appium-uiautomator2-driver/blob/master/docs/getting-started/index.md) says
- Appium and the driver in a folder of their own: `npm install --prefix <dir> appium`, then `APPIUM_HOME=<dir>/home node <dir>/node_modules/appium/index.js driver install uiautomator2`
- on the phone: USB debugging, gesture navigation, Gboard as the keyboard, a debug or nightly build of Delupad, a library named `QA library` in `Documents` and a second one (`Demo`)

Tried on 24 Dec 2026 with Android 17 on a 1080 × 2400 screen, Node 24, Appium 4.1.0 and uiautomator2 10.10.0.

## Run

Unlock the phone and leave it on its home screen, then:

```sh
APPIUM_HOME=<dir>/home node <dir>/node_modules/appium/index.js server -a 127.0.0.1 &
ANDROID_UI_SERIAL=<serial from adb devices> node flows.mjs
```

`node flows.mjs <flow> <runs>` runs one flow (or `all`) several times and prints one line per flow. A third argument breaks one check on purpose, to prove it can fail: `node flows.mjs newnote 1 reopen`. The exit code is 1 when a run fails and 3 when the run stopped. Every run goes to `results.jsonl` and, for a failure, a picture of the app's last screen (without the status bar) and, if it is still in front, the names on it go to `fail/`, both under `~/delupad-android-ui` (`ANDROID_UI_DIR`).

| Setting | Default |
|---|---|
| `ANDROID_UI_SERIAL` | none, required |
| `ANDROID_UI_APP` | `app.delu.pad.nightly` |
| `ANDROID_UI_LIBRARY`, `ANDROID_UI_OTHER_LIBRARY` | `QA library`, `Demo` |
| `ANDROID_UI_FOLDER` | `/sdcard/Documents/<library>` |
| `ANDROID_UI_SERVER` | `http://127.0.0.1:4723` |

The capabilities are `noReset` (the driver would otherwise clear the app's data), `suppressKillServer`, `skipUnlock`, `skipLogcatCapture` and `autoLaunch` off ([capabilities](https://github.com/appium/appium-uiautomator2-driver/blob/master/docs/reference/capabilities.md)), with the [`enableMultiWindows` setting](https://github.com/appium/appium-uiautomator2-driver/blob/master/docs/guides/multiwindow.md) so that the keyboard's keys are in the tree.

## Writing more

- Find controls by name (`press`, `wait`). A control a test cannot name is a fault in the app.
- Wait for something you can name, never for a time. `still` waits until a node stops moving: a tap on a drawer that is still sliding in lands on something else.
- After the app copies, or the clipboard is set, wait with `previewGone()` before touching the bottom of the screen.
- A note's file is written while the app is in front, about half a second after the last key. `newnote` holds it to 2 seconds.
- `input` from adb does the touching, so that the guard and the tap are one command. Appium reads the tree and the clipboard.
- The selection handles have no name; `selection` finds the end one by what changed on screen.
- WebDriver calls, `check` and the report line are shared with the Mac tests (`../mac-ui/shared.mjs`).
