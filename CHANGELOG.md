# Changelog

What changed in Delupad for the people who write in it, newest first. The git history has every change to the code. The form of a section is written down in [changes/README.md](changes/README.md).

## 0.2.0-beta.5 - 2026-12-21

Saving a note as a Markdown file works on the Mac. **The Android app was removed from this release on 22 December 2026:** it wrote what you typed, including AI keys, to the phone's system log. [What to do if you installed it](https://github.com/zyizmoi/delupad/releases/tag/v0.2.0-beta.5).

### Improved

- **Download a note with its pictures.** Choose **All content** and you get one zip that holds both.

### Fixed

- **Mac: Download as Markdown works.** It said "Export failed" and saved nothing.
- **The file you download is your note as you wrote it.** Line breaks and bullets stay, and no heading is added.
- **Pasting Markdown adds no empty paragraphs.**

## 0.2.0-beta.4 - 2026-12-21

Importing a note keeps your text as you wrote it, and typing a space no longer closes Delupad.

### Fixed

- **Typing a space no longer closes Delupad.** It happened after a non-breaking or full-width space, which text pasted from web pages often has.
- **Importing keeps your text as you wrote it.** Bullets, spacing and the properties at the top stay, and a .txt file becomes a Markdown note.
- **The delu new command makes a Markdown note.** From the command line or a script it used to make an older Delupad page.

### Technical

- **Downloads no longer name the folders they were built in.** Release files held those folder names.

## 0.2.0-beta.3 - 2026-12-18

Delu asks plainer questions, and suggests links between your notes unless you turn that off.

### New

- **Delu suggests links between notes unless you turn it off.** The passages it compares go to your AI service. Nothing is added until you confirm. Turn it off in Settings › Connections and graph.

### Improved

- **Delu asks plainer questions.** One question on each card, in everyday words. It helps you answer someone who disagrees.
- **Delu reads short paragraphs too.** It reads each paragraph you finish, however short.
- **See what Delu is doing.** The top bar shows how many comments a note has, and whether Delu is reading.
- **Comments stay with a note you rename or move.** For this, Delupad adds one delu-id line at the top of a note that has comments.
- **Saving leaves the rest of your note as it was.** If another app changes a note just as Delupad saves it, that change is kept.
- **Getting started is shorter.** It is five screens, and only the last one needs an AI service.

### Fixed

- **Quit works the first time.** The first ⌘Q saves and quits.

## 0.2.0-beta.2 - 2026-12-15

Delu reads a paragraph as soon as you finish it, and a key you paste is checked right away.

### New

- **Remove Delupad's data.** A row in Settings › About removes settings, saved keys and downloads. Your note folders always stay.
- **A first run opens a short tour note.** Later, **Open the tutorial** in Settings › About adds it to your notes.

### Improved

- **Delu reads when you finish a paragraph.** Press Enter, use the arrow keys or click away, and the read starts at once.
- **A pasted key is checked right away.** The field says whether it works, or what is wrong with it.
- **Delu's cards stay when you edit their passage.** The card turns grey and says the text changed. Put the words back and it returns.
- **Delu asks once before your text is sent.** If you choose **Not now**, it does not ask again when you save another key.
- **A saved key is never shown in full again.** Settings shows a short hint, with **Replace** and **Remove**.
- **Splitting or joining paragraphs no longer starts a read.** No words change, so nothing is sent to your AI service.

## 0.2.0-beta.1 - 2026-12-13

The first beta for testers: a welcome tour, Today and Inbox in the sidebar, and one place to connect Delu AI.

### New

- **Getting started shows you around.** A short tour on first open, which also asks where your notes live.
- **Today and Inbox are in the sidebar.** Today has the notes you touched today, and Inbox has the ones in no folder.
- **Connect Delu AI in one place.** In Settings › Delu AI, sign in or add your own key.
- **Link notes more easily.** A short tutorial note lets you try it.
- **Appearance shows a preview of each choice.** You see a look before you pick it.
- **Install on a Mac with one command.** It checks the download before it installs.

### Improved

- **Saving is safer.** A closed tab or a hiccup is less likely to lose words from a note or its history.

## 0.1.0 - 2026-12-04

The first build of Delupad. It was not published.
