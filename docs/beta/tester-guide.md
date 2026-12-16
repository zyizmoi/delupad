# Delupad closed beta — tester guide

Thank you for testing Delupad. This beta is for **macOS, Linux and
Android**. These are tester builds from outside the app stores (ad-hoc signed
on Mac, not notarized), so your device may ask you to confirm the first
launch or the install. That is expected.

Your build stamp looks like `0.2.0-beta.1+20261213T0602Z` (a numbered beta
release: version, build time; a build straight from the tree also carries
the commit). You will find it in **Settings → About**. Please include it in
every bug report.

## Before you start

- Test with a **copy** of a notes folder, or a fresh folder. A new install
  defaults to `Documents/Delupad/notes`. Keep your original
  folder backed up until you trust the build.
- Install the Mac build with the one-line installer below. For Linux and
  Android, use the file sent to you by the person running the beta.

## Getting a newer build

Beta builds are numbered releases on the beta channel — the closed-beta
channel in the versioning scheme (`0.2.0-beta.1`, `0.2.0-beta.2`, and so
on). Mac builds are hosted at beta.example.com: to update, quit
Delupad and run the one-line installer again (next section). There is no
in-app updater in this beta build: the updater is built but switched off
until Delupad is signed with an Apple Developer ID, so updating always
means installing the new disk image or rerunning the one-line installer,
exactly as below. Linux and Android builds are sent directly by the person
running the beta, by the same message or shared folder as this one.
Builds made straight from the tree, like the ad-hoc packages behind
this guide, carry a `beta` marker in the stamp (for example
`0.1.0-beta+20261213T0602Z.<commit>`). To update by hand: check the
stamp in **Settings → About**, then replace the app in Applications
with the new one (Mac), replace the AppImage file and make it
executable again (Linux), or open the new `.apk` and install it over the
old app (Android).

## Install on macOS (one line, recommended)

Quit Delupad if it is open, then run this in Terminal:

```sh
curl -fsSL --proto =https --tlsv1.2 https://beta.example.com/install.sh | sh
```

It downloads the current beta for your Mac's chip, checks the download
against the published SHA256SUMS file, refuses to run while Delupad is
open, and puts Delupad in your Applications folder. It stops and
installs nothing if any check fails. Because curl downloads carry no
quarantine flag, macOS does not block the first launch with the
"cannot verify" message below; the build is still ad-hoc signed and
not notarized by Apple, which is expected for a tester build.

## Install on macOS by hand (manual .dmg fallback)

1. Open the `.dmg` and drag **Delupad** into **Applications**. The
   download's file name says which arch it is: `macos-arm64` for Apple
   silicon, `macos-x86_64` for Intel Macs.
2. Try to open Delupad once (double-click it in Applications). macOS will
   refuse and say it cannot verify the app, because this build is ad-hoc
   signed and not notarized by Apple. This is normal for a tester build —
   do not delete the app; the next step lets it through. (On macOS 15 and
   later, right-click → Open no longer bypasses this.)
3. Open **System Settings → Privacy & Security**, scroll down to the message
   about the blocked app, and choose **Open Anyway**. Enter your password,
   then choose **Open** when macOS asks again.
   (Apple's guide: [open an app that can't be installed or verified](https://support.apple.com/guide/mac-help/open-apps-that-cant-be-installed-or-verified-mh40246/mac).)
4. After that first open, the app launches normally from Applications.

## Install on Linux (AppImage)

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

- **No sync.** Settings → General (Sync section) shows both sync rows (git sync and
  Delu Sync) greyed out with a “Coming soon” tag. Nothing is uploaded, there is
  no account, and this build cannot start a sync round even if an older build
  left sync switched on in your settings. Your notes stay in the folder on
  this device.
- **Delu does nothing until you connect an AI.** The beta build ships with
  no AI provider connected and carries no API keys. If you pick a provider in
  Settings → Delu AI and add your own key or sign in, the paragraphs Delu reads
  (and, for earlier-note search, up to five matched passages from earlier
  notes) go to that provider. That is the only way note text leaves this
  device, and only when you set it up.
- **No telemetry and no update check in this build.** The download site counts downloads
  (file, version, country, curl or browser); the app sends nothing. The
  other network fetches happen only when you turn them on or click: the
  earlier-note search model (about 30 MB, downloaded once from
  huggingface.co, then used on this device) and web images in notes (off
  by default; clicking one loads it).
  **Settings → General → Network and privacy → Every network path** lists
  each path in full.
- Windows, iOS and web are not part of this beta yet; they are coming soon.

## Things to try

- Write and edit notes; quit and reopen the app; your words are plain Markdown
  (`.md`) files in your notes folder.
- Make folders, move notes, search, and open the graph.
- Change appearance settings and read the in-app guide (**Learn**).
- Keep notes open while you make a small edit to the same file in another
  editor, then come back to Delupad.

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

1. Delete the app: **Delupad** from Applications (Mac), or the AppImage file
   (Linux).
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
- Mac or Linux (`arm64` or `x86_64`), or your Android device, and the OS version;
- the steps you took, what happened, and what you expected instead;
- a screenshot for anything visual;
- whether the app quit completely, or only part of it misbehaved.

Attach a note file only if you are comfortable sharing it — redact anything
personal first. Beta builds carry no API keys, so there is nothing to leak
from the app itself, but your note text is yours.
