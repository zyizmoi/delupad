# Delupad beta — tester guide

Thank you for testing Delupad. This beta is for **macOS, Linux and
Android**. This round is `0.2.0-beta.3`. These are tester builds from outside
the app stores (ad-hoc signed on Mac, not notarized), so your device may ask
you to confirm the first launch or the install. That is expected.

Your build stamp looks like `0.2.0-beta.3+20261217T0600Z` (version, then
build time; some builds add a short code after the time). You will find it in
**Settings → About**. Please include it in every bug report.

## Before you start

- Test with a **copy** of a notes folder, or a fresh folder. Keep your
  original folder backed up until you trust the build.
- A new install suggests a `Documents/Delupad/notes` folder. On a Mac that is
  inside the app's own space
  (`~/Library/Containers/app.delu.pad/Data/Documents/Delupad/notes`), not the
  Documents folder you see in Finder. The first screen lets you **Choose
  another place…** or **Use a folder I already have…**.
- Install on a Mac or on Linux with the one-line installer below. For Android,
  use the file sent to you by the person running the beta.

## Getting a newer build

There is no in-app updater yet, so updating means installing the new build
over the old one. Quit Delupad first, then:

- **Mac:** run the one-line installer again (next section), or drag the app from
  the new disk image into Applications.
- **Linux:** run the one-line installer again (next section). If you installed
  an AppImage by hand, replace the file with the new one and make it
  executable again.
- **Android:** open the new `.apk` and install it over the old app. If Android
  refuses, ask the person who sent it **before** you uninstall anything.
  Uninstalling deletes the notes kept inside the app.

Then check the stamp in **Settings → About**.

## Install on macOS or Linux (one line, recommended)

Quit Delupad if it is open, then run this in Terminal:

```sh
curl -fsSL https://beta.example.com/install.sh | sh
```

It downloads the current beta for your Mac's chip from the latest release on
[GitHub](https://github.com/zyizmoi/delupad/releases), checks the download
against that release's SHA256SUMS file, refuses to run while Delupad is
open, and puts Delupad in your Applications folder. It stops and
installs nothing if any check fails. Because curl downloads carry no
quarantine flag, macOS does not block the first launch with the
"cannot verify" message below; the build is still ad-hoc signed and
not notarized by Apple, which is expected for a tester build.

To install one particular release instead of the latest, run the same command
with `DELU_BETA_TAG=v0.2.0-beta.3` (or the tag you want) just before `sh`.

## What the one line does on Linux

It works on x86_64 and aarch64 computers, for you only, with no sudo. It
downloads the current beta tarball from the latest GitHub release, checks it against
that release's SHA256SUMS file, and puts these in your home folder:

- the app in `~/.local/delupad.app`
- the commands `delu-pad` and `delu` in `~/.local/bin` (add that folder to your
  PATH if the installer says it is not there)
- a **Delupad** entry for your applications menu in
  `~/.local/share/applications`, with its icons in `~/.local/share/icons`

It stops and installs nothing if a check fails, if Delupad is running, or if
your system lacks a library Delupad needs (it names the missing ones). Run it
again to update. Delupad also needs a Vulkan graphics driver, which most
desktop Linux systems already have (on Debian or Ubuntu: `mesa-vulkan-drivers`
and `libvulkan1`). The Linux build targets glibc 2.35 and newer (Ubuntu 22.04
and later).

## Install on macOS by hand (manual .dmg fallback)

Download the `.dmg` for your Mac from the
[releases page](https://github.com/zyizmoi/delupad/releases). macOS asks twice: once for the disk image, and once for the app. This build
is ad-hoc signed and not notarized by Apple, which is normal for a tester
build. The file name says which Mac it is for: `macos-arm64` for Apple
silicon, `macos-x86_64` for Intel Macs.

1. Double-click the `.dmg`. macOS says it was not opened. Choose **Done**,
   not **Move to Trash**.
2. Open **System Settings → Privacy & Security** and scroll down to the line
   about the `.dmg`. Choose **Open Anyway**, then **Open Anyway** again,
   enter your Mac's administrator name and password and choose **OK**. The
   disk image opens.
3. Drag **Delupad** into **Applications**. If an older Delupad is already
   there, macOS asks whether to replace it: choose **Replace**.
4. Double-click Delupad in Applications. macOS says it was not opened. Choose
   **Done** again.
5. Back in **Privacy & Security**, choose **Open Anyway** for Delupad, then
   **Open Anyway**, the administrator name and password, and **OK**. Delupad
   starts.
6. From then on, Delupad opens normally.

(On macOS 15 and later, right-click → Open no longer gets past this. Apple's
guide: [open an app that can't be installed or verified](https://support.apple.com/guide/mac-help/open-apps-that-cant-be-installed-or-verified-mh40246/mac).)

## Install on Linux by hand (AppImage)

If the one line does not suit you, download the AppImage from the
[releases page](https://github.com/zyizmoi/delupad/releases) instead.

1. Make the AppImage executable and run it:

   ```sh
   chmod +x delu-pad-*.AppImage
   ./delu-pad-*.AppImage
   ```

2. If it cannot mount (no FUSE on your system), extract it and run the
   extracted app instead:

   ```sh
   ./delu-pad-*.AppImage --appimage-extract
   ./squashfs-root/AppRun
   ```

The Linux build targets glibc 2.35 and newer (Ubuntu 22.04 and later).

## Install on Android

You need a phone or tablet with Android 8 or newer and a 64-bit ARM
processor (almost every one sold in recent years).

1. Save the `.apk` file we sent you on the device and open it.
2. Android asks you to allow installs from the app you opened it with (your
   browser, mail or files app). Allow it, go back, and choose **Install**.
   Play Protect may also ask you to confirm.
3. Open Delupad.

Your notes are kept inside the app, so **uninstalling Delupad on Android
deletes them**. Install a newer build over the old one instead. To work with
a folder that stays on the device, use **Add folder**.

## What this beta does not do yet

- **No sync.** **Settings → General → Sync** shows the sync rows greyed out
  with a “Coming soon” tag, and this build cannot start a sync round. There is
  no account, and your notes stay in the folder on your device.
- **No voice notes.** The voice buttons and the Voice settings page are gone for
  now. Your system's own dictation still types into a note.
- **Delu does nothing until you connect an AI.** The beta ships with no AI
  service connected and carries no API keys. In **Settings → Delu AI**, add your
  own key or sign in. Delupad asks once before anything is sent. After that,
  what goes to your service is: the paragraphs Delu reads, with the note's
  title; up to five short passages from earlier notes when it looks for
  contradictions; your reply and Delu's comment when you **Argue back**; and
  passages from pairs of your notes when Delu suggests how they are linked.
  That is the only way note text leaves your device.
- **No telemetry and no update check.** GitHub serves the release files
  and keeps its own download counts; the install address serves the installer
  and may count those requests (country, curl or browser, no IP address); the app sends nothing about you.
  Other downloads happen only when you ask: the search model (about 30 MB,
  once, from huggingface.co, then used on your device) and web images in notes
  (off by default; clicking one loads it). **Settings → General → Network and
  privacy → Every network path → Read the guide** lists each path.
- No Windows, iOS or web version in this round.

## What to try in this round

Short notes are welcome: try a small folder with a few short paragraphs as well
as a long one. Keys are written for Mac; on Linux use Ctrl instead of ⌘.

**Writing**

- Write, quit, reopen. Your words are plain Markdown (`.md`) files.
- On a new install, go through **Getting started**. To see it again, use
  **Settings → General → Getting started → Open**. The one-page tour is at
  **Settings → About → Open the tutorial**.
- Paste or cut, then Undo. Only the paste or cut should come back.
- Keep a note open, change the same file in another editor, then come back.

**Comments and replies** (most of this needs an AI service)

- Select some words and add your own comment with ⌘⇧K, or highlight them with
  ⌘⇧Y. These work without AI.
- Delete one of your own comments, then choose **Undo** within 8 seconds.
- Press **Check me** (⌘↵). Try **Fair point**, **Dismiss** and **Argue back**.
- Type half a reply, open another note, then come back. Quit and reopen too. Your
  words should still be there.
- Send a reply and press **Stop** before the answer arrives.
- Rename or move a note that has comments. They should go with it.

**Held keys**

- Hold the arrow keys, Backspace and Return in a note, in a comment and on a
  button. Open a second window with ⌘⇧N and try again. A held key should never
  change a note you were not typing in.

**Graph and Connections**

- Open **Links** in the top bar. Try the All, Tensions, Related and Links
  filters, and drag the panel wider and narrower.
- Open the Graph and switch between **Links** and **Table**.
- In **Settings → Connections and graph**, under **Find notes about the same
  thing**, choose **Download (30 MB, once)**. With an AI connected, look at what
  Delu suggests, then **Confirm** or **Not related**. Turn **Suggest how notes
  relate** off and check that the suggestions stop.

**API keys**

- Paste a key in **Settings → Delu AI**. It should show as dots. Once saved, you
  should see only a short hint, with **Replace key** and **Remove**. There should
  be no way to see or copy the whole key again. If you find one, tell us.

**Android**

- Hold a word to select it, then drag the handles to the top or bottom edge. The
  page should scroll.
- Select a sentence, hold the selected words, and drag them somewhere else.
- Tap **Copy all** on the selection bar, then paste into another app.
- Type several paragraphs quickly. Nothing should repeat or go missing.

## Known points

- If a note starts with a picture, a table or a divider and you press Return at
  the end of its title, Delupad adds an empty line above it. This is expected.
  Delete the line if you do not want it.
- The first time you open the Mac app from the disk image, macOS blocks it. See
  [the by-hand install](#install-on-macos-by-hand-manual-dmg-fallback). The
  one-line installer avoids this.

## Uninstalling and removing your data

On a computer, deleting the app does not delete the data it made, so there is a button for
it: **Settings → About → Remove Delupad's data…**. The sheet it opens says
what goes (your settings and preferences, saved sign-ins and keys, and the
downloaded search model), lists the note folder paths that stay, and warns
you if the recovery folder holds unsaved text. It also offers an unchecked
option to also remove the `.delu` folders beside your notes: checking it
removes Delu's comments, the Graph data, history, the library index and
settings, and the Delupad Trash in them, so leave it off to keep all of
that. Choose **Remove** and Delupad deletes its data, then quits. Your
notes are never deleted; if a note folder lives inside the app data folder,
the sheet says so and leaves it in place.

Doing it by hand (for example after the app is already gone):

On Android, uninstall Delupad in the device's settings: that removes the app
and everything it kept inside itself, **your notes there included**. Files in a
folder you added stay. On Mac and Linux:

1. Delete the app: **Delupad** from Applications (Mac); on Linux, if you used the
   one-line installer, the folder `~/.local/delupad.app`, the links `delu-pad` and
   `delu` in `~/.local/bin`, `~/.local/share/applications/app.delu.pad.desktop` and
   the `app.delu.pad.png` files under `~/.local/share/icons/hicolor`, or the
   AppImage file if you used that.
2. Delete the data folder:
   - Mac: `~/Library/Containers/app.delu.pad/Data/Library/Application Support/delu-pad`
     (the current sandboxed build); older builds used
     `~/Library/Application Support/delu-pad`. The cache is
     `~/Library/Caches/delu-pad`, and the logs are in
     `~/Library/Logs/delu-pad` (inside the container's `Data/Library/Logs`
     for the sandboxed build).
   - Linux: `~/.local/share/delu-pad` (the logs are in its `logs` folder),
     and the cache `~/.cache/delu-pad`.
3. Delete the saved sign-ins and keys from your keychain. Delupad keeps
   everything under two service names you will recognise: `Delupad AI keys`
   (AI provider keys and the ChatGPT sign-in) and `Delupad sync and git`
   (the Delu Sync token, git tokens and SSH keys). If you used beta.1, your
   keys were saved under the older names `pad.delu.reader` and
   `app.delu.pad` instead: the app moves each one to the new name the first
   time it uses it, and the old copy goes then. Until a key has been used
   since beta.1, it may still sit under its old name, so delete both pairs
   of names to be sure nothing is left. On a Mac, open Keychain Access,
   search for each name, and delete every matching item. On Linux, open
   your keyring app (for example Seahorse on GNOME), search for the same
   names under Passwords, and delete the matching entries. Do not touch
   entries of other apps.

Your notes folder and the `.delu` folders beside your notes are yours. If
you delete them too, Delu's comments, the Graph data and the Trash in them
go with them.

## Reporting a bug

Send your report to the person who sent you this build, or file it on the
[issue tracker](https://github.com/zyizmoi/delu-pad/issues) if you have access.
Please include:

- the **build stamp** from Settings → About;
- Mac (Apple silicon or Intel), Linux (`arm64` or `x86_64`), or your Android
  device, and the OS version;
- the steps you took, what happened, and what you expected instead;
- a screenshot for anything visual;
- whether the app quit completely, or only part of it misbehaved.

Attach a note file only if you are comfortable sharing it — redact anything
personal first. Beta builds carry no API keys, so there is nothing to leak
from the app itself, but your note text is yours.
