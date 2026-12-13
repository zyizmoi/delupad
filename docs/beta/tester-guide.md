# Delupad closed beta — tester guide

Thank you for testing Delupad. This beta is for **macOS and Linux** only;
Windows is paused for this round. The builds are unsigned tester builds
(ad-hoc signed on Mac, not notarized), so the first launch needs one extra
click — that is expected, and it is the only unusual step.

Your build stamp looks like `0.1.0-beta+20261213T0602Z.c688364` (version,
build time, commit), with the `beta` marker every beta build carries. You
will find it in **Settings → About**. Please include it in every bug report.

## Before you start

- Test with a **copy** of a notes folder, or a fresh folder. The app's default
  notes folder is `Delu Notes` in your Documents folder. Keep your original
  folder backed up until you trust the build.
- Install only the build file you were sent, from the person running the beta.

## Getting a newer build

There is no in-app updater in this beta, and no download page yet: until the
beta channel feed exists, new builds arrive the same way this one did —
sent by the person running the beta, by the same message or shared folder.
Beta builds carry a `beta` marker in their build stamp (for example
`0.1.0-beta+20261213T0602Z.c688364`; numbered beta releases look like
`0.2.0-beta.1`, `0.2.0-beta.2`, and so on). To update: check the stamp in
**Settings → About**, then replace the app in Applications with the new one
(Mac), or replace the AppImage file and make it executable again (Linux).

## Install on macOS (unsigned .dmg)

1. Open the `.dmg` and drag the app into **Applications**. (In this build the
   app file still reads `Delu Pad.app`; the app itself is Delupad.) The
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

## What this beta does not do yet

- **No sync.** Settings → General (Sync section) shows both sync rows (git sync and
  Delu Sync) greyed out with a “Coming soon” tag. Nothing is uploaded, there is
  no account, and this build cannot start a sync round even if an older build
  left sync switched on in your settings. Your notes stay in the folder on
  this device.
- **Delu uses mock readings by default.** The beta build ships with no AI
  provider connected and carries no API keys. If you pick a real provider in
  Settings → Delu and add your own key or sign in, the paragraphs Delu reads
  (and, for earlier-note search, up to five matched passages from earlier
  notes) go to that provider. That is the only way note text leaves this
  device, and only when you set it up.
- **No telemetry and no update check.** The other network fetches happen only
  when you turn them on or click: the earlier-note search model (about
  30 MB, downloaded once from huggingface.co, then used on this device) and
  web images in notes (off by default; clicking one loads it).
  **Settings → General → Network and privacy → Every network path** lists
  each path in full.
- Windows, Android and web are not part of this beta package.

## Things to try

- Write and edit notes; quit and reopen the app; your words are plain Markdown
  (`.md`) files in your notes folder.
- Make folders, move notes, search, and open the graph.
- Change appearance settings and read the in-app guide (**Learn**).
- Keep notes open while you make a small edit to the same file in another
  editor, then come back to Delupad.

## Reporting a bug

Send your report to the person who sent you this build, or file it on the
[issue tracker](https://github.com/zyizmoi/delu-pad/issues) if you have access.
Please include:

- the **build stamp** from Settings → About;
- Mac or Linux, `arm64` or `x86_64`, and the OS version;
- the steps you took, what happened, and what you expected instead;
- a screenshot for anything visual;
- whether the app quit completely, or only part of it misbehaved.

Attach a note file only if you are comfortable sharing it — redact anything
personal first. Beta builds carry no API keys, so there is nothing to leak
from the app itself, but your note text is yours.
