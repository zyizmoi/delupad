# Changelog

All notable changes to Delupad are documented in this file, newest first.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Owner pre-releases (`0.2.0-beta.1` and so on) get a section each, cut by
`just owner-release` (docs/development/versioning.md).

## [Unreleased]

### Added

- **A screen reader reads your notes.** VoiceOver, TalkBack and the others now get the title
  and each paragraph, heading, list item, to-do, quote, callout and code block, in order,
  and can tick a to-do, open or fold a section and put the caret in a block, and the page
  scrolls along as you read. Table cells are called by their column, links and buttons can be pressed,
  and pictures, formulas, files and page lists are read. Highlights, comments and Delu's notes are
  buttons after their paragraph, and plain text in Settings, dialogs and side panels is read too.
  VoiceOver and TalkBack can jump from heading to heading. An open menu is read as a menu, and
  dialogs by their names.
- **Every control says its name.** A screen reader now hears the keys of the phone's keyboard
  bar, the rows of the + menu and the search boxes. A menu is called after the button that opened
  it, a submenu row says it opens a submenu, a menu row's shortcut is told, and **More** and
  **New** beside a note or folder say which one.
- **Delu Sync has a way out when it stops for good** (sync is still off in the builds
  given out). Where the server holds a change or key that none of your devices made,
  **Start over…** beside Sync now makes a new synced copy from this device's notes.
  It says first what is deleted and what stays, deletes nothing until you have kept the
  new recovery key, and the other devices are offered **Add this device again**.

### Changed

- **Menu rows are taller under a finger.** On phones and tablets every menu's rows are
  44 px, not 32, and a long menu stops above the on-screen keyboard and scrolls. With a
  mouse they are as before.
- **Small buttons are easier to hit on a touch screen.** A folder's arrow and a note's "…"
  in the sidebar, Getting started's buttons, the search chips, the shortcut keys and the find
  tabs answer a finger 44 px around them; Today, Inbox, Move and export rows are taller. A
  button's colours stand four to a row.
- **Large text fits.** With the system's text size turned up, bars and menus now measure
  their words at the size they are drawn, so titles stay whole and what does not fit moves
  into a menu. On a narrow phone the Graph's table heads and empty line are no longer cut, and
  its welcome card stands under the banner, not over it. Its filters scroll on a small phone,
  and in Shortcuts command names and the search box keep their words whole; keys and the search
  box that drop to a line of their own start under the name. The "Warm / Black" choice in
  Appearance and the selection bar's two link kinds stay on the screen.
- **Narrow phones fit better.** The "+" and grip beside a line stay on the screen, as one
  button under a finger; the emoji picker and the selection bar stay above the keyboard and
  inside the screen. Comment icons no longer sit on the find box, and Today and Inbox lose the
  stray shadow down their left edge.

- **Removing a device from Delu Sync gives the others a fresh start** (sync is still
  off in the builds given out). The device you remove it from sends one new list of your
  library, and nothing the removed device sends afterwards is taken. What you changed or
  deleted while offline still arrives. Only after a restored or dishonest server can a
  note show both versions, appear twice or come back after you deleted it; nothing is
  deleted, and the sync card says so once. Removing a device asks you to update Delupad first if another device runs a
  newer version.
- **Delu Sync knows which device made each change** (sync is still off in the builds
  given out), and syncing stops on a change that no device signed. A new device catches
  up on a long history far sooner, also on a slow connection. A library synced by a
  build from source has to be set up again, and the server updated with the app.

- **Copy as Markdown gives the title and the text.** The title is a heading at the top, and
  the note's properties are left behind. A copied selection is still only the selection.
- A note that fits on screen opens at its top.
- **The sidebar's notes are one Tab stop.** Tab used to stop at every row's + and …,
  and never at a note or a folder. Now it lands once, on the open note; arrows move,
  Right and Left open and close a folder, a letter jumps, Return opens, and Shift+F10
  opens the row's menu. In a narrow window, Return on a note also closes the sidebar.
- **Tab reaches the rows above the notes.** The library's name, Today, Inbox, Pinned and
  Graph are Tab stops now.
- **Tensions says its order in plain words.** "Most recent first" looked like a menu
  and did nothing.

### Fixed

- **Link and + on the phone keyboard type nothing of their own.** They wrote "@" or "/" into
  your note, which stayed if you closed the list without choosing. Tap outside the link list,
  press Esc or hide the keyboard and the note is as it was. An "@" or "/" you type yourself stays.
- **Linking chosen words no longer leaves your search behind.** What you typed to find the
  note stayed in the text after you picked it.
- **Headings underlined with `===` or `---` show as headings.** A Markdown title written that
  way used to show as two paragraphs with the marks in sight. The file keeps them until you
  edit that heading.
- **A Markdown file opened from outside your library says where it is.** The bottom bar showed
  your library's folder, and the bar at the top the library's name.
- **No stray line down a narrow window.** Where the sidebar does not sit beside the note,
  pointing at its old edge drew a line there, and dragging it changed the sidebar's width.
- The "/" menu stays open when a phone keyboard rewrites the word you typed in it (a capital,
  a correction), so Return takes the first row instead of leaving "/Todo" in the note.
- The hide-keyboard key in search on a phone works; it did nothing.
- **A choice in Connections is saved while the list is still filling.** Passages near the
  paragraph could arrive as you pressed and push the open menu away, so the press opened another
  note's card and the choice was lost. What you have open now stays open and in place; what
  arrives is listed when you are done.
- **A fading scrollbar no longer redraws the window many times over.** Each moving thumb
  asked for a new redraw at every paint; it now waits for one, which saves processor time
  and power while you scroll.
- **Nothing runs off the screen in a few more places.** The dialog that removes Delupad's
  data, the publish password's Save, find and replace on a phone, long folder paths and the
  sample question in Getting started, and stacked choices in Settings on a tablet at large
  text. A long title in search, and a font's sample, now end in "…", and "Quick note" no
  longer breaks inside a word on a narrow phone.

- **A half-typed title no longer renames the file.** The file is renamed once, when you are done
  with the title: press Enter, tap the text, open another note or leave the app. An empty title
  leaves the name as it was, and so does an empty name typed in the sidebar.
- **Deleting a note shows the next one without the cursor in it**, so the next key you press
  cannot change a note you did not choose.
- **A note renamed outside Delupad while it is open keeps its new name.**
- **Dragging in a long note stays fast, however far you go.** Each step of a held paragraph
  got slower the further it was from where it started, and a long note could take hundreds
  of megabytes while you held it.
- **A paragraph you drag past no longer flashes black.** Only what you hold is in full ink;
  the rest of the page stays as it was.
- **A Toggle folds.** It was a callout that stayed open. Tap or click its arrow to fold and
  open it; the file holds `> [!note]-` as before, and Find, links and comments open it.
- **Phone screens.** "Link to a website" fits the screen and stays above the keyboard, the
  emoji picker fits narrow screens, and the bottom bar's Delu button never cuts a word.
- **Swiping a comment card works on phones.** Right is Fair point, left is Dismiss.
- A check that finds nothing no longer pops up "Nothing to add".
- Android no longer says "Paused on battery" while the phone is charging.

- **On a phone, the app fits the screen again after you turn it.** Leaving Delupad in
  landscape and coming back upright drew it in the top half of the screen, over black.
- **On a phone, a tap right after a flick counts.** At the top or end of a page, a tap a
  second or two after a flick did nothing. Flicks on Android now travel and stop like those
  in the system's own apps.
- On a touch screen, a tap that stops a moving page no longer also presses what is under it.
- **A diagram block fits on a phone.** Its toolbar ran off the right edge. On a narrow
  block, Wrap lines and Show or Hide diagram are now icons.
- **Devices added at about the same time all stay in the list** (Delu Sync is still off
  in the builds given out). One could drop out of it. Removing another device then meant
  removing that one too, and if the one that dropped out did the removing, syncing could
  stop for good on a third device.
- **Dragged paragraphs stay under the pointer.** Several paragraphs now go between
  paragraphs, never inside one, so none is cut in two, and the same pointer place gives
  the same result however you got there. Held near the top of a scrolled note they stay
  on screen, and they are still there when you drop them. To split a paragraph, press Return.
  Over a table, code block, diagram or picture they go just above or below it, and no copy
  of them floats over the page.
- **Words no longer pile up while the page scrolls under a drag.** Paragraphs coming into
  view beside the held text could be drawn on top of themselves for a moment.
- **A table's header stays put without a gap under it** while the note scrolls, and its
  first column has as much room for words as the others.
- **On a phone, a tap brings the keyboard back.** After Back had hidden it, a tap on the
  blank page under the text did nothing, and neither did a tap on a diagram. Both bring it
  back now. A tap that opens a comment, or a note from reading mode, no longer brings the
  keyboard up over what it opened. Tap commented words once to read the comment and again
  to write in them.
- The source builds for Windows again. No Windows version is given out, and this one has not
  been run on Windows.
- **Restore this version can be undone**, with Undo on its message or with Cmd+Z (Ctrl+Z).
- The buttons over an earlier version are no longer hidden under Version history.
- Pasting a whole copied note into a new note gives its title and text, with no `#` in
  the title.
- **In the web version, Markdown export and saving a picture or file now download it.**
- **Dragging a selection next to its own place changes nothing.** Holding words from
  several paragraphs just beside where they were could cut a paragraph in two and stay
  stuck like that. Now the note moves only when the words would change order, and the
  pointer back where you pressed puts everything back.
- Wide and Full width now widen the page in a window too narrow for them beside the
  comments: the comments fold to marks in the margin and open under their paragraph.
- In a narrower window the space beside the text gives way before the text does.
- Web: when the first of two tabs on a library closes, the second takes over and
  shows what the first one saved. It used to stay read-only and say it had unsaved
  edits.
- Web: the second tab says it is read-only and no longer lets you make, rename, move
  or delete a note, or reply to a comment, which it could never save.
- **The Graph and Tensions no longer say Delu reads your notes before it may.** Sorting
  your notes for links happens on your device and now says "Indexing your notes on this
  device". An empty Tensions page, the Graph's first card, the status line and Settings
  only promise what Delu will really do: nothing before you say yes, or with AI off.
- **Tab no longer skips Check me.** It and the other buttons it passed by (the folder name,
  the status words, the permission line's ×, Back, the phone's bars and comment buttons)
  can now be reached and pressed from the keyboard.
- In a narrow window, Tab stays inside the open sidebar instead of walking the page
  behind it.
- New note shows its ring when you reach it with Tab.
- Building the Mac app yourself with `scripts/mac-app.sh` no longer ends by
  removing the finished app because it named folders of your computer.
- Shift+click at the end of a wrapped line leaves the caret on that line.
- Clicking a passage with a sync conflict no longer selects everything from the old caret to it.
- After typing, deleting or undoing, the Up and Down keys start from where the caret is, not from an older column.
- After a long press selects a word on a touch screen, the Up and Down keys move from that word.
- Closing find no longer leaves selected table cells highlighted over the match.
- **Page Up and Page Down work in a note.** On a Mac they scroll and leave the caret where
  it is, and with Option they move it a page; elsewhere they move it a page. Shift selects.
  In Vim mode, Ctrl+F and Ctrl+B move a page, so off the Mac use / to find.
- **Android: emoji show.** On Android 13 and later they were empty space, and country
  flags did not show.
- **A phone on its side: you see what you type.** While the on-screen keyboard is up,
  the title bar hides; it comes back when the keyboard closes.

### Added

- **Screen readers have names to read.** TalkBack on Android had nothing to read in
  Delupad. Buttons, switches, tabs, menus, sheets and the Undo message now have names,
  on the desktop too. A note's own words are not read yet; TalkBack says so. With
  Android's "Time to take action" setting on, the Undo message stays that much longer.

- **Read-only share links, server side.** A sync server built with
  `crates/delu-sync-server/scripts/build.sh` can keep them. The app cannot make
  links yet.
- **Share a note by a read-only link.** With your own server (a sync server built
  with `crates/delu-sync-server/scripts/build.sh`), **Share link…** in a note's
  menu makes a link anyone can read. The link shows your later edits and lasts
  until you stop it, or for 1, 7 or 30 days. Settings › Sharing keeps the server
  and lists your links. A link that could not be stopped yet says so, and what
  to do. Not in the web app yet.
- **Choose what goes with a shared note.** The Share link panel has three boxes,
  **Comments**, **Properties** and **Linked notes**, each off until you tick it,
  with what it covers listed under it. A note you link later is not sent until
  you say so, and unticking a box takes it back from readers.

- **Whole words in Chinese and Japanese.** A double-click or a long press takes the
  whole word instead of one character, and dragging on takes whole words. Option or
  Ctrl with the arrows, deleting a word and Vim's word keys stop at the same places.
  The word list makes the app about 2 MB larger.

- **A model on your own computer.** Settings → Delu AI and Getting started offer
  Ollama, LM Studio, llama.cpp and other apps running on this computer (Mac and
  Linux). No key is needed, and Delupad looks for them only after you choose that
  row. Models that Ollama runs online are not offered and never sent to.
- **A Delu Sync server you can run yourself.** One program and one folder, which
  keeps every library over a restart. [How to run it](docs/sync-server.md).
- **Removing a device changes the key.** In Delu Sync (not yet switched on in
  released builds), everything saved after a removal uses a new key that the
  removed device never gets. A device that cannot be given the new key is
  named before you press and removed with it, and can be added again. An
  app used with a sync server that is older than it says to update the
  server.
- **You see when syncing has stopped.** "Not syncing" appears in the status bar, or
  as a strip on a phone, when Delu Sync waits for you: a removed device, a full
  server, an older copy of the server and so on. Press it for the reason and what
  to do in Settings. It goes away once syncing works again.

### Fixed

- A duplicated note is a note of its own: it no longer shows the Delu comments of
  the note it was copied from.
- **Linux: the window resizes.** Where Delupad draws its own window frame (GNOME,
  and X11), drag any edge or corner. The window now has rounded corners and a
  shadow there; a tiled side, and a maximised or full-screen window, stay flat.
- A double-click on the Delu mark no longer maximises or zooms the window after
  opening Settings.
- **Dragged paragraphs show where they will land.** While you hold several
  paragraphs, or parts of them, the note shows them in their new place, as letting
  go leaves it. Words dropped into a folded section open it, and a moved word stays
  selected.
- **Duplicating a code block's last line selects the copy,** and ⌘D with a second
  caret inside the word no longer deletes twice.
- Every button on the Graph can be reached with Tab, in the order you see them, and
  pressed with Return or Space. The arrow keys move between Links and Table, and
  between the side card's depths. Loose notes and the Table's rows are one Tab stop
  each. The sidebar button, Back, Forward and Close can be reached on every screen.
- Where the window is narrow, the Graph's scope button cuts a long folder or tag name
  with "…", and the status line no longer pushes "Show all" off the screen.
- With some line types switched off in the Graph, the counts in Connections match
  what is listed.
- Shared tags in Connections stay on one line each.
- ⌘⇧C is Copy as Markdown only. It no longer also opens Connections, which you open
  with its button or from the command palette.
- A formula typed right against a number, a letter, a date or another formula is
  still a formula when the note is opened again. The file keeps an empty
  `<span></span>` between them, which other Markdown apps show as nothing.
- A `$$` formula closed right after its last line no longer loses that line.
- A formula with a `$` of its own, inline code that runs over a line break, and
  a web address right before a `[[link]]` or a space that ends a line read back
  as you typed them.
- Editing the line under one that ends in a backslash no longer joins the two.
- **Dragged text moves once.** A drag across paragraphs could leave an indented
  paragraph behind and add a second copy of it; moving a selection with ⌘⌥↑ or
  ⌘⌥↓ could copy what a folded item hides. A drag that moves nothing now changes
  nothing, no empty column or new empty line is left, and Korean words keep the
  space between them. A selection that takes in a table or a folded item does not
  move. A paragraph dragged whole keeps its block link and alignment, and words
  dropped into a folded section open it.
- **A fold goes with its item, once.** Cut, or paste over a selection, that takes
  a folded item whole now takes its hidden lines with it: they used to come back
  twice. A table nested under an item is no longer copied a second time.
- A line break in front of a block id (`^abc` at the end of a line) is no longer
  lost when the note is saved, and nor is a tab there.
- A comment whose quoted words run across a Shift+Return break no longer reads
  Detached against the saved note.
- When the synced copy was deleted from another device, Delupad no longer keeps
  retrying with "The server refused (vault_deleting)". It says what happened, and
  keeps saying so after a restart until you turn Delu Sync on again or off.
- Connections: every connection now sits under one heading and one filter chip,
  so the counts add up. Disagreements are Tensions; notes you linked or related
  yourself are Links; everything else is Similar. The Graph's Links, Similar and
  Tensions count the same way.
- Back from Tensions returns to the Graph as you left it.
- Phones: the Loose notes list fits the screen.
- A narrower Graph window keeps Links, Table and Find, and Close stays on screen.
  Where the bar has no room, Table shows as its icon and Tensions moves into the
  three-dot menu.
- Tab reaches the Connections panel, its cards' menus included, and Escape returns
  to the note.
- With no AI set up, Delu says so in the same words everywhere, and **Argue back**
  leads to Set up.
- Long quotes end with an ellipsis instead of running past the edge.
- The scope menu's "Edited in the last 30 days" is whole, the dot on the
  Connections button has a label, and a Tags filter with nothing to count is gone.
- Linux and Windows: the sidebar's search box keeps its "Ctrl+K" hint inside its
  border.
- **Formulas in a line of text sit level with the words around them** and are
  as large as those words: in headings, lists, quotes and table cells, and at a
  larger text size. A short formula no longer makes its line taller. Block
  formulas follow the text size setting too.
- Settings → Delu AI: a model on your computer that you haven't allowed yet now
  asks for permission and offers **Review**, instead of saying it already sends
  paragraphs.
- Settings → Delu AI: a model on your computer that you have allowed now offers
  **Take back permission**. The contradiction check says it is not available with
  such a model, instead of saying it has no key.
- On a phone, **What leaves this device** scrolls to the part it opens.
- Tab reaches the key field and buttons of an open provider card.
- The Delu button on an older note now highlights the line that explains it.
- **New child note** is only offered in search where it works.
- Undo after **New note** in a folder says "New note".
- Settings → General no longer has **Quick new (⌘N)**: every new note is Markdown,
  so it did nothing.
- Getting started → **Open** works in a library that has folders but no notes.
- A PDF or printout no longer holds the cut-away part of a cropped picture, a
  photo's location and camera details, or an SVG drawing that names files on your
  computer.
- The close button on the first Getting started screen is no longer hidden under
  the sample page.
- Linux without a keyring, and on the web: a key kept only until you quit is no
  longer shown as saved after a restart or a reload.
- Linux: a keyring that starts while Delupad is open is used, unless a key is
  already being kept until you quit.
- Linux: the title bar behaves like other apps': a double-click maximises and
  restores the window, a right-click opens the system's window menu, and a click
  no longer starts to move the window, only a drag does.
- Linux: the window buttons follow the system's button layout: which ones show,
  on which side and in what order (stock GNOME shows only close). Full screen
  shows none.
- Linux: the window's close button closes the window from Settings, the Graph
  and Trash too, instead of only going back.

### Changed

- Linux without a keyring: Delupad says a key is kept until you quit, where you
  enter it and on the provider's row, and no longer says such a key is saved. The
  installer notes a missing keyring, and the [install guide](docs/beta/tester-guide.md) says how to get one.

Delu Sync is still switched off in beta and web builds; the sync entries change
the builds where it is on.

- **Delu Sync asks before it sends deletions that would empty a library.** It now
  pauses whenever every synced file is gone from a folder, even a single note,
  and when more than half of them (at least 3) are gone. It says how many, and
  nothing is deleted anywhere until you answer. A renamed folder is not asked
  about.
- **A device that joins or recovers says what its first sync will do.** Before
  anything is changed it counts the notes that are also in the synced copy and
  how many differ. After "Not now", turning sync on shows the same sheet again.
- **Shift+Return is saved as a plain Markdown line break** (a backslash at the
  end of the line) instead of `<br>`, so other apps read it the same way. Lines
  that end in one open as one paragraph. Older files open as before, and their
  `<br>` stays. 0.2.0 beta 5 and older show the new break as a backslash at the
  end of a line.
- **Markdown you copy or download holds nothing other apps cannot use.** Empty
  paragraphs are blank lines, not `&nbsp;`. Text-only downloads and Copy as
  Markdown keep a picture's caption as words and leave out the link to it;
  Delupad says when it did. Pasting the copy back into Delupad brings the picture.
- **Front matter typed at the top of a note is kept as properties.** Type
  `---`, your `key: value` lines and `---`, with each key starting in a small
  letter (`title:`, not `Title:`); Undo takes it back.

### Fixed

- **Android: what you type is what lands.** After a correction, Enter could split
  the word just typed ("Recei" and "ve"). Delupad now answers the keyboard
  itself, and typed text no longer goes to the system log. It also asks the
  keyboard to learn nothing from a key field, and composing over two chosen
  paragraphs puts the word where the selection began.
- **The permission sheet takes only a deliberate press.** A second quick tap
  where the keyboard's Enter had been, or a held Enter, could turn Delu on. The
  sheet now closes the keyboard, and takes a press only once it has stood still
  for half a second.
- **Phone: one press on a key field opens the keyboard.** After the keyboard
  had been put away, the field took the cursor but no keyboard came up.
- **Android: swiping back from the screen's edge no longer slides the sidebar
  in.** Only what Back is about to close moves with your finger.
- **Check me always answers.** On a page Delu cannot read, it now says why in
  one line instead of doing nothing.
- A note opened while its folder was still loading could stay without Delu.
- **New note in a folder's menu gets Delu.** The folder's "…" menu (and a
  folder card's +) made a note in the old format, which Delu never reads. It
  makes a Markdown note now.
- On a phone, New note from a folder's menu closes the sidebar, so you see
  the new note.
- A note already in the old format says so, with a **Convert to Markdown**
  button in the note. Nothing changes until you press it.
- Child notes, copies and rescued text are Markdown too. An old-format note
  keeps its format only where Markdown would drop something of it.
- A new note named like a deleted or renamed one keeps Delu.
- One oddly named file no longer turns Delu off for the whole library.
- When a note cannot be created, the app says so, on a phone too.
- **Android and iOS: buttons keep clear of the bottom gesture bar.** The dock, the
  sidebar's foot, sheets, Getting started, the history panel and menus now stand
  above it, with three-button navigation too.
- **Phone on its side: the page keeps clear of the camera and the side button
  bar**, and search stays above the keyboard.
- **Phone: the keyboard no longer covers** the two answers on the "What Delu
  sends" sheet.
- **Android: dragging the history timeline no longer starts the back gesture.**
- **Android: the clock and navigation buttons stay readable** in the dark look
  after you change the navigation mode, or when Android rebuilds the screen.
- **Phone: the comment sheet reaches the bottom of the screen** instead of
  floating above the gesture bar.
- **Phone: the keyboard toolbar's + no longer eats the word you are typing.** It
  put a "/" in place of a word the keyboard was still finishing. Right after a
  word it left a "/" and showed no menu; it now always opens the block menu.
- **A new note takes the keyboard**, also after you have closed the keyboard or
  just left the guide.
- **Dragged text drops inside a Chinese or Japanese sentence.** It can go between
  any two words and beside punctuation, not only at spaces and line ends, and no
  space is added there or lost next to English or digits. In any language, a drop
  no longer lands inside a link or inline code. Dropping between two spaces no
  longer cuts a word in two or crashes.
- **Phone: dragging a selection up stops at the start of the text** instead of
  jumping to the end of the title.
- **Android: key fields keep every letter.** Fast typing or pasting into a hidden
  field lost about half of it. The keyboard's Enter now does what the button does.
- **Phone: the field you type in scrolls above the keyboard** in Settings.
- **A key the provider refuses says so**, on the status line and in Settings, and
  stays marked as refused after a restart instead of Connected.
- New note goes into the library picked in the sidebar, not the folder of the
  page still on screen from another library.
- Settings → General → Getting started → Open now shows the tour before you have
  any notes.
- Formulas show `<`, `>` and `&` again. They were left out, so `$a < b$` was
  drawn as "a b".
- Web: Cmd+V and Ctrl+V paste again, with formatting and pictures, in a note,
  a text field and the key field. So do Paste in the right-click menu and the
  key buttons in Settings, which may first ask the browser for the clipboard.
- Copy as Markdown no longer writes where the library sits on your device into
  the text. Copying a drawing (SVG) no longer puts its file's location in the
  formatted copy.
- Editing a line that ends in two spaces keeps that line break.
- A formula saved next to Chinese or Japanese text, or with spaces inside its
  dollar signs, opens as a formula again.
- The block menu opened on one of several selected blocks acts on all of them,
  also when you selected them by dragging over their text.
- A picture whose path has spaces, written in angle brackets, now shows.
- Pasting no longer turns ordinary text into a code block because of one word
  of code or a stray line of backticks.
- In a Markdown note, typing "1. " on a heading keeps the text instead of
  showing numbering the file cannot save.
- A backslash at the end of a line in a Markdown file is read as a line break,
  not shown, and stays in the file when you edit the line.
- A number or a comparison between dollar signs, such as `$2$` or `$0 < p < 2$`,
  is a formula when you type it, paste it or open a file. Amounts such as
  `$5 and $10`, `$.50 and $.75` or `$5-$10` stay as text.
- Pasting formatted text that holds a formula keeps its headings, lists, links
  and bold. Formulas drawn by web pages (KaTeX, MathJax 4) paste as formulas
  instead of being lost.
- **Delu Sync carries on after your server is restored from a backup.** A device
  that had seen newer changes stops before it sends anything and offers **Merge
  and sync**: nothing is deleted, and notes changed in two places keep both
  versions. A device the restored server does not know offers to be added again.
- **A sync server that will not take a change says so.** Full, busy or failing:
  your changes stay on the device and are sent later, and Delupad no longer says
  "Synced" while one is still waiting.
- Delu Sync: a synced folder that disappears while Delupad is open is an error,
  not an empty library.
- Sync: joining with a library already in the folder no longer mangles the file
  that describes it, which stopped every later save.

## [0.2.0-beta.5] - 2026-12-21

*This build replaces `0.2.0-beta.4` (its stamp in Settings → About should read `0.2.0-beta.5` followed by the build time; please include it in every bug report).*

### Fixed

- **Android: exporting a note works.** Export opens the phone's save screen and
  writes the file you choose. Before, nothing was saved.
- **Android: notes and pictures come in from the phone.** Import a file and
  Insert picture open the phone's file picker, and take several files at once.
  Your text is kept exactly as it was in the file.
- **Android: text follows the phone's font size setting.**
- Android no longer shows Open file and Import folder, which cannot work there.
- A provider's name in Settings no longer breaks in the middle of a word when
  text is large.
- **Mac: Download as › Markdown saves to Downloads and Desktop.** It used to show
  "Export failed. Please try again." and save nothing. The Mac lets Delupad write
  only the one file you pick in the save panel, and the export also made a
  working file next to it, which the Mac refused. Delupad now writes just the
  file you picked. Text only saves the note as a `.md`. All content on a note
  with pictures saves one `.zip` holding the note and its pictures, the same on
  every computer and phone, in place of a `<note>.assets` folder beside the file;
  a note without pictures is still a plain `.md`. Saving over a file that is
  already there (Replace) works too.
- **On a phone, Download as › Markdown › All content keeps the pictures.** A note
  with pictures is saved as one zip holding the note and its pictures; the file
  used to be the note alone, with picture addresses that led nowhere, and still
  said it was saved. Pictures kept beside a note (`<note>.assets/`) leave with
  it too, on every platform.
- **Pasting Markdown keeps its blocks.** Text copied with Copy as Markdown and
  pasted into a new note used to gain an empty paragraph between every two
  blocks (saved as `&nbsp;` lines). A blank line now only separates blocks, as
  when a file is opened.
- **Paste on a phone.** A long press on an empty line or in an empty note offers
  Paste when something is on the clipboard, and with text selected Paste sits
  between Copy and Copy all and replaces the selection. Android shows a notice
  whenever an app reads the clipboard, so Delupad only asks whether there is
  something and reads it when you tap Paste.
- **Settings at the largest phone text size: the Download switch fits.** In
  Settings › Connections and graph, the switch beside "Download (30 MB, once)"
  moved off the right edge. It now goes under the button when the two do not
  fit side by side.
- **Exporting a Markdown note keeps its text.** Download as › Markdown, Copy as
  Markdown and `delu export` give the note's own text, byte for byte: line
  breaks, bullet marks, numbering, spacing, line endings, byte order mark and
  front matter stay as they were, and no heading is added. With pictures and
  attachments only their addresses change. The `delu-id` line Delupad keeps in
  a note stays in the library. Older Delupad pages (`.xml`) still export with
  their title as a heading.
- **Settings fits the phone's largest text size.** Page titles and row titles
  wrap between words, a control moves under its text when there is no room, and
  the version on About breaks across lines instead of being cut off. The
  Shortcuts page is not offered on Android, "on your computer" says "on your
  phone" there, and Insert picture lists only pictures.

## [0.2.0-beta.4] - 2026-12-21

*This build replaces `0.2.0-beta.3` (its stamp in Settings → About should read `0.2.0-beta.4` followed by the build time; please include it in every bug report).*

### Fixed

- Typing a space after a non-breaking or full-width space no longer closes the
  app. Text pasted from web pages often has non-breaking spaces.
- **`delu new` makes a Markdown note.** A new note from the command line, a
  script or an agent is a `.md` file, as in the app. `delu new --kind doc`
  still makes an older Delupad page (`.xml`), which the app still opens.
- **Importing keeps your text as you wrote it.** A Markdown note imported in
  the app or with `delu import` keeps its bullet marks, numbering, spacing,
  line endings, byte order mark and front matter. Only the address of a picture
  copied beside the note changes. A `.txt` file imported in the app becomes a
  Markdown note too, with its text kept the same way.
- **`delu help` and the agent guide are true again.** They no longer name
  Homebrew, a Windows installer or a Settings page that is not there. On a Mac,
  Settings › General › Command line copies the install command.
- **No build-machine paths in the downloads.** Release files named the folder
  they were built in. Those paths are now removed, and every file is checked
  before it is published.

## [0.2.0-beta.3] - 2026-12-18

*Third beta build for testers. Thank you for trying Delupad. Your build
stamp (in Settings → About) should read `0.2.0-beta.3` followed by the build
time. Please include it in every bug report.*

### What's new

#### Delu and comments

- **Plainer questions.** Delu now asks one question per card, in shorter,
  everyday words, and speaks to you as "you". It takes your side: it helps you
  answer someone who disagrees.
- **Short paragraphs count.** Delu reads each paragraph you finish, however
  short it is.
- **See what Delu is doing.** The top bar shows how many comments a note has,
  with a short word such as will read, reading, nothing new or stopped.
- **Replies are not lost.** A half-typed reply is kept when you open another
  note, answer the permission question, restart, or use a second window. Stop
  ends a reply you are waiting for, and a late answer is not added.
- **Bring back a deleted comment.** If you delete one of your own comments,
  Undo brings it back for 8 seconds.
- **Comments stay with their note** when you rename or move it. For this,
  Delupad adds one `delu-id` line at the top of the note, only when the note
  gets its first comment or you answer, keep or dismiss one.
- **Lost comments are reachable by keyboard.** You can re-attach or delete a
  comment whose sentence has gone without using the mouse.
- **A model that is gone is named.** If your service no longer offers the
  model you chose, Delupad says so and tells you where to pick another.

#### Delu AI, Graph and Connections

- **Delu now suggests links between notes unless you turn it off.** After you
  connect an AI service and agree to sending, Delu compares pairs of notes
  about the same thing and suggests how they relate. Those passages go to your
  service and count toward your daily limit. Nothing is added to a note until
  you confirm. It needs the small search model, which is downloaded only when
  you ask. To stop it, turn off "Suggest how notes relate" in Settings →
  Connections and graph. If you had turned it off in an earlier beta, check it
  once: it stays off if Delu had already suggested relations between your notes,
  and can come back on if it had not.
- **A clearer Connections panel.** Filters for All, Tensions, Related and Links
  have counts that match what you see. Passages appear once, in short cards.
  Notes that cite the same source share one card. You can drag the panel wider
  or narrower.
- **A tidier Delu AI page.** It opens with the service and model Delu uses.
  Looking at another service changes nothing until you choose Use. The daily
  limit and privacy details are under More. The model menu lists every model
  your key can use and marks the free ones.
- **Keys show as dots** while you type or paste them. As before, a saved key is
  never shown in full again.

#### Writing and getting around

- **A shorter start.** Getting started is five screens: where your notes live,
  typing, linking notes, how it looks, and Delu last. Everything before the
  last screen works without an AI service.
- **New note is always close.** It is the first row of the sidebar, and it is on
  list pages and the Graph when the sidebar is closed.
- **Held keys behave.** Holding an arrow or Backspace repeats it. Holding a key
  on a button acts once. A key held in a dialog, on a button or in a comment
  does not spill into your note.
- **Undo after a paste or cut** takes back just the paste or cut.
- **Return at the end of a title** moves into the note without adding a blank
  line. Above a picture, table or divider it still adds one.
- **Quit works first time.** The first ⌘Q saves and quits.
- **Dragging selected text** with a mouse: press, hold a moment, then drag. A
  quick drag selects instead.
- **Small fixes.** The Links button stays in narrow windows, and the Graph no
  longer shows a button that did nothing.

#### Phone and touch

- **Copy all** on the selection bar copies the whole note.
- Dragging a selection handle to the edge of the screen scrolls the page.
- On Android, typed paragraphs no longer repeat when you press Enter, holding a
  word selects that word, and small buttons are easier to tap.

#### Your notes

- Saving leaves the parts of a note you did not touch exactly as they were.
- If another app changes a note just as Delupad saves it, the other change is
  kept.

#### Mac download

- The disk image opens with a designed window that shows where to drag
  Delupad.

### How to install (Mac and Linux)

Quit Delupad if it is open, then run the one-line installer from the tester guide
(`docs/beta/tester-guide.md`).

It downloads the current beta for your computer's chip from the latest release on GitHub
(https://github.com/zyizmoi/delupad/releases), checks the download against that
release's SHA256SUMS file, refuses to run while Delupad is open, and installs
it: on a Mac in your Applications folder, on Linux (x86_64 and aarch64) in your home
folder with an entry in your applications menu, no sudo. It installs nothing if any
check fails.

Prefer a file you can keep? Download the `.dmg` from the release page on GitHub, drag
Delupad into Applications, and open it once. This build is signed for
testers but not notarized by Apple, so on that first manual open macOS may
refuse and ask you to allow it in System Settings → Privacy & Security →
Open Anyway. That step is expected for this beta; the one-line install above
does not need it. Full steps, including Linux and Android, are in the tester
guide (`docs/beta/tester-guide.md`).

### What is not in this beta

- **No sync yet.** The sync switches in Settings are greyed out with a "Coming
  soon" note. Your notes stay in their folder on this device.
- **No voice notes.** The voice buttons and the Voice settings page are gone
  for now. Your system's own dictation still types into a note.
- **No in-app updater.** To update, quit Delupad and run the one-line install
  again, or replace the app with the new download.
- **Delu reads only once you connect an AI service; no sample readings.**
  Connect a provider in Settings → Delu AI (your own key or sign-in). This beta
  carries no API keys. Note text goes to that provider, and only when you set
  it up.
- **No telemetry and no update checks.** The app never phones home in the
  background.
- **No Windows, iOS or web build** in this package. Linux and Android builds
  are sent to you directly.

## [0.2.0-beta.2] - 2026-12-15

*Second beta build for testers. Thank you for trying Delupad. Your build
stamp (in Settings → About) should read `0.2.0-beta.2` followed by the build
time. Please include it in every bug report.*

### What's new

- **Saved keys sit under names you will recognise.** Delupad now keeps AI keys under "Delupad AI keys" and sync and git secrets under "Delupad sync and git" in your keychain; a key saved by beta.1 moves to the new name by itself the first time it is used, and nothing changes for you.
- **A shorter Getting started.** The Graph and download screens are now one
  step, and connecting an AI service is one step of its own. Pressing Back
  closes only the Getting started card and returns you to your note. The card
  fits small windows and scrolls, so every control stays reachable.
- **Your first run opens a tutorial note.** A beta first run puts one short
  note, "A short tour of the editor", in a new library and opens it. The sample
  demo library is no longer in beta builds; it stays in alpha and dev builds.
  "Open the tutorial" in the command panel and in Settings → About adds the
  tour to a library that already has notes. The tour needs no AI service
  connected.
- **Delu AI settings in a clear order.** The choices now read ChatGPT sign-in,
  OpenAI, Anthropic, OpenCode Zen, and OpenCode Go, one row each. When you paste
  a key, Delupad checks it straight away with a small model list call that sends
  nothing from your notes. The field then says Works with a model name, or names
  the problem: wrong key, wrong service, no network, or could not check, with a
  Try again button. The model you pick now runs every reader call, and each card
  names the model that answered it.
- **Saved keys stay unreadable.** Once a key is saved, Delupad never shows it in
  full again, and there is no reveal or copy button. Settings shows a short hint
  made from its known prefix and its last four characters, with Replace and
  Remove only.
- **ChatGPT sign-in is steadier.** Signing in with ChatGPT now follows the
  checks OpenAI asks open-source apps to make: the sign-in reply is verified,
  the session refreshes on its own safely, and signing out revokes it cleanly.
- **Consent asks once.** The sheet that asks before note text goes to a
  provider asks once per library. Choosing "Not now" is remembered: the sheet
  does not come back when you save another key or change provider. Review in
  Settings still opens it.
- **Remove Delupad's data.** Settings → About gains a "Remove Delupad's data"
  row. It lists what will go (settings, saved sign-ins and keys, and the
  downloaded search model) and lists your note folders, which always stay. The
  `.delu` folders beside your notes, with the Trash, Graph data, history and
  index inside them, go only if you tick the box. Delupad then quits. This row
  is on desktop builds only.
- **Reads fire when you finish a paragraph.** Leaving a paragraph, with Enter,
  the arrow keys or a click, starts the automatic read at once instead of
  waiting. With "Also check when I save" on, a manual save starts it too, and
  that setting now says manual saves: autosave never triggers a read. When
  reads are paused, the status line
  says why: no provider connected, on battery, low power, or the daily limit.
- **Splits and merges cost nothing.** Pressing Enter to split a paragraph, or
  Backspace to join two paragraphs, without changing any words no longer starts
  a read, so it makes no provider call. Editing words in either half still
  reads. Split "outside" into "out" and "side" with Enter, then press
  Backspace, and "outside" is back, caret where it was.
- **Edited quotes go Stale instead of vanishing.** Type inside a passage a Delu
  card points at and the card stays on screen, greyed with a dashed underline
  and a "text changed" label. Put the words back and the card reopens. A quote
  split across two paragraphs keeps its underline on both halves.
- **Cut-off answers get one more try.** If a Check me or argue back answer
  reaches the provider output limit before Delu finishes, Delupad tries once
  more with more room instead of dropping the answer. Both tries count toward
  your daily limit.
- **Acknowledgements in Settings → About.** A new row lists the open-source
  projects Delupad is built from.
- **A new home page.** The beta site now introduces Delupad with a short
  draft you can tap through: each underlined passage jumps to Delu's question
  about it, on desktop and on phones. The site counts anonymous link clicks
  only; the app itself sends nothing.
- **Small polish.** Search text in the command panel is easier to read,
  provider rows wrap on narrow windows instead of cutting text off, and spend
  figures round instead of truncating.

### How to install (Mac)

Quit Delupad if it is open, then run the one-line installer from the tester guide
(`docs/beta/tester-guide.md`).

It downloads the current beta for your Mac's chip from the latest release on GitHub
(https://github.com/zyizmoi/delupad/releases), checks the download against that
release's SHA256SUMS file, refuses to run while Delupad is open, and puts
Delupad in your Applications folder. It installs nothing if any check fails.

Prefer a file you can keep? Download the `.dmg` from the release page on GitHub, drag
Delupad into Applications, and open it once. This build is signed for
testers but not notarized by Apple, so on that first manual open macOS may
refuse and ask you to allow it in System Settings → Privacy & Security →
Open Anyway. That step is expected for this beta; the one-line install above
does not need it. Full steps, including Linux, are in the tester guide
(`docs/beta/tester-guide.md`).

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
- **Android and web are not part of this beta package.**

## [0.2.0-beta.1] - 2026-12-13

*First beta build for testers. Thank you for trying Delupad. Your build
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

Quit Delupad if it is open, then run the one-line installer from the tester guide
(`docs/beta/tester-guide.md`).

It downloads the current beta for your Mac's chip from the latest release on GitHub
(https://github.com/zyizmoi/delupad/releases), checks the download against that
release's SHA256SUMS file, refuses to run while Delupad is open, and puts
Delupad in your Applications folder. It installs nothing if any check fails.

Prefer a file you can keep? Download the `.dmg` from the release page on GitHub, drag
Delupad into Applications, and open it once. This build is signed for
testers but not notarized by Apple, so on that first manual open macOS may
refuse and ask you to allow it in System Settings → Privacy & Security →
Open Anyway. That step is expected for this beta; the one-line install above
does not need it. Full steps, including Linux, are in the tester guide
(`docs/beta/tester-guide.md`).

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
