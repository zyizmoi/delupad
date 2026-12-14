# Changelog

All notable changes to Delupad are documented in this file, newest first.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Owner pre-releases (`0.2.0-beta.1` and so on) get a section each, cut by
`just owner-release` (docs/development/versioning.md).

## [0.2.0-beta.1] - 2026-12-13

*First closed-beta build for testers. Thank you for trying Delupad. Your build
stamp (in Settings → About) should read `0.2.0-beta.1` followed by the build
time. Please include it in every bug report.*

### What's new

- **Getting started**, a short welcome tour the first time you open the app:
  screens for writing your first note, for the Graph, and for connecting Delu
  AI, with smoother movement between screens. Getting started asks where your
  notes live; the suggested folder is `Documents/Delupad/notes`.
- **Today and Inbox in the sidebar.** Today collects the notes you touched
  today; Inbox collects loose notes that are not filed in a folder yet.
- **Delu AI settings.** Settings → Delu AI gathers the ways to connect an AI
  provider in one place, including signing in and adding your own key.
- **English-first.** The app opens in English, with wording that follows your
  system language where translations exist.
- **Safer saves.** Fixes that protect your edits, your note History, and sync
  backups, so a closed tab or a hiccup is less likely to lose words.
- **New open-source icons.** The interface icons are now an open-source set
  (Lucide), replacing the previous licensed set.
- **One-line install on the Mac.** Testers can install or update with a single
  command (below) that checks the download before installing it.
- **New in empty folders.** Start a note straight from an empty folder.
- **Command panel trigger.** A handy trigger opens the command panel.
- **Connections settings.** Manage connections in Settings, with a screen to
  search for and download what you need.
- **Back to note.** Leave a side view and return to your note in one step.
- **Appearance previews.** See appearance choices before you pick them.
- **Linking and a tutorial note.** Link notes to each other more easily, and
  find a short tutorial note to try it with.
- **Neater segmented controls.** Segmented settings now sit evenly inset in
  their tracks.

### How to install (Mac)

Quit Delupad if it is open, then run this in Terminal:

```sh
curl -fsSL --proto =https --tlsv1.2 https://beta.example.com/install.sh | sh
```

It downloads the current beta for your Mac's chip, checks the download against
the published SHA256SUMS file, refuses to run while Delupad is open, and puts
Delupad in your Applications folder. It installs nothing if any check fails.

Prefer a file you can keep? Download the `.dmg` from the same host, drag
Delupad into Applications, and open it once. This build is signed for
testers but not notarized by Apple, so on that first manual open macOS may
refuse and ask you to allow it in System Settings → Privacy & Security →
Open Anyway. That step is expected for this beta; the one-line install above
does not need it. Full steps, including Linux, are in the tester guide
(`docs/beta/tester-guide.md`, also hosted next to the download).

### What is not in this beta

- **No sync yet.** The sync switches in Settings are shown greyed out with a
  "Coming soon" note, and nothing can start a sync round. Your notes stay in
  their folder on this device.
- **No in-app updater.** To update, quit Delupad and run the one-line install
  again, or replace the app with the new download.
- **Delu reads only once you connect an AI service; no sample readings.**
  Connect a provider in Settings → Delu AI (your own key or sign-in) and
  Delu works from there; this beta carries no API keys. The passages it
  reads go to that provider; that is the only way note text leaves this
  device, and only when you set it up.
- **No telemetry and no update checks.** The app never phones home in the
  background.
- **Mac and Linux only.** Windows, Android and web builds are not part of this
  beta package.

## [0.1.0] - 2026-12-04

*Foundation: the first tagged build of Delupad. Internal; not published.*

### Added

- Desktop and web app for opening a folder of Markdown notes, with byte-faithful saves.
- Wikilinks and backlinks.
- Highlights and margin notes stored in sidecar logs that survive edits and re-anchor.
- Folder sync with three-way merge and conflict callouts, and built-in git sync on desktop.
- The Delu reader on the mock model, with its gates, budgets and caps; no live AI calls.
- The evals harness and baseline checks in CI, and the baseline budget numbers recorded
  for this release.
