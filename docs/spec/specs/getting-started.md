# Getting started: a first-run pop-up flow

Status: five screens built in code (owner, version 1, 15 Dec 2026):
screen 1 is the folder step (§11), screen 2 teaches typing,
screen 3 is the Graph with linking by hand first and the one-time
model download on the same screen
([`connections-settings.md`](connections-settings.md) §11), screen 4
is appearance (§4), and screen 5, Meet Delu, is the one AI screen
last: Delu's questions need your AI, everything before it does not
(reusing the Delu AI connect rows from
[`delu-ai-settings.md`](delu-ai-settings.md): ChatGPT, OpenAI,
Anthropic, OpenCode Zen and OpenCode Go, plus on-device rows where
they run). Picking a provider on screen 5 saves the credential
only: no consent answer is written in the flow, so consent is
still asked just in time at the first send. The joyride tour
(`docs/plans/joyride.md`, `apps/delu-pad/src/joyride.rs`) is removed:
neither file is in the tree. Mockup:
[`design/mockup-getting-started.html`](../../../design/mockup-getting-started.html).
§12 records the transition redesign (approved and built 13 Dec 2026):
one flight per step change, a morphing card height and a still footer.

Owner, 13 Dec 2026: scrap the joyride; a full pop-up "getting started" flow
like other apps; a brief tutorial plus selected appearance settings
(including fog) to customise; measured and controlled, not everything
stuffed in; let the UI do the talking.

## 1. The decision in one page

Five screens, one pop-up, under a minute. No account, no key and no
library choice stands between first launch and the first typed
word: screen 5 offers AI connection in place, but no note text is
sent until the consent sheet is accepted (§5.5); the only call the
flow can make is the shared key check (a model list, no note text).
Every pick applies at once through the same
preference writes Settings already uses, so skipping keeps what was
already picked. Screens 1–4 need no provider and work with nothing
connected: their pictures are fixed samples, and screen 3's
similar-notes switch is the one control that touches the existing
on-device download (§5.4). The flow says plainly where the line
falls: linking notes by hand and finding similar notes need no key;
Delu's questions about your writing need your AI (owner, 15 Dec 2026).

| # | Screen | Idea it teaches | Live preview |
|---|---|---|---|
| 1 | Where your notes live | Delupad is a writing app; notes are plain files in a folder you choose | A small folder with two or three notes as files, in the sidebar's style |
| 2 | Start typing | The page is blocks; `#` and `/` are the doors | Tappable `#` / `/` / `@ link to a note` chips change the sample page |
| 3 | Your notes, connected | Connect notes yourself by `@` or a shared tag; similar notes found on this device, no key | Press `@`, pick a note, and one line draws itself to it in the sample graph; a shared tag draws the second; one switch adds the similar lines |
| 4 | How it looks | Look, page, text size, fog — picked by eye | One sample page re-draws as each control moves |
| 5 | Meet Delu | Delu asks questions about your writing and never writes for you; this part needs your AI | The sample page with Check me and its question card, then the connect rows in place |

Page 0 is the intro (§13): no number, no Skip, no Back, one button,
**Begin**. Controls on every numbered screen (owner, 19 Dec 2026, §13): a
close affordance and one footer row, always the same four things 8 px
apart — the dots, **Skip** (ghost; it moves to the next screen, and on
screen 5, which has no next one, finishes the tour exactly as Start
writing does, through the same unsaved-key guard), **Back** (outline; on screen 1 it returns to the intro)
and one primary control — Continue on screens 1–4, then **Start
writing** on screen 5. No slot is ever reserved or hidden. Screen 5's primary
label is the exit the whole flow promises: a caret in the open
note. Leaving early is the close affordance's job, with Esc
alongside it: those two leave the whole flow from any screen and
write `getting_started_seen` (§5.2). System Back (and the
browser's Back off the card's layer entry) also leaves the flow
from any screen, but writes nothing (§5.2). Skip is one
shared handler on every layout (owner, beta.1 QA): it advances
everywhere it appears.

## 2. Research notes

### 2.1 What exists today

**The joyride** (`joyride.rs`, spec `docs/plans/joyride.md`): up to eight
anchored cards (first, editor, Check me, selection, Links, search, Graph
at 12+ notes, last) floating over live chrome, condition-built at start,
per-device `joyride_seen`, replay from the palette ("Take the tour") and
Settings › General. It is well built and it is the wrong shape for what the
owner asked: anchored hints over a working window, no customisation, and
the user reads eight cards before touching anything. This spec removes it
in the dev step (§9); its placement, focus-trap, consent-layering and
seen-state machinery are the starting point, not carried over as-is.

**Welcome content** stays. The seeded library's five notes (Welcome,
Meet Delu, Markdown basics, Your files, Network and privacy,
Shortcuts and tips) are the depth layer and remain importable from
Settings › About. The flow is the pointer layer over the already-open
start note; it repeats none of their text beyond the two facts a first
screen cannot show (§3). The consent sheet (`delu_consent.rs`) also stays:
it is asked just in time, before anything leaves the device. The
Meet Delu screen (screen 5) can save a sign-in or a key, but the
flow sends nothing and opens
no sheet: consent is still asked at the first send, whenever that
happens (§5.5).
**Every appearance setting that exists today** (Settings › Appearance,
`settings.rs::appearance_page`):

| Setting (Settings label) | Preference key | Values | Default |
|---|---|---|---|
| Appearance | `appearance` | System / Light / Dark | System (`""`) |
| Dark style | `dark_style` | Warm / Black | Warm (`""`) |
| Motion | `motion` | Off / Gentle / Playful | Playful (`""`) |
| Paper mode | `paper` | Off / Auto / On (Off / On on web) | Auto (`""`) |
| Titles travel | `title_travel` | switch | on (`""`) |
| Interface font | `ui_family` | system family picker | platform sans |
| Interface size | `ui_font` | Small / System font / Large | System (`""`) |
| Document font | `doc_family` | system family picker | follows theme |
| Dim other paragraphs (the paragraph fog, W3) | `paragraph_focus` | switch | on |
| Document theme | `theme` (+ `feishu` base flag) | bundled Craft / Delu / Notion / Obsidian, plus user themes | Delu (`feishu`) |
| Text size | `doc_size` | Small / Default / Large / Extra large / Custom pt | Default (`""`) |
| Outline | `hide_outline` | switch | shown |
| Theme CSS | — | edit / duplicate / restore / delete user copies | — |

Plus two neighbours often confused with appearance: page width
(Standard / Wide / Full, per note, in the document menu and palette —
`docmenu.rs::set_page_width`, stored per note, not a preference) and
typewriter mode (on by default, palette/menu only, no Settings row).
The fog itself: the paragraph being written stays at full ink, the
others take a paper veil (`editor/render.rs::item_fog`, capped at 40%
in `design/motion.rs`); Motion Off and OS reduced motion draw no fog.

### 2.2 What other apps do, and what was taken or refused

| Source | Borrowed | Rejected, and why |
|---|---|---|
| Apple HIG, "Onboarding" ([developer.apple.com](https://developer.apple.com/design/human-interface-guidelines/onboarding)) | Teach through interactivity, not slides; optional and skippable, findable later in Settings/Help; postpone nonessential customisation behind sane defaults; do not re-show after skip | Contextual tips *instead of* a flow — the owner asked for a pop-up flow. The principle survives as the second layer: the selection bar, the Graph card at 12 notes and the welcome notes teach in context after the flow |
| Material onboarding ([material.io](https://material.io/design/communication/onboarding.html)) | The Quickstart idea: land in the real UI fast, ask only what setup needs; few choices per screen | The Self-select questionnaire pattern — Delupad needs no answers to function (no account exists), so there is nothing to interrogate |
| iA Writer Quick Tour ([ia.net](https://ia.net/writer/how-to/quick-tour)) | Page first, chrome second: name the writing surface before anything else; calm, noise-free framing | Seven written parts and three minutes of reading before writing; a Preview pane Delupad does not have |
| Bear's self-paced onboarding ([Appcues summary](https://goodux.appcues.com/blog/bears-self-paced-onboarding)) | Visual theme choices offered early, at the user's own pace, picked by eye | Organisation lessons (tags, nesting) before the user has written a line |
| Linear onboarding ([annotated screens](https://gosu.team/ux-inspiration/linear-onboarding/)) | The palette key shown once, in place, through `shortcuts::hint` — never a hardcoded symbol | An eight-step workspace/team/invite flow; Delupad is solo and account-free |
| Craft's welcome ([craft.do/welcome](https://www.craft.do/welcome)) | A welcome the user can edit and delete — already shipped here as the welcome notes | Account creation and asking for identity before value |
| Notion / Obsidian first-run patterns | — | Use-case questionnaires (Notion) and vault-creation gates (Obsidian): the library path already exists on first launch and the flow must never stand in front of it |
| Things / Arc | Theme-as-personality picks, one tap to leave | Import/account steps; nothing to import on either platform here |

Net: Apple + Material set the shape (fast, optional, interactive,
defaults do the work); iA and Bear set the tone (page and type first);
the rest were refused for needing an account, a team, a library or a
questionnaire Delupad does not have.

## 3. The five screens

Copy budget, hard limits: title ≤ 6 words; at most two lines, each
≤ 15 words, only where a line carries a fact the preview cannot
show; ≤ 110 words of instructional copy in the whole flow (raised
from 65 to 85 for the Graph screen, owner decision 13 Dec 2026;
raised to 90 for the palette hint line on screen 2, empty-states
spec §6/§9, 14 Dec 2026; raised again to 110 for the Download
offer, owner decision 14 Dec 2026). Sample
text inside previews does not count, and stays under 30 words per
preview. Tone follows DESIGN.md §2: sentence case, plain, a little
dreamy, no exclamation marks, no full stop on titles or labels.
Copy goes through `tr()` like the rest of the app (owner decision
13 Dec 2026). Screen 2's `@ link to a note` chip (linking-discoverable, owner
decision 14 Dec 2026) is preview text like the other chip labels — it
adds no instructional words. The five-screen flow (owner, version 1,
15 Dec 2026) keeps the cap with room to spare:

| Screen | Title | Line | Why the line earns its place |
|---|---|---|---|
| 1 Where your notes live | Where your notes live | A writing app. Your notes are plain files in a folder you choose. | What Delupad is and where notes live — the one sentence a first-time user needs before the folder sample (§11.1) |
| 2 Start typing | Start typing | Type # for a heading, or / to add a list, a to-do and more. | The two invisible keystrokes; the preview shows the keys, the line says what they make |
| 3 Your notes, connected | Your notes, connected | Link notes yourself. No AI needed. Then, on its own short line: "See them all in the Graph" with the key hint (phone: "Tap Graph in your library."). | The fact the picture cannot show: hand links need no AI, and where the Graph lives (the key is rendered by `shortcuts::hint`, never hardcoded, §5.3). The switch's row is the screen's last control: its label says what it finds, its small line says the size, that it runs here and that it needs no key. |
| 4 How it looks | How it looks | Change any of these later in Settings. | Picking applies immediately and Settings remains the home — a plumbing fact the controls cannot state |
| 5 Meet Delu | Meet Delu | Delu asks questions about your writing. It never writes for you. Then: "This part needs your AI. Everything so far works without it." | Promise 3 (BRIEF §1) plus the honest boundary: the preview shows Check me and a question; it cannot show that they need your AI, or that everything before this screen works without it |

What each preview shows, and why no more words are needed:

1. **Where your notes live.** A small folder with two or three
   notes as files (`first-note.md` and so on), drawn in the app
   sidebar's own style: notes are plain files, shown, not said.
   Under the sample, one plain line shows where notes live
   ("Your notes will be saved in Documents/Delupad/notes" on a beta
   first run, "Your notes are saved in …" once a library exists)
   with two link-style buttons ("Choose another place…" and "Use a
   folder I already have…") — §11.1. It never gates Begin. One short
   sentence sits under the buttons.
2. **Start typing.** A live sample page. Three chips sit in the sample
   itself — `#`, `/` and `@ link to a note` — and pressing one re-draws
   the sample (a heading appears; the block menu opens a thumb's
   height; a note title lands in the sentence as a chip). (Phone copy
   keeps the same words.)
3. **Your notes, connected.** The Graph's own drawing, small, and
   playable: two notes first, with no line between them. Pressing
   `@` (a press or a tap — the same chip as screen 2) opens the
   picker; picking Rent control lands the link chip in the sentence
   and one clear line draws itself in the sample graph. A shared
   `#housing` tag on both notes draws the tag line, in the picture
   itself. No unnamed dots; no line the legend does not explain
   (§5.4). Idea words are a sample note's own, trimmed. Under the
   picture, last, the similar-notes switch's row (§5.4); its dotted
   lines appear only while it is on. Works without AI throughout —
   the sample makes no call and reads no library.
4. **How it looks.** §4.
5. **Meet Delu.** The sample page with the app's own Check me button
   (sans, as shipped) and its question card beside it: one dashed
   mark, on exactly the words the card asks about, Delu's question
   hanging under it with its card — kind label, one question, and
   the action chips as they ship (Fair point and Dismiss answer in
   the sample; Argue back is drawn as plain sample text).
   Tapping Fair point in the sample ticks and closes the card, still
   inside the sample. Typeface tells you who is speaking (DESIGN.md
   §1): the question is sans, your text serif, even here. Below the
   sample, the connect rows (§5.5).

There is no final "that's everything" screen. Screen 5's primary
control, **Start writing**, is the ending.

## 4. The appearance screen

One screen, four groups, one sample page that re-draws live. Browsing
is free order: any control can move any number of times; every move
writes its preference at once through the existing Settings handlers
(`set_pref` paths in `settings.rs`), so the app behind the pop-up and
the preview agree, and Skip keeps whatever was picked.

| Group | Control | Writes | Preselected |
|---|---|---|---|
| Look | Segmented System / Light / Dark, each with a thumb pairing a light page against a dark one | `appearance` | the stored value (System on first run) |
| Page | Four bundled-theme thumbs — Delu, Craft, Notion, Obsidian — each a miniature page in that theme's type and measure | `theme` (+ the `feishu` base flag, via the picker handler) | the stored theme (Delu on first run) |
| Text size | Segmented Small / Default / Large | `doc_size` (`"small"` / `""` / `"large"`) | the stored value (Default on first run) |
| Dim other paragraphs | The Settings switch, same label, same component | `paragraph_focus` | the stored value (on on first run) |

The sample page under the controls is the page being written: three or
four serif paragraphs, the middle one at full ink. Text size grows or
shrinks all of them by the theme ratio (`themes::doc_len`); the fog
control veils the others at the shipped alpha and crossfades once
(160 ms token) on toggle, then holds still — the fog is a state, not
an animation loop. Motion Off or OS reduced motion: the switch still
writes the preference exactly as Settings does, and the preview shows
no veil, matching the editor (§6).

Deliberately left in Settings, with the reason each stays out:

| Left out | Why it stays out |
|---|---|
| Interface font family, document font family, favourites and recents | System font lists are long and personal-search shaped; the Page thumbs already settle how the page feels |
| Interface size | Chrome size for sidebar and menus; invisible on a first note, felt in Settings |
| Text size Extra large and the Custom pt stepper | Precision controls; three presets cover a first choice by eye |
| Dark style Warm / Black | Only meaningful once Dark is picked — a conditional second choice inside a first choice. Settings names the OLED saving where it belongs |
| Paper mode | A whole different mode (black on white, still caret, page turns), with battery behaviour of its own; Auto already protects the user without asking |
| Motion level and Titles travel | Felt, not seen in a still; the OS reduced-motion setting outranks both anyway. A first-run user cannot judge spring levels |
| Outline switch | Chrome furniture; the outline explains itself when headings exist |
| Page width (Standard / Wide / Full) | Per-note, not a preference, and meaningless on a six-line welcome note; the document menu owns it. The theme thumbs already carry each theme's own measure |
| User themes, Theme CSS edit/duplicate/delete | The picker in Settings holds the full catalogue; the flow offers the four bundled pages only, which also bounds the lazy full-catalogue load (`themes::load(all)`) to first Settings visit, as today |
| Typewriter mode | On by default and invisible until a long note scrolls; palette and document menu own it |

Tutorial material cut the same way, from the joyride deck and the
welcome notes: the selection/highlight gesture (folded into the
Meet Delu sample on screen 5 — one dashed underline, Delu's mark, on
the words its card asks about —
and taught again by the selection bar itself in context); search, the palette and the
Graph's deeper views — the typed-relation catalogue, Tensions and
Proposed, paths (screen 3 now shows the Graph itself, notes, ideas
and links, from a sample library, so an empty or single-note
library is no obstacle; the Graph onboarding card at 12+ notes
remains the in-context second layer); the slash-menu catalogue and
Markdown table (screen 2 shows the two doors; Markdown basics note
holds the rest); the shortcuts list (key caps in situ, Shortcuts
and tips note); Your files and Network and privacy beyond one file
chip (the welcome notes and the just-in-time consent sheet own
both); voice, sync, import and the reader schedule (each has a
just-in-time moment of its own).
Provider and key setup has its own step now (the Meet Delu screen,
screen 5, owner decision 13 Dec 2026) and stays optional: none of it is needed to
write the first line.

## 5. Behaviour

One code path and one state machine on every platform; layout and
control height adapt (§5.3). New code in `apps/delu-pad/src/getting_started.rs`,
mirroring the consent sheet's shape: pure per-window state (step index,
closed/open), one renderer.

### 5.1 When it shows

- First launch only, per device: when `getting_started_seen` is false,
  the first frame after a library opens showing a note, no higher
  layer open, and the consent sheet not open in that window. Waiting
  is event-driven inside renders the app already does — no timer, no
  poll. If no note is open (folder page, Graph, Settings), it starts
  when a note first opens while still unseen. The demo seed opens the
  start note, so the demo path needs no special case.
- One per window, like the consent sheet. The auto-offer fires once
  per window: a Back close spends it without marking the device
  seen (§5.2), so the card never reopens itself in that window.
  Finishing in one window marks the device seen; another window
  already showing the flow keeps showing it until closed.
- It is a pop-up over the app: a centred card on a flat scrim token
  (desktop, medium layouts) or a bottom sheet (Compact). It opens no
  panel, drawer, sheet or note, sends no note text, and writes
  nothing except the preferences in §4 and §7 and any credential
saved on screen 5 (§5.5). Screen 3 writes nothing except its own
switch (§5.4).
- **It never blocks writing.** There is no required step: Skip
  advances to the next screen from any screen that has one, and the close
  affordance, Esc and Back leave the flow from any screen
  (§5.2), landing in the
  editor with the caret where it was. No account, key, provider or
  folder choice stands between first launch and the first typed
  word — screen 5's sign-in and key entry are optional credential
  saves in place, never a gate (§5.5). What the flow demos lives in
  its own sample page; it never edits, selects in or borrows the
  user's note (the joyride's temporary-selection machinery is not
  carried over).

### 5.2 Skip, finish, resume, reopen

- **Finish** (Start writing on the last screen) and **close** (the
  close affordance or Esc, from any screen) both write
  `getting_started_seen = true` at the moment of the press.
  Already-made appearance picks stay made (§4), and a credential
  saved on screen 5 stays saved (§5.5). Back (system Back, the
  app's Back, the browser's Back off the card's layer entry) closes
  the flow from any screen but writes   nothing, and spends that window's auto-offer (§5.1): a history step while loading or
  restoring a route can never consume the first run, and the next
  launch offers the flow again (beta.2 QA 1). The auto-offered
  first-run card carries the same browser layer entry as a card
  opened from Settings, at every width: the browser's Back off
  that entry closes only the card, keeps the note's route and
  leaves history clean (it never steps the note's own entry;
  beta.2 recheck). Closing by Start writing,
  Esc or × removes the layer entry the same way, by the
  app stepping back off it; Forward onto the leftover entry does
  nothing, a reload with the card up adopts the entry already on
  top instead of pushing another, and repeated opens reuse the
  one entry. Nothing else writes
  it: Skip on screens 1–4, a Back close, a crash and a window
  close mid-flow all leave it false.
- **Not resumable.** A mid-flow quit restarts at screen 1 next launch.
  Seven screens are cheaper than resume state, and a restarted flow
  preselects the current stored preferences and connection state, so
  nothing picked is lost or mis-shown.
- **Reopen** later, starting at screen 2 (Start typing — the folder
  screen is first-run only, the library already exists) with current
  preferences preselected, so the eyebrow counts only the screens
  shown (owner, 15 Dec 2026: never a stale "2 of 6"; on reopen the
  four shown screens read "1 of 4", three when Meet Delu is
  skipped): the palette command **Getting started**
  (no key caps; a command with no binding shows none, the existing
  palette rule) and a **Getting started** row in Settings › General,
  replacing the joyride's "Take the tour" row and command. Reopening
  never clears `getting_started_seen`; closing a reopened flow by any
  route simply closes it.
  With a provider already connected, reopen still walks every shown
  screen including Meet Delu (screen 5): there is no connected-skip.
  The last screen draws its sample and the Connected line in place
  of the rows (§5.5). Anyone who closed
  the flow halfway in an older build resumes or restarts at the
  first shown screen on reopen — no stored mid-flow step survives,
  so nobody can land on a wrong screen.
- **Existing installs** do not get the flow again (owner, combined6
  try): a preferences file from before the tour existed (a stamped
  `seen_version`, no `getting_started_seen` key) is stamped seen on
  load, so updating never re-offers the first run; a current file
  carrying the key keeps its value (false included: quit mid-tour
  re-offers next launch). The mark lives in the per-device app
  preferences, not the library: the same library opened under
  fresh app data offers the flow once, until it is finished or
  skipped there. `joyride_seen` still changes nothing — its field
  is deleted with the tour, so the stored value is simply unread
  (§10 item 4, test 2).

### 5.3 Phone and desktop

Width classes and input mode follow design-notes §11.1 as implemented
(Compact under 600, medium to 1000, docked above); the flow reads the
same layout the shell already resolved, adding no threshold.

| | Desktop / docked | Medium | Compact (phone) |
|---|---|---|---|
| Form | Centred card, ≤ 720 px wide, pop shadow, radius 10–14 | Centred card, ≤ 640 px | Bottom sheet, top radius 22, max 92% of viewport height |
| Screen 4 layout | Controls left, sample page right | Sample on top, controls below | Sample on top, controls below, sheet scrolls |
| Screen 5 layout | Sample and question card side by side, then the connect rows in two columns; the picked row's control opens full width under the rows | Same at 44 px field and buttons | Sample stacks; rows one column at 48 px; the sheet scrolls and the field keeps the caret visible |
| Screen 3 layout | Canvas centred under the lines, the switch row under it | Same | Canvas scales to the sheet; secondary labels dropped, discs and lines remain; sheet scrolls and stays usable at 390×667 as well as 390×844 |
| Controls | 28 px pointer height | 44 px touch rows | 48 px hit rows |
| Key hints | Palette key via `shortcuts::hint` where shown | Same | None shown; tap wording (§3) |
| Back | Esc closes (skip semantics) | Esc | System Back closes, same semantics |

The whole card, footer included, fits a window 800 px high at
1440 wide (owner, 15 Dec 2026): no provider is open at first, the
middle scrolls in smaller windows and the buttons stay in view —
the same on a 390×844 phone, where Skip (when present) and
Continue/Start writing are always visible.
Screens 1–3 previews centre under the title at every width; only
screen 4 uses the two-column arrangement, and only where it fits.
Screen 3 (Graph) and screen 5 (Meet Delu) are one column at every width.

### 5.4 The Graph and similar-notes screen (screen 3)

Between Start typing and How it looks (full order in §1). Owner decision,
14 Dec 2026: the old flow's Graph screen and Download screen are one
screen; owner, version 1 (15 Dec 2026): linking by hand comes first on
it, before the AI screen, because none of it needs a model. This screen
shows the whole library drawn — notes, the ideas inside them, the links
between them — and teaches the two hand doors first: type `@` (or `[[`)
and pick a note, or give two notes the same tag; the Graph and the
Connections list draw both, with nothing connected
([`linking-discoverable.md`](linking-discoverable.md)). Only last does it
offer the similar-notes switch that finds notes about the same thing on
this device ([`connections-settings.md`](connections-settings.md) §11):
a one-time 30 MB download, then it works on this device with no key.
Teaching all of it before connecting keeps any implied dependency out
of the picture. Idea labels are made deterministically from the note's
own text with no model call
([`graph-idea-nodes.md`](../../plans/graph-idea-nodes.md) §1.2, §2.1,
§2.3); relation checks (notes that agree or disagree) are Delu's work
and stay behind the AI screen and the consent gate — there is no hand
way to mark agreement, and the screen promises none.

- **What it shows.** Title and lines (§3), then the sample sentence
  with its `@` chip, then the canvas. The canvas is a fixed sample in
  the Graph's shipped
  drawing — the same sample words and arrangement as
  `design/mockup-graph-idea-nodes.html`, so the preview cannot
  drift into a new style: two notes first, with no line between
  them, one note ringed by its ideas. Sample only: no layout engine
  runs,
  the user's library is not read, and there is no network, AI call
  or consent step on this screen.
- **Linking by hand, in the picture.** Pressing `@` in the sample
  sentence (a press, a tap, or the keyboard — the same chip as
  screen 2) opens the same picker the editor opens; picking Rent
  control lands the link chip in the sentence and one clear line
  draws itself to that note in the canvas. Before `@` is pressed
  there is no line to Rent control. A shared `#housing` tag sits on
  both notes in the picture and joins them with the tag line style —
  shown in the drawing, never as a row of words under it. No disc
  is unnamed, and no line appears that the legend under the canvas
  does not explain.
- **Drawing.** Design-notes §12 and `graph-idea-nodes.md` §6.3,
  unchanged: the parent note is the pear "note you are in" disc,
  idea discs sit on the ring in reading order (paper fill, ink-3
  stroke; the selected idea pear with its ring), idea labels are
  serif because they are the writer's words, note labels sans
  because they are the app's names, at the app's small UI text size
  or larger. No line joins a note to its
  own ideas — the ring says it. Other notes are plain ink-3 discs.
  Edges use shipped line styles only (solid for a hand link, dotted
  for a shared tag in the sample; dotted again for similar notes
  when the switch is on). No plum tension line and no
  proposed dash appear here: one screen teaches one thing, and
  tensions and proposals are Graph depth taught in context (§4).
- **Own words.** Every idea label is a trimmed slice of the sample
  note's own first words, exactly as the Graph makes them
  (`graph-idea-nodes.md` §2.3): stripping formatting never adds a
  word, and no API returns replacement text for a note. Serif
  tells you whose words they are (DESIGN.md §1): the writer's.
  The line under the title says the fact the picture cannot show:
  you link notes yourself and no AI is needed.
- **The door, in words.** No sidebar strip is drawn under the
  picture (owner decision, 13 Dec 2026). The short second line
  carries it: "See them all in the Graph" with the key hint
  (`shortcuts::hint`, never hardcoded) on desktop and medium, and
  tap wording to the library's Graph button on Compact. The canvas
  itself is not focusable (§6); the `@` chip and the switch are
  the screen's controls, and the preview never borrows the user's
  note or library (§5.1).
- **The switch, last.** One row below the picture: a switch labelled
  "Find notes about the same thing", with one small line under it.
  Off: the picture shows the hand links only, and the line reads
  "30 MB, once. Runs on this device. No key needed." Turning it on
  starts the same pinned fetch as Settings
  (progress inline in that line, the picture's same-thing lines
  fading in as it lands); Continue keeps working while it
  downloads, and leaving does not cancel it. On, with the model
  already on the device (e.g. after a reinstall): the switch is on
  and the line reads "On this device. No key needed." Failure
  offers Try again in place. Turning it off is "not now": there is
  no Not now button, and leaving the screen writes no preference.
- **The picture follows the switch.** Off draws the hand links
  only. On adds one dotted Similar line (parent note to Rent
  control); while the download
  lands, their opacity is its percent. The legend under the picture
  names only the lines that are on screen: "linked by hand" once the
  `@` pick is made, "shared tag" while the tag line is drawn, and
  "similar notes" only while the switch is on.
- **Gating.** Settings › Connections and graph stays the place to
  change the switch later: it reads and writes the same
  `meaning_search` preference and calls the same download path
  (`sync_set_meaning_search`), so the two never disagree.
- **Writes only the switch.** No preference, no credential and no
  seen change by itself: Continue and Skip simply advance (§5.2),
  and entering or leaving the screen makes no AI call (tests 3,
  17). The switch writes the existing `meaning_search` key through
  the Settings path (§7). Skipping the Meet Delu screen later
  never skips this one — a connected provider on reopen still
  passes through screen 3 (§5.2).

### 5.5 The Meet Delu screen (screen 5)

Last, after How it looks (full order in §1). Owner, version 1
(15 Dec 2026): the one AI screen comes last, after everything that
works without AI has been shown, and it says so in its second line.
The sample (Check me, the question card) stays on this screen — it
is Delu asking, which is exactly what needs your AI — with the
smallest honest sign beside it: the line under the title, never a
pill squeezing the title. Words on screen say "your AI" or "sign
in or paste a key", never only "API key": signing in with ChatGPT
needs no key, and neither does a model running on this computer.

- **What it shows.** Title "Meet Delu", the two §3 lines, then the
  sample, then the same
  connect choices as Settings › Delu AI
  ([`delu-ai-settings.md`](delu-ai-settings.md) §4): one row per
  choice that can run here. On desktop the rows sit in two columns,
  as on the Delu AI page, so the whole card fits an 800 px high
  window (§5.3); an opened row takes the full width below them.
  (19 Dec 2026, §13: once the key is in use, its row opens onto the
  Settings sentence and model picker.) Tapping a row views it and opens its
  connection control in place — "Continue with ChatGPT", or the
  key field with Paste — reusing the Settings controls, not
  copies. Viewing never changes the active provider: only a
  connected row (key saved, signed in, or a local server found
  with a model) becomes active when chosen, and a local server
  found with a model while its row is viewed becomes active
  with the shown model at once — only when nothing connected
  is in use (first run); with a connected provider in use,
  looking never switches underneath it, and choosing the
  found row is the deliberate switch. The thick frame and filled
  tile mark the viewed row on both pages (DESIGN.md
  "Selected"); the active provider is known by its state word
  (Connected, Found). No cadence or caps here (the model picker
  appears once a provider is connected, §13), and no Test key
  button: saving a key runs the shared automatic check in place
  (Settings › Delu AI, same path), so there is nothing left for a
  button to do. Row state text follows the Settings rule: a state
  shows only when there is one (Checking, Works, Connected); the
  empty states stay silent, the subtitle already says as much.
  With a provider already connected when the screen arrives, the rows
  give way to one line naming it ("Connected: OpenAI"): no rows, no
  detail. Connecting on this screen keeps the rows (§13).
- **No note text is sent.** Picking saves the credential through the
  same paths Settings uses (key to the keychain, sign-in tokens
  likewise) and the SIWC first-use confirmation may appear
  (`delu-ai-settings.md` §4.1). The one call the flow can make is
  that check — the provider's model list with the saved key, no
  note text and no tokens — and a sign-in's browser trip is
  authentication, not a reader call. The flow opens no consent
  sheet of its own accord and writes no consent answer except the
  person's: since 19 Dec 2026 a key added here shows the consent
  sheet right away (§13), and the first send of writing is still
  gated just in time, whenever it happens, and the user's own press
  starts every one of these. Agreeing in the sheet starts no read
  either: automatic reads wait while the flow is open (`Hold::Flow`,
  one gate in `reader_evaluate`) and start once it closes.
- **Skip.** Skip here finishes like Start writing (there is no next
  screen), through the same unsaved-key guard below: only the close
  affordance, Esc and the scrim end the tour without it. Connecting is
  never required to finish.
  If a key was typed into the open field but not saved when Start
  writing is pressed, the flow stays and says so ("A key you typed
  is not saved yet. Save it, or clear the field, to finish.")
  instead of throwing the typed text away; clearing the field or
  saving it lets Start writing finish. Back
  returns to screen 4 (How it looks). Esc and the close affordance
  leave the whole flow (§5.2) — the typed-but-unsaved key is
  discarded only on those leaving routes, never by Start writing.
- **Platform variance is the Settings rule, not a second one.** Rows
  that cannot run here are absent: ChatGPT on web, both OpenCode
  rows on web until their CORS support is verified. The OpenCode
  Zen and Go key fields work everywhere they can run; alpha builds
  arrive with OpenCode Go already connected (built-in key, no
  field, `delu-ai-settings.md` §4.3). On web the screen shows
  OpenAI and Anthropic, never ChatGPT or an OpenCode row.
- **The local row searches from here too.** Showing the chosen
  On this computer row starts the one shared discovery the
  Settings page opens (one search, one state): the tour never
  sits on "Looking…" without a search running, and the search
  always ends — found, or not found with Try again in the detail
  — within its short timeouts. A server that starts while the
  screen is open is found by that same Try again; Try again and
  the model choice are tab stops after the tile (Enter and
  Space work them, and focus returns to the tile when Try again
  drops out while a search runs). Opening the page again and
  re-choosing the row ask once more (one short request, no
  polling; the old state stays on the tile until the answer —
  a server found earlier may have stopped since). While the
  bare detail is empty (searching, or one model found) its
  guidance height stays reserved under the tile, so settling
  never moves the rows above: a later model choice only grows
  below the tile. A found local server's row
  comes first in the tour list — decided once when the page
  opens, so a search ending later (or Try again finding it)
  changes only the row's state, never the order under the
  pointer or focus, until the next opening. In low windows (height 800 or
  less, not phone) the sample above the rows shrinks — tighter
  lines, smaller card text, less room around the demo — so at
  900x700 every row fits or nearly fits, and what still
  overflows is reachable by wheel and Tab under the shared
  sticky scrollbar and the head/foot hairlines. The state is
  said once, on the tile: below it stands only what the tile
  cannot show — the model choice when more than one model
  answered, or the try-again guidance when nothing usable did;
  one found model or a search still looking leaves the space
  below the tile empty, with no heading repeated.
- **The pinned head ends in a rule only when content slides
  under it** (§12.2 chrome, like the footer): the title keeps
  its own bottom room, a hairline shows under the head only
  while the body is scrolled under it and over the footer only
  while more body is below the fold, at phone and 900x700
  widths as at desktop.
- **Reopen.** Starting at screen 2 (§5.2), the flow passes through
  this screen with the current connection preselected. There is no
  connected-skip: with a provider already connected the screen
  still shows, drawing its sample and the Connected line in place
  of the rows. The same holds on a first run that already has a
  connection (a library opened with a key saved).
  The flow never removes a saved key or sign-in; disconnecting stays in
  Settings › Delu AI.

## 6. Motion, accessibility, cost

- **Motion.** Arrival is the one `--dur-long` (400 ms) fade with a
  small translate, the first-run token DESIGN.md §9 already blesses;
  leaving is the 120 ms exit fade. Step changes are the §12 flight:
  the outgoing screen leaves under the incoming one over `--dur-exit`
  while the incoming settles in over `--dur-medium` in total (starting
  40 ms later, `--shift-m` of travel along the direction of travel;
  Gentle: opacity only on `--dur-short`), the card or sheet height
  morphs between the two screens' measured heights, and the footer
  (dots crossfading, Skip, Back, primary: all four present) does not move.
  Reduced motion (OS override, Motion Off, Paper mode
  stillness) draws every state instantly and requests no frame.
  Nothing loops, pulses or blinks; the samples hold still at rest.
  On screen 3 (Graph) the idea discs settle once, on the screen's
  first entry in an opening at Playful only (§12.2: a Back return
  paints them settled) — the §9 Graph settle in miniature — each disc
  springs into its ring place (≤ 520 ms, `--spring-pop`, staggered
  45 ms, travel ≤ 8 px), edges fading in beside them on the
  240 ms token. At Off, Gentle and OS reduced motion, and in Paper
  mode, the preview is drawn settled on the first frame and
  requests no frame, matching the Graph itself (DESIGN.md §9: the
  Graph appears settled at Off and Gentle).
  On screen 5 (Meet Delu), a picked row's detail swaps on the 120 ms leaving
  fade, opacity only, and a waiting sign-in changes the button's
  label and nothing else: there is no spinner to loop. Fog obeys its
  shipped rule: no veil under Motion Off or reduced motion, in the
  preview exactly as in the editor.
- **Keyboard.** The card holds focus in a `focus::Scope` (the consent
  pattern): Tab order is close, Back, primary — and, on screen 5,
  the connect rows and their open control, and on screen 4 the
  segmented groups, the Page thumbs and switch, each in reading order — with focus
  landing on the primary control at open, so Enter advances unaided
  (on screen 5, Enter on a row picks it and opens its control; Enter
  on Continue advances). Screen 3's canvas has no stop of its own:
  it is an unfocusable picture; the `@` chip in its sample sentence is
  a stop (press or tap opens the picker, arrows move in it, Enter
  picks, and the picked link stays drawn for the rest of the
  opening); the
  switch under it is one stop, and
  Enter on Continue advances past it. Esc closes; arrow keys work inside the
  segmented controls and the connect list through the existing
  components: the window-root interceptor yields arrows and Enter
  to a focused control, and a text field owns all its keys (§5.2
  implementation). Keyboard-only completion is a tested path (§8); a
  pointer is never required and hover is never the only way in.
- **Screen readers.** Native builds expose what `crate::design`
  controls already expose; the flow adds labels, not surfaces: the
  card is labelled by its screen title, each group by its Settings
  name (Look's segments read System / Light / Dark; the fog switch
  reads "Dim other paragraphs", its Settings name). Sample pages are
  decorative and unfocusable — a screen reader hears the step, the
  controls and the choices, not the sample essay. Screen 3's canvas
  is a decorative picture the same way: a reader hears the title,
  the two lines and the Continue control, and that is the whole
  screen. The web build is one canvas and the reader sees nothing
  of the flow there, exactly as it sees nothing of the editor
  (BRIEF §3.3); the keyboard path is its equivalent and is tested as
  such. Step changes announce through the focused control's label; no
  announcement strings are invented.
- **Power and memory (CONSTITUTION Articles 1–2).** No timer, poll,
  subscription or wake-up of its own; state is one small struct per
  window, read during renders already happening. Previews reuse the
  Settings sample-page rendering and theme styles rather than a
  second renderer; the Graph preview reuses the shipped Graph
  drawing tokens and disc/line styles with fixed sample positions
  (no layout engine, no library read). The four bundled themes load
  lazily on first reaching screen 4, as the Settings picker already
  does, and user themes are not enumerated. No asset, font or icon
  beyond what ships
  today (`delu-mark` and Lucide icons already in the tree). Idle cost
  after dismiss is exactly the dismissed cost: nothing drawn, nothing
  requested. No AI call, no network, no token spend (Article 3).

## 7. Persistence

One new preference key, written through the existing `set_pref` / save
path into `preferences.json`:

```rust
#[serde(default)]
pub getting_started_seen: bool,
```

- Default false. Per device, local only — never in a note or `.delu/`,
  so a library moved to a new device offers the flow there, correctly:
  it teaches this device's layout. Same reasoning as `joyride_seen`.
- **No `PREFS_SCHEMA` bump.** Per `apps/delu-pad/AGENTS.md`: a new key
  needs no bump (a missing key takes the current default), and no
  existing default changes in this flow — every screen-7 control
  writes the value it already defaults to in Settings. If the dev step
  changes any existing default, it bumps `PREFS_SCHEMA` and adds the
  `migrate_prefs` step then, per the rule.
- Screen 4 writes only `appearance`, `theme` (with `feishu` via the
  picker handler), `doc_size` (preset values only: `"small"`, `""`,
  `"large"`) and `paragraph_focus` — all existing keys, all also
  written by Settings › Appearance.
- Screen 3 writes only the existing `meaning_search` key, and only when
  its switch moves; Continue and Skip write nothing.
- Screen 5 writes no new preference key and needs no
  `PREFS_SCHEMA` change: the pick writes the existing
  `reader.provider` through `pick_provider`, and the credential
  itself goes to the secret store (service `Delupad AI keys`)
  through the same `put_key` and sign-in paths Settings uses. It
  sets no consent answer (see `delu-ai-settings.md` §6).
- Screen 4 (Graph) writes nothing: no new key, no existing key, no
  credential. Its preview is fixed sample data, not stored state.
- No migration (§5.2): `joyride_seen` is not read; its field is deleted
  with the tour in the dev step, and a stored value never marks
  `getting_started_seen` — the flow shows to everyone once.

## 8. Tests (replacing the joyride render tests)

Written in `app/render_tests/getting_started.rs` (pure tests for the
folder line, the Markdown look and the settles included), following
the consent patterns the joyride tests used (`draw`, `debug_bounds`,
`assert_inside`). The joyride render-test file is deleted with the
tour; the consent and selection-bar suites must stay green untouched.

1. `getting_started_seen_defaults_false_and_round_trips` — fresh
   preferences are unseen; the flag survives a save/load.
2. `a_stored_tour_seen_is_unread_and_the_flow_still_shows` — a stored
   `joyride_seen = true` leaves `getting_started_seen` false and the
   flow still opens once (owner decision: no one saw the joyride,
   §10 item 4).
3. `flow_makes_no_ai_call` — start, advance, connect on screen 5
   (a key save; sign-in's OAuth trip is faked and is not a reader
   call), pick on screen 4, skip and finish record zero reader
4. `skip_advances_and_close_finishes_from_every_screen` —
   table-driven over Skip (advances on screens 1–4; screen 5 has
   none), close, Esc, Start writing and system Back (Compact)
   at each of the five screens: only finish controls write
   `getting_started_seen`; Skip on screens 1–4 leaves it false.
   Screen 4's
   switch rule is tests 17 and 21.
5. `appearance_picks_write_the_settings_keys` — each screen-4 control
   writes its §7 key with the picker's exact value mapping, and the
   preview state follows (fog on veils the non-caret paragraphs in the
   sample; off clears it at once).
6. `reopen_preselects_current_prefs_and_keeps_seen` — palette
   command and Settings row open at screen 2 (Start typing, the
   folder screen being first-run only) with stored values
   selected and the eyebrow counting only the screens shown
   ("1 of 4"); with a provider already connected, the walk still
   passes screen 5, which shows the sample and the Connected line
   and no rows (§5.5);
   closing early leaves `getting_started_seen` true.
7. `consent_hides_the_flow_and_it_resumes_on_the_same_screen` —
   opening the consent sheet mid-flow draws no card; closing it
   redraws the same screen; seen untouched.
8. `card_stays_inside_the_pane_at_1440_1024_390x844_and_390x667` — bounds inside
   the window and clear of top bar, dock and status strip at each
   width and height; Compact controls ≥ 48 px; screen 3's canvas
   stays inside the card at 390×667 (the sheet scrolls;
   nothing overflows horizontally).
9. `keyboard_only_completion` — focus lands on the primary control;
   Tab order as §6; Enter walks all five screens to Start writing
   (screen 3's switch is one stop; on screen 5, Enter on a row picks
   it, Enter on Continue advances); seen written. Esc from screen 3 also ends it
   (covered in 4).
10. `reduced_motion_draws_every_screen_without_travel` — with the OS
    override on, each screen is at its placed bounds on the first
    frame, no animation frame requested, the Graph discs settled
    in their ring places with no settle travel, and the fog preview shows no
11. `dark_and_light_cards_use_theme_tokens` — card fill `Token::Raised`,
    border `Token::Rule2`, in both looks.
12. `ai_step_pick_saves_credential_and_sends_nothing` — picking
   OpenAI on screen 5 and pasting the sample key saves it to the
   (test) secret store and sets `reader.provider`; zero reader
   calls and zero consent prompts are recorded; the rows give way
   to the Connected line and Start writing finishes.
13. `ai_step_start_writing_without_connecting_saves_nothing` —
   Start writing on screen 5 (there is no Skip there) finishes
   with the provider still the mock, no key saved, and
   `getting_started_seen` written by the finish.
14. `ai_step_rows_follow_platform` — the web shape has no ChatGPT
    row; an alpha shape shows OpenCode connected with its built-in
    label and no key field; other shapes show the `oc_sk_` field.
15. `consent_still_gates_first_read_after_flow` — after connecting
   on screen 5 and finishing, the first automatic read is held
    and the consent sheet names the provider; Check me opens the
    sheet instead of sending.
16. `graph_preview_draws_sample_notes_and_ideas` — screen 3
    draws the sample canvas (pear parent, ring of idea discs, two
    linked notes, shipped edge styles); no disc or edge is
    focusable; the `@` chip is the hand-link door (mouse, touch and
    keyboard all open the picker and draw the line; Motion Off shows
    the end state at once); idea labels are the sample's serif
    words, and the line under the title carries the door (shortcut hint
    on desktop shapes, tap wording on Compact).
17. `graph_screen_writes_nothing_and_calls_no_ai` — entering
    screen 3 and leaving by Continue or Skip, without touching the
    switch, writes no preference and no credential, records zero
    reader calls, and does not read the library (sample only).
18. `graph_settles_once_then_still` — at Playful the screen-3
    discs settle once, on the screen's first entry in an opening
    (staggered, finite) and request no frame afterwards; a Back
    return does not restamp the settle (the first-entry stamp is
    unchanged); at Off and Gentle, and under the OS reduced-motion
    override, test 10's settled first frame holds instead, with no
    settle travel and no frame requested.
19. `step_transition_maths` — pure §12.2 numbers: Playful endpoints
    and midpoints (outgoing gone by 120 ms, incoming at 0 before
    40 ms and 1 at 240 ms, height monotonic and exact at both ends,
    offsets signed by direction, a retarget starting from the
    painted values) and the Gentle/Off collapses.
20. `mid_transition_frame_keeps_chrome_still` — frozen mid-flight
    (60 ms and 120 ms, `motion::freeze`) the card height is strictly
    between the two settled heights, the footer keeps its place
    (right edge and distance from the card's bottom edge unchanged,
    controls at their final places from the first flight frame),
    and the outgoing screen is still painted under the incoming one
    at 60 ms.
21. `merged_graph_switch_arms_the_shared_download_path` and
    `getting_started_similar_hand_follows_the_switch_and_download` —
    the merged screen draws its canvas, switch and size line; pressing
    the switch arms the same download path Settings uses and turning
    it off disarms it; Continue still advances while it lands. The
    picture's fade is 0 off, the download's percent while it lands,
    and 1 when the model is ready.
22. `getting_started_graph_labels_never_touch_a_line_disc_or_label` —
    pure, over the desktop and phone samples at the scales the flow
    draws (desktop from a 600 px card down, phone from 320 px up):
    every label box, halo included, stays on the canvas and clears
    every line, every disc and every other label; discs are tested
    settled and at the settle's start.
23. `typed_key_discarded_on_escape`, `..._on_close`,
    `..._on_system_back`, `..._when_paste_saves` and
    `..._on_row_switch` — a typed, unsaved key is discarded on every
    leaving route and after a Paste save (the clipboard key is the
    saved one): the shared field is empty and the editing face closed
    afterwards, so nothing reappears in Settings or saves under
    another provider. Esc and close write `seen`; system Back does
    not. (Review round 1, M1.)
24. `page_thumbs_pick_by_keyboard` — Tab reaches the Page group on
    screen 4, Right picks the next bundled theme through the same
    roving machinery as the connect rows, and the flow does not
    advance. (Review round 1, M2.)
25. `try_again_is_a_tab_stop_after_the_tile` and
    `model_choice_opens_by_keyboard` — Tab reaches Try again in
    its natural place after the tiles and the model choice after
    it, Space and Enter work them, and focus returns to the tile
    when the button drops out while searching.
    `step5_reopening_and_rechoosing_reask_the_local_search` —
    reopening the page and re-choosing the row each ask once
    more (the old found state stays visible while asking), and
    a stopped server settles not found.
    `step5_try_again_growth_does_not_move_rows` — the guidance
    swapping for the model choice below the tile moves neither
    the rows above nor the scroll position.
    `step5_viewing_unconnected_row_keeps_previous_provider`,
    `step5_local_found_with_model_becomes_active`,
    `settings_local_found_while_anthropic_in_use_keeps_anthropic`,
    `step5_typed_key_saves_under_openai_and_activates` and
    `step5_local_found_never_replaces_saved_model` —
    viewing a row without a key never activates it (Start
    writing keeps the previous provider), while a local server
    found with a model under the viewed row becomes active with
    the shown model, at Start writing and after a restart.
26. `first_run_local_probe_finds_fake_ollama`,
    `first_run_local_probe_found_many_shows_model_choice`,
    `first_run_local_probe_down_ends_not_found`,
    `first_run_local_probe_slow_server_finds`,
    `first_run_local_probe_too_slow_ends_not_found` and
    `local_server_starting_while_open_is_found_on_retry` — picking
    On this computer on a first run starts the shared discovery
    from the tour itself; a fake Ollama up, down, slow (inside and
    past the probe timeout) and one that starts while the screen
    is open all end found or not-found-with-Try-again, and
    Settings then reads the same state. Below the tile the state
    is not repeated: one found model leaves it empty, more than
    one shows only the model choice.
27. `step5_wheel_reaches_on_this_computer_at_low_sizes`,
    `step5_tab_arrows_scroll_focused_row_into_view`,
    `step5_found_local_row_comes_first` and
    `step5_low_window_sample_leaves_short_scroll_at_900x700` —
    at 900x700 and 360x640 wheel events (negative delta, as a
    pointer wheel delivers) and Tab/arrows bring every provider
    row, On this computer included, into view; a found server's
    row comes first; the low-window sample shrink leaves only a
    short scroll at 900x700 (harness fonts wrap wider than the
    app's, so the bound is on the overflow, not zero).
28. `meet_delu_detail_scrolls_into_view_mouse`,
    `meet_delu_detail_scrolls_into_view_keyboard`,
    `meet_delu_local_detail_open_on_arrival_scrolls_into_view`,
    `meet_delu_zen_detail_scrolls_into_view`,
    `meet_delu_resize_to_phone_keeps_title_clear` and
    `pinned_head_and_footer_edges_follow_scroll` — a picked
    tile's detail scrolls into view with the tile still visible
    and the title and close button pinned, by mouse and by
    keyboard at 1440x900, 900x700 and after a resize to phone
    width; the Zen detail pushes later tiles below it in the
    scroll, where keyboard focus reaches them the same way. The
    head's hairline shows only while content is scrolled under
    it, the footer's only while more is below the fold.
29. `pre_tour_preferences_stamp_the_tour_seen` (settings tests) —
    a pre-tour preferences file (stamped `seen_version`, no tour
    key) loads seen and is stamped back once; a current file
    carrying the key keeps its value.

Scoped checks per slice: `cargo clippy -p delu-pad --all-targets --
-D warnings`, `cargo test -p delu-pad getting_started`, plus the
consent, selection-bar, settings-appearance and phone render tests.

## 9. Dev slices after approval

Half a day each; each ends green on its named tests. The joyride's
placement and anchor machinery is deleted, not adapted — a centred
pop-up needs none of it.

| Slice | Work | Acceptance |
|---|---|---|
| 1. State, prefs, entries | `getting_started_seen`, per-window flow state, palette command and Settings row wired to open/close with no drawing yet | Tests 1, 2, 6 (state half) |
| 2. Card and tutorial screens | Centred card + Compact sheet from the consent sheet's layer pattern, screens 1–3 with live samples (screen 3's Graph canvas is fixed sample drawing in shipped Graph styles, with the `@` hand-link demo and the switch adding the same-thing lines and driving the one download path), focus scope, layering under consent | Tests 4, 7, 8, 9, 11, 16, 17, 18, 21, 22 |
| 3. Appearance screen | Screen 4 reusing the Settings segmented/switch/sample components and picker handlers; bundled-only theme thumbs; fog preview | Tests 3, 5 |
| 4. Meet Delu screen | Screen 5 last, reusing Delu AI's connect controls (`delu-ai-settings.md` slices 1–3 land first: shown set, ChatGPT states, OpenCode provider); in-place sign-in/key save, no-send rule, platform row variance, no Skip | Tests 12, 13, 14, 15 |
| 5. Remove the joyride | Delete `joyride.rs`, its render tests, anchor cells and `Act::Tour`; retarget the Settings › General row and palette command; update FEATURES/DESIGN pointers | Joyride suites gone, consent/selection/settings/phone suites green; `cargo xtask guard brand` clean |
| 6. QA | Web build in Orca at 1440, 390×844 and 390×667 against both mockups; idle-probe spot check (dismissed flow draws nothing, requests no frame; screen 4's waiting state requests none either; screen 3's settle ends and requests none); reduced-motion walk | This spec's §5–§6 verified by eye and probe |

## 10. Decisions recorded

Owner answers, 13 Dec 2026. Every item below is decided; nothing in
this section is still open.

1. Decided: desktop form is a centred card over a flat scrim (like
   the consent sheet); phone stays a bottom sheet. No full-window
   page.
2. Decided: the appearance screen (screen 6) keeps the four bundled
   themes and no page-width control.
3. Decided: flow copy goes through `tr()` like the rest of the app
   (English ships first through the same path).
4. Decided: no one saw the joyride, so Getting started shows to
   everyone; the mark-and-skip migration is dropped (§5.2, test 2).
5. Decided: reopen entries are the palette command and Settings ›
   General only; no third door from the welcome note.
6. Decided 13 Dec 2026: Skip means the same on every screen — it
   advances, and finishes on screen 6; only the close affordance,
   Esc and system Back leave the whole flow early (§5.2).
7. Decided 13 Dec 2026: reopening with a provider already
   connected skips the AI screen (§5.5; the Graph screen is always
   shown).
8. Decided 13 Dec 2026: the Graph screen is screen 4, after It
   asks, you answer and before Add AI (§5.4 gives the placing),
   and the copy budget rises from 65 to 85 words for it. Graph
   depth beyond notes, ideas and links stays taught in context (§4).

## 11. Where notes live (owner, 13 Dec 2026)

### 11.1 A light folder step on screen 1

Under the sample on screen 1, one plain line shows where notes live,
with two link-style buttons. The mockup
(`design/mockup-getting-started.html`, screen 1, desktop and phone)
was updated first and is the shape to build.

- Once a library exists, the line reads "Your notes are saved in …"
  from the folder the app is actually using, and one button is
  offered: "Use a folder I already have…". Picking a folder opens it
  in place as a top-level folder through the existing add-folder path
  (`add_folders` / `TopFolders::add`, which also makes the macOS
  sandbox security bookmark). Nothing is copied.
- On a beta first run there is no library yet (beta builds ship no
  demo, §11.2): the line reads in the future tense — "Your notes
  will be saved in Documents/Delupad/notes" — and both buttons show:
  "Choose another place…" picks a parent folder (its own picker
  message: "Choose where your notes folder will be created") and
  Delupad then creates its notes folder inside it; "Use a folder I
  already have…" works as above. The folder is created only when
  the user continues past screen 1, picks a folder, or closes the
  flow (close, Esc, system Back) — never silently at launch before
  they have seen the choice; Skip past screen 1 creates it too.
  After a folder is added the line names the new folder in the past
  tense.
- It must be clear, in plain English, that an existing folder should
  hold Markdown notes. The shipped helper line under the buttons
  stays shorter ("Delupad creates it when you continue, or opens a
  folder you pick; nothing is copied." — after a library exists:
  "Delupad opens a folder you pick where it is; nothing is
  copied."); that the folder should hold Markdown notes is said by
  the picker's own message ("Choose a folder with Markdown (.md)
  notes") when the person picks — later than the helper, by design.
- If the picked existing folder has no `.md` files in its top two
  levels (looked at cheaply, first match wins, hidden folders
  skipped), the card says "No Markdown notes in this folder yet" and
  offers **Keep this folder** or **Pick again**. Nothing is added
  until the user keeps it (or it has notes and is added at once).
- Skipping keeps the default. There is no gate: Begin works without
  choosing, exactly as §5.1 promises.

### 11.2 The default folder for new installs: Documents/Delupad/notes

Owner decision, 13 Dec 2026 (replacing the interim general-name
choice below): the default for new installs is exactly
`Documents/Delupad/notes`. What similar apps do (checked 13 Dec 2026)
still informs it — none brands a default folder the way the old
defaults did:

| App | Default | Source |
|---|---|---|
| Obsidian | No branded default: the user names the vault ("In Vault name, enter the name of your vault") or opens an existing folder as one | [Manage vaults](https://help.obsidian.md/manage-vaults) |
| iA Writer | The default location is iCloud (or "On My Mac"); extra folders are added as Locations. No app-named folder | [Organize](https://ia.net/writer/support/library/organize) |
| Logseq | A graph is a folder the user picks or creates; inside it sit generic `pages/` and `journals/` folders and a `.logseq/` config folder | [Logseq docs](https://github.com/logseq/docs) |
| Bear | No user folder at all: notes live in a SQLite database in the app's container | [Where are Bear's notes located](https://bear.app/faq/where-are-bears-notes-located) |
| Ulysses-style / Apple Notes-adjacent | App-owned library under a generic name (Notes); the user's files are not plain Markdown in a folder of their own | — |

Delupad is the odd one out in the useful way: notes are plain `.md`
files in a folder the user owns (BRIEF Promise 2), inside the app's
own `Delupad` folder in Documents, in a folder simply named `notes`.
Beta builds ship no demo library at all (dev and alpha keep the
first-launch Demo; the web demo is its own path), so a beta first run
reaches §11.1's choice with nothing created yet. The library it creates
starts with the tutorial note, "A short tour of the editor", and the
picture it embeds, in a `Delupad Welcome` folder: exactly one note, only
into a new or empty library, opened when the flow ends (owner, 14 Dec
2026). A library that already has notes is never touched; Settings ›
About › Open the tutorial, and the command panel's Open the tutorial,
put the tour into an existing library that lacks it.

Rules:

- Existing libraries keep working untouched. A folder under the
  previous default name ("Delu Notes") or the older one
  (`OLD_DEFAULT_NAME`, the pre-rename two-word name) that is a
  Delupad library stays the default, exactly as today;
  `library.json` still wins over every default.
- Never silently adopt or write into a pre-existing folder Delupad
  did not create: if `Documents/Delupad/notes` exists and is not
  ours (no `.delu/`), the next free name inside `Delupad` is used
  ("notes 2", "notes 3", …); if `Delupad` itself is taken by a file,
  the next free parent ("Delupad 2") holds the notes. `Store::notes_in`
  is that rule for any parent, default or chosen (§11.1).
- Tests in `delu-doc` cover: a fresh install (gets
  `Delupad/notes`), a stranger folder at that path (gets
  `Delupad/notes 2`, then 3), ours at that path, an existing
  "Delu Notes" library, an existing library under the older default
  name, a chosen parent, and the parent name taken by a file;
  render tests cover create-on-continue, choose-another-place,
  create-on-close, and beta builds opening no demo. Docs naming the
  default folder follow the same path.

## 12. Transition redesign (13 Dec 2026)

Owner, 13 Dec 2026: the transitions between screens "look not smooth".
It is not a frame-rate problem; the transition itself is poorly designed.
Status: built 13 Dec 2026, after owner approval and the Delu AI merge;
§1 and §6 above are updated to match, and §12.1 below is the record of
what was wrong. The prototype that plays it is the
"Motion proposal" section of
[`design/mockup-getting-started.html`](../../../design/mockup-getting-started.html).

### 12.1 What is wrong today

Diagnosis from the shipped code (`apps/delu-pad/src/getting_started.rs`),
which is deterministic about paint order and durations; VM and web
recordings of the current flow are a build-step deliverable (§12.3) for
the before/after comparison the owner asked for.

| Change | What happens now | Why it reads wrong |
|---|---|---|
| Every step (Begin, Continue, Skip) | The card is natural content height (`getting_started_layer`, the flex column at the card); the new screen swaps in at the press and the card recentres at its new height on the same frame — the code says so itself: "the card's height settles once with the new screen (no per-frame reflow)" | A height jump of often 100 px or more happens instantly, then a small slide plays inside it. The snap dominates; the slide is decoration on top of a jump |
| Both pages at once | The outgoing screen is painted absolute **on top of** the incoming one (`body_inner`: live child first, prev over it), fading in place over `--dur-exit` (120 ms, `ease-in`) with `paint_shift(0, 0, …)` — no travel at all. Underneath, the incoming screen slides `±--shift-s` (4 px) and fades in over `--dur-short` (160 ms) | Two titles are legible together for 120 ms, then the outgoing one vanishes mid-arrival (the incoming fade is only part spent) — a muddle, then a pop |
| Direction (Continue vs Back) | The incoming slide's sign follows travel (`dir_dx` ±4 px), but the outgoing screen never moves, and 4 px against a 100 px height snap is imperceptible | Continue and Back feel identical; nothing passes anything |
| Durations and easing | Exit (120 ms, ease-in) and enter (160 ms, ease-out) start at the same instant and end 40 ms apart | No sequence: the incoming screen should arrive as the outgoing one clears, not race it and finish after it has gone |
| Dots and buttons | The footer gets its own arrival slide (`gs-screen-footer-{step}-{seq}` through the same `screen_arrive`), the active dot pops on `--spring-pop`, and the Back button is **inserted** into the row from screen 2 on (`if step > 0`) | The chrome slides sideways on every step, the dot jumps, and Begin → Continue shifts Skip and the primary control left as Back appears |
| Back to the Graph (screen 3) | `since` is restamped on every `next`/`back`, and the discs' settle is keyed on `since` | The preview restarts its settle on every entry, including returns by Back — going back should land on the settled picture (§9: Back does not replay) |
| Phone sheet | Same maths; the sheet's top edge jumps with the content height | Growth reads as a jump, not a rise from the bottom edge |
| The mockup hero | `show()` swaps `.on`; `.gstep.on` animates 240 ms fade + `translateY(4px)` downward, always, with the same height snap | The board shows the same disease in miniature; the prototype in §12.2 is the fix, played |

### 12.2 The one transition

One choreography for Begin, Continue, Skip (all forward) and Back
(reverse), on desktop card and phone sheet. It uses only shipped tokens
and the DESIGN.md §9 rules: input first (state flips at the press, hit
areas are final from the first frame, a press mid-flight retargets from
the painted values and nothing queues — motion.md §3 rules 3–5), opacity
plus one axis, enter slower than exit, nothing interactive longer than
`--dur-medium`. No new tokens.

| Element | Playful (default) | Gentle | Off / OS reduced / Paper |
|---|---|---|---|
| Step state | Flips at the press: screen, direction, labels, active dot. Motion paints over the new state | Same | Same; drawn at its end state, no frame requested |
| Outgoing screen | 0–120 ms (`--dur-exit`, `ease-in`): opacity 1 → 0, `translateX` 0 → ∓8 px (`--shift-m`, against the direction of travel: Continue sends it left, Back sends it right) | 0–120 ms, opacity only, `ease-out` | Gone at the press |
| Incoming screen | Starts at 40 ms, ends at 240 ms (`--dur-medium` total): opacity 0 → 1 on `ease-out`, `translateX` ±8 px → 0 along the direction of travel. The 40 ms head start is the outgoing screen clearing first | 40–160 ms (`--dur-short` total), opacity only | Simply there |
| Card / sheet height | Morphs old → new over the same 240 ms on `ease-move`, content clipped while it moves. Desktop grows about its centre; the phone sheet grows upward from the bottom edge. Outgoing is painted **under** incoming (today's order is reversed) | Morphs over 160 ms on `ease-out` | Final height at the press (test 10's rule, extended to height) |
| Footer: dots, Skip, Back, primary | **Does not move.** The active dot's colour crossfades over `--dur-short` (no pop). The primary label swaps at the press (a label is never slid, §9 Navigation). The Back slot is reserved on every screen — invisible and inert on screen 1 — so the row's geometry never changes; §1's "Back (absent on screen 1)" becomes "slot reserved, not shown" on approval | Same, still | Same; the colour swap is instant |
| Graph settle (screen 3) | Plays once per flow opening, on first entry only, keyed to a first-entry stamp (`--spring-pop` discs as today); a Back return paints the settled canvas | Settled on arrival (as today) | Settled on arrival |

Direction is one rule: forward (Begin, Continue, Skip) exits left and
enters from the right; Back mirrors it. Interruption retargets: a press
during the 240 ms reads the currently painted height, opacities and
offsets as the new starting values, with the new press's direction;
rapid presses still land on the correct screen. The whole-flow arrival
(`--dur-long` first run) and leaving (`--dur-exit`) are unchanged (§6).

### 12.3 Build shape (as built)

- **Pure maths first.** One function in `getting_started.rs`,
  `step_frame(elapsed, dir, level, from_h, to_h, out_from) -> StepFrame`
  (outgoing opacity/offset, incoming opacity/offset, height), beside
  `Flow`. Every number in §12.2 comes out of it; the renderer only paints
  what it returns. `out_from` is the outgoing screen's painted
  (opacity, offset) when the flight began — `(1, 0)` normally, the
  incoming values of the flight it cut short on a retarget.
- **Heights.** Canvas reporters over the live screen, the footer and
  the card report their natural bounds each frame (read at the next
  render). At rest they refresh the card's natural height in `Flow`;
  on the swap frame the incoming screen is painted at the old card
  height (clipped by the scroll viewport) while its report is
  pending, the report becomes the morph target, and the card's
  explicit height eases old → measured over the flight. After the
  flight the explicit height clears and the card is natural again
  (the phone sheet keeps its 92% clamp and inner scroll, §5.3).
  Only the flight requests frames; at rest nothing is asked for.
- **State split.** `since` stops meaning two things: screen arrival reads
  the step stamp; the Graph settle reads a separate first-entry stamp,
  set on screen 4's first entry in an opening (open or step) and never
  restamped within it.
- **Footer.** Painted once, outside any arrival wrapper; Back's slot is
  always in the row (visibility and inertness toggle on screen 1); the
  dot loses its pop.
- **Tests added** (§8 tests 19–20; test 18 amended): `step_transition_maths`
  — endpoints and midpoints at Playful (outgoing gone by 120 ms, incoming
  at 0 before 40 ms and 1 at 240 ms, height monotonic and exact at both
  ends, offsets signed by direction, retarget from painted values) and
  the Gentle/Off collapses. `mid_transition_frame_keeps_chrome_still` —
  frozen mid-flight (60 ms and 120 ms, `motion::freeze`) the card height
  is strictly between the two settled heights, the footer's controls
  keep their place before, during and after the step (Back's slot
  reserved from screen 1, so the primary never shifts), and the
  outgoing screen is still painted under the incoming one at 60 ms; a
  Back return to screen 4 in the same opening leaves the settle stamp
  unchanged (test 18).
- **Checks and recordings.** `cargo xtask fmt`; `cargo clippy -p delu-pad
  --all-targets` native and `cargo clippy -p delu-pad --all-targets
  --target wasm32-unknown-unknown --bin delu-pad`; `cargo test -p delu-pad
  getting_started`; `cargo xtask guard brand`. Then record the flow
  again (web build in the Orca browser and/or a Tart VM clone, saved
  under `target/tmp/gs-motion/`) and compare against §12.1 line by line:
  Begin, Continue through every screen, Back, Skip, desktop card and
  phone sheet.

### 12.4 Sources

(The rest of §12 predates §13: where it says Back's slot is reserved or
invisible on screen 1, §13 replaces it. The intro is screen 0, the
numbered screens 1 to 5.)

- Material 3, [Transitions](https://m3.material.io/styles/motion/transitions)
  and [Easing and duration](https://m3.material.io/styles/motion/easing-and-duration/tokens-specs)
  (checked 13 Dec 2026): a shared container morphs while content
  crossfades within it — the card-height morph and the still footer here.
  Deliberate departure: Material's container travel is often large; here
  travel stays at Delupad's 8 px panel scale (DESIGN.md §9: panels never
  overshoot, one axis only) — the container idea is borrowed, the
  distances are Delupad's.
- Apple HIG, "Onboarding" (§2.2 above): teach interactively, one idea
  per screen. The transition must not become another idea competing with
  the screen's own.
- DESIGN.md §9 and [design/motion.md](../../../design/motion.md) §2–§4:
  the tokens, the three levels, input-first, and the phone sheet's own
  "content changes in place" precedent — departed from in one place only:
  authored onboarding screens morph the sheet's height, where user-note
  tabs still change height at once, because these five heights are a
  designed sequence, not user content.


## 13. Intro, one footer rule, model picker, consent on add (owner, 19 Dec 2026)

Approved on `design/mockup-getting-started.html` (intro B and the
default-model picker); the mock-up wins over this text on visual
detail.

1. **Intro, page 0.** Left: the lockup (Delu's pad and "Delupad"), the
   one-liner and **Begin**. Right: a page in the writer's serif. Once, on
   arrival at Playful, the last words type in, a dashed line draws under one
   phrase and Delu's question slides into the margin, signed with the pad;
   then it rests (Gentle fades the line and the note in; Off, and the OS
   asking for less motion, show the finished picture, and no frame is asked
   once it is). It has no number, no Skip, no Back, no dots: the close
   affordance, Esc and the scrim end the tour as on every screen. A reopen
   opens on the intro too, then goes on to the first screen it shows.
   Stored place and passed screens count the numbered screens only (the
   intro has no bit), so what older builds saved still reads the same.
2. **One footer rule.** Every numbered screen has dots, Skip, Back and the
   primary, 8 px apart, all always present and live. The mechanism that kept
   a hidden, inert slot for a missing Skip (screen 5) or Back (screen 1) is
   gone; nothing is faded out or kept as an empty gap. Skip moves to the
   next screen (on the last, which has none, it ends the tour); ×, Esc and
   the scrim end the tour from anywhere. The card's height morph measures its
   own header and footer, so the intro (no chrome) and the numbered screens
   morph into each other exactly.
3. **Model picker on Meet Delu.** Once a provider is connected on this
   screen, its row stays open under its key and says what Delu uses with
   the same sentence and the same picker as Settings › Delu AI
   (`delu_uses_line`, one component): the provider's default is already
   chosen (`ProviderKind::default_model`; OpenCode Go: Subq Savant 1.4
   Free, first in the list, "Default. Free"). Picking is optional: moving on
   keeps the default and writes no pick (`remembered_model` stays empty).
   Arriving with a provider already connected still shows the one
   "Connected: <provider>" line and no rows.
4. **Consent on add.** Adding a key (or finishing a sign-in) in Getting
   started shows the consent sheet right away, the one Check me shows (not
   at the first Check me). The card waits under it and resumes on the same
   screen. Agreeing is the once-ever answer, so the first Check me does not
   ask again; closing it turns nothing on and Check me asks as it does
   anywhere. One owner: `delu_consent::key_saved` and the existing consent
   state; the flow keeps no consent flag of its own.
