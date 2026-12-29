# Changelog

What changed in Delupad for the people who write in it, newest first. The git history has every change to the code. The form of a section is written down in [changes/README.md](changes/README.md).

## 0.4.0 - 2026-12-30

Delu Sync, now in beta, keeps your notes the same on Mac, Linux and Android, encrypted, through your own server. You can also use your own Google or OpenRouter key. Every version before 1.0.0 is a beta, so the number no longer says it.

### New

- **Delu Sync, in beta.** Keep notes the same across devices, encrypted, via your own Cloudflare account or server. Keep a backup. With no Linux keyring, sync lasts until you quit. <!-- only: mac linux android -->
- **Use your own Google or OpenRouter key.** Both are now in Settings › Delu AI. OpenRouter has many models, some of them free; the list says which may keep your text. <!-- only: mac linux windows android -->
- **Android: your notes can be files in Documents.** A new install asks where they live. There they stay if you remove Delupad, and it says when a change has not reached the folder. <!-- only: android -->

### Improved

- **An added folder opens at once.** Its page takes the place of a note from another folder, which is saved first.
- **Check me tells you when it has nothing to ask.** The top bar says "nothing new" until you change the note. Before, the words were gone after a few seconds.

### Fixed

- **Older text put back in an open note is no longer written over.** If another app or git restored what you last saved while the note was open, Delupad could save its newer view on top of it.
- **Android: a letter typed right after a link closes is no longer lost.** Fast typing, or an attached keyboard, could drop it as the ]] turned into a link. <!-- only: android -->
- **An open note you move to another main folder keeps its connections.** Before, Connections could say nothing was there, and the sidebar still named the old folder.
- **The Graph draws a line between notes in two main folders.** A note elsewhere that a note here links to, or that links here, is a dot, its card and panel name its folder, and opening it takes you there.
- **In a narrow window you can drag notes and folders again.** Open the sidebar and drag a row onto a folder with a mouse or trackpad. The sidebar stays open so you see where it went.
- **Closing an old version shows the note as it is now.** A change made by another app while you were looking at History did not show until you touched the page.
- **A note keeps the day it was made.** A note brought by git sync or by another tool that fills the folder could show the day it arrived as the day it was made, on every computer.
- **A comment from a model on your computer stands only beside words it really quoted.** One that quotes words your note does not have is no longer shown.
- **A card on a folder's page says when its note goes on.** A list that went on after the card's last line ended with no sign of it. It now ends in "…".
- **Folders keep one order the first time you open a library.** Folders with pinned notes that have the same time on disk could stand in a chance order. They now stand by name.
- **A screen reader keeps your note while Connections is open.** In a narrow window it used to lose the note until you clicked in it or closed Connections.
- **On a phone on its side, Connections cuts no line in half.** The last line of the note you opened it from is shown whole, or not until you scroll to it.
- **What's new names only what your device has.** The phone and the browser listed features of computers, such as AI on your own computer. <!-- only: android web -->

### Technical

- **Delupad no longer stops for a moment when you pause typing in a long note with comments.** Dropping words in a very long note stutters much less, too.

Android is experimental. Its .apk is on the release page beside the Mac and Linux files, and the tester guide says how to install it.

## 0.3.0-beta.1 - 2026-12-26

On Mac and Linux, Delu can now use AI on your own computer. You can also see which words connect two notes and share a note with a link, and moving, renaming and saving notes is much safer.

### New

- **Use AI on your own computer.** On Mac or Linux, run Ollama, LM Studio, llama.cpp or others and choose On this computer in Settings › Delu AI. Text goes to that app. No tensions between notes yet. <!-- only: mac linux windows -->
- **See which words connect two notes.** Hold a note's card, or choose Connections in its … menu. Its notes open beside it, with lines from words to words and a way to show them in the Graph.
- **Drag notes and folders into folders.** It works on a folder's page, and in the sidebar when it stands beside the note. Ticked cards move together, and Undo takes a move back.
- **Share a note with a link.** Anyone with it can read the note and your later changes until you stop it. You need your own server. [How to set one up](https://github.com/zyizmoi/delupad/blob/main/docs/sync-server.md#read-only-share-links) <!-- only: mac linux windows android -->
- **See what changed after an update.** A small card in the sidebar opens these notes, and they stay in Settings › About.
- **Screen readers read your notes.** VoiceOver follows the cursor and your typing, names buttons and menus, and says when you move into a list, table or picture. <!-- only: mac linux windows android -->
- **Whole words in Chinese and Japanese.** A double-click takes the whole word, and dragged text drops between words. The word list makes the app about 2 MB larger.

### Improved

- **Cards on a folder's page show your words.** A note's card has its first lines, first picture and how many of Delu's comments are open. A folder's card says how many notes it holds.
- **New note leaves no empty files behind.** The file is made at your first letter. A note without a title shows its first words in lists and search.
- **Undo is still there when you come back to a note.** The last five notes keep it until you close the window. It also takes back Restore this version.

### Fixed

- **Notes with the same name no longer write over each other.** In different folders, what you open, type, delete or share is now the note you picked.
- **Moving or renaming a note keeps every word.** Edits from other apps stay, no file is replaced, and a cut-off move finishes at the next start. A half-typed title renames nothing.
- **Moving a note keeps its links and pictures.** Links to it still open, and its comments and History go with it. Only the addresses change in notes that link to it.
- **Saving no longer loses a picture in a table cell.** Typing in one cell leaves the others as written, and a two-line formula no longer breaks the table.
- **Pictures and files stay in their note's library.** They could be saved in another one, and Unused assets could offer to remove a picture that was still in use.
- **Deleting, cutting and pasting keep your words.** A delete no longer strips the rest of a paragraph, pasting into a title loses no lines, and copied dates and file names come along.
- **Changes from other apps no longer overwrite or jumble yours.** Your cursor stays with its words and Undo keeps working.
- **Backspace no longer deletes both versions of a paragraph.** Where Delupad keeps two, they show as one block, and you can keep the first, the second or both.
- **Android: what you type is no longer logged.** The beta 5 app wrote it, AI keys too, to the phone's log, and Enter could split a word. Replace any AI key you typed in it. <!-- only: android -->
- **Saving leaves the rest of your note alone.** Line breaks, blank lines, spaces and empty bullets stay. Some list edits still restyle the list.
- **Links, formulas and footnotes survive a save.** Stray text like "^abc" no longer appears, and web addresses with Chinese letters stay whole.
- **Full-width marks such as ＃ and ＞ stay as you typed them.** Old notes that used them for headings, lists, quotes, tables, bold or links now show plain text there.
- **Trash and Undo do what they say.** A deleted note is always in Trash, with the time it went. Undoing a move puts the note back under its old name.
- **PDFs and printouts leave out what you cropped.** The hidden part and a photo's location stayed in the file. The app's log no longer holds your note and folder names. <!-- only: mac windows -->
- **Delu tells you when something is wrong.** It says when your AI service refuses a key, and Check me says why it cannot read a note.

Android is experimental. Its .apk is on the release page beside the Mac and Linux files, and the tester guide says how to install it.

## 0.2.0-beta.5 - 2026-12-21

Saving a note as a Markdown file works on the Mac. **The Android app was removed from this release on 22 December 2026:** it wrote what you typed, including AI keys, to the phone's system log. [What to do if you installed it](https://github.com/zyizmoi/delupad/releases/tag/v0.2.0-beta.5).

### Improved

- **Download a note with its pictures.** Choose **All content** and you get one zip that holds both.

### Fixed

- **Mac: Download as Markdown works.** It said "Export failed" and saved nothing. <!-- only: mac -->
- **The file you download is your note as you wrote it.** Line breaks and bullets stay, and no heading is added.
- **Pasting Markdown adds no empty paragraphs.**

## 0.2.0-beta.4 - 2026-12-21

Importing a note keeps your text as you wrote it, and typing a space no longer closes Delupad.

### Fixed

- **Typing a space no longer closes Delupad.** It happened after a non-breaking or full-width space, which text pasted from web pages often has.
- **Importing keeps your text as you wrote it.** Bullets, spacing and the properties at the top stay, and a .txt file becomes a Markdown note.
- **The delu new command makes a Markdown note.** From the command line or a script it used to make an older Delupad page. <!-- only: mac linux windows -->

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

- **Quit works the first time.** The first ⌘Q saves and quits. <!-- only: mac -->

## 0.2.0-beta.2 - 2026-12-15

Delu reads a paragraph as soon as you finish it, and a key you paste is checked right away.

### New

- **Remove Delupad's data.** A row in Settings › About removes settings, saved keys and downloads. Your note folders always stay. <!-- only: mac linux windows -->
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
