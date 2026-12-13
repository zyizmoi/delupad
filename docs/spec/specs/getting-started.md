# Getting started: a first-run pop-up flow

Status: built 13 Dec 2026 (four screens; the AI step at screen 4 is
specced below and in [`delu-ai-settings.md`](delu-ai-settings.md) and
not built yet). Five screens in the spec: the AI step (screen 4)
added 13 Dec 2026 by owner decision, reusing the four connect
choices in `delu-ai-settings.md`. The joyride tour
(`docs/plans/joyride.md`, `apps/delu-pad/src/joyride.rs`) is removed
entirely by this dev step. Mockup:
[`design/mockup-getting-started.html`](../../../design/mockup-getting-started.html).

Owner, 13 Dec 2026: scrap the joyride; a full pop-up "getting started" flow
like other apps; a brief tutorial plus selected appearance settings
(including fog) to customise; measured and controlled, not everything
stuffed in; let the UI do the talking.

## 1. The decision in one page

Five screens, one pop-up, under a minute. No account, no key and no
library choice stands between first launch and the first typed
word: screen 4 offers AI connection in place, but nothing is sent
until the consent sheet is accepted (§5.4) and the flow itself
makes no AI call. Every pick applies at once through the same
preference writes Settings already uses, so skipping keeps what was
already picked.

| # | Screen | Idea it teaches | Live preview |
|---|---|---|---|
| 1 | Getting started | Delupad asks questions while you write | The pad mark beside six lines of page, one phrase underlined |
| 2 | Start typing | The page is blocks; `#` and `/` are the doors | Tappable `#` / `/` chips change the sample page |
| 3 | It asks, you answer | The reader underlines and asks; it never writes | A margin card on a dashed underline, your pear fill beside it |
| 4 | Add AI | The questions come from a model you connect — or skip | Connect rows; picking one opens sign-in or a key field in place |
| 5 | How it looks | Look, page, text size, fog — picked by eye | One sample page re-draws as each control moves |

Controls on every screen: a close affordance, **Skip** (ghost; it
advances to the next screen from any screen, and on screen 5 it
finishes the flow, like Start writing), **Back** (outline, absent
on screen 1) and one primary control — Begin, Continue, Continue,
Continue, then **Start writing** on screen 5. Screen 5's primary
label is the exit the whole flow promises: a caret in the open
note. Leaving early is the close affordance's job, with Esc and
system Back alongside it: those three leave the whole flow from
any screen and write `getting_started_seen` (§5.2). Skip means the
same thing on every screen (owner decision 13 Dec 2026).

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
Delu in the margin, Markdown basics, Your files, Network and privacy,
Shortcuts and tips) are the depth layer and remain importable from
Settings › About. The flow is the pointer layer over the already-open
start note; it repeats none of their text beyond the two facts a first
screen cannot show (§3). The consent sheet (`delu_consent.rs`) also stays:
it is asked just in time, before anything leaves the device. Screen
4 can save a sign-in or a key, but the flow sends nothing and opens
no sheet: consent is still asked at the first send, whenever that
happens (§5.4).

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

Copy budget, hard limits: title ≤ 6 words; one line ≤ 15 words, only
where the line carries a fact the preview cannot show; ≤ 65 words
of instructional copy in the whole flow (raised from 50 for the AI
screen). Sample text inside previews does not count, and stays
under 30 words per preview. Tone follows DESIGN.md §2: sentence
case, plain, a little dreamy, no exclamation marks, no full stop on
titles or labels. Copy goes through `tr()` like the rest of the app
(owner decision 13 Dec 2026). The shipped copy is 62 words in total
(titles and lines; `#` and `/` each count as a word):

| Screen | Title | Line | Why the line earns its place |
|---|---|---|---|
| 1 Getting started | Getting started | You write. Delupad asks questions. | The order of operations — writing before questions — is the one fact the cover image only implies |
| 2 Start typing | Start typing | Type # for a heading, or / to add a list, a to-do and more. | The two invisible keystrokes; the preview shows the keys, the line says what they make |
| 3 It asks, you answer | It asks, you answer | Delupad asks questions about your writing. It never writes for you. | Promise 3 (BRIEF §1). The preview shows underlines; it cannot show the absence of a write path |
| 4 Add AI | Add AI | Pick one now, or later in Settings. Nothing is sent yet. | The fact the rows cannot say: connecting now changes nothing sent — consent still gates the first send — and Settings remains the home |
| 5 How it looks | How it looks | Change any of these later in Settings. | Picking applies immediately and Settings remains the home — a plumbing fact the controls cannot state |

What each preview shows, and why no more words are needed:

1. **Getting started.** The Delu mark over a small page: six serif lines, one
   phrase dashed-underlined, one glyph in the margin. No feature list.
   The cover's job is a rate, not a syllabus: this is calm, start when
   ready.
   Under the sample, one plain line shows where notes live
   ("Your notes will be saved in Documents/Delupad/notes" on a beta
   first run, "Your notes are saved in …" once a library exists)
   with two link-style buttons ("Choose another place…" and "Use a
   folder I already have…") — §11.1. It never gates Begin.
2. **Start typing.** A live sample page. Two chips sit in the sample itself —
   `#` and `/` — and pressing one re-draws the sample (a heading
   appears; the block menu opens a thumb's height). A mono file chip,
   `first-note.md`, sits at the sample's foot: notes are plain files,
   shown, not said. (Phone copy keeps the same words.)
3. **It asks, you answer.** One paragraph, two marks: your words
   carry a pear fill, Delu's question hangs on a dashed underline with
   its card in the margin — kind label, one question, and the three
   action chips (Fair point, Dismiss, Argue back) drawn as they ship.
   Tapping Fair point in the sample ticks and closes the card, still
   inside the sample. Typeface tells you who is speaking (DESIGN.md
   §1): the question is sans, your text serif, even here.
4. **Add AI.** Three connect rows (ChatGPT, OpenAI, OpenCode; in
   internal alpha builds OpenCode arrives connected with the
   built-in key), each a row like Settings › Delu AI's list.
   Tapping a row selects it and opens its
   control in place: "Continue with ChatGPT", or the API-key field
   with its Paste button. A connected row shows the same check and
   state text Settings shows. No model picker, cadence or caps here
   — connecting is the step's whole job (§5.4). A separate screen,
   not folded into screen 3: screen 3 teaches the promise, this
   screen is a task with credential controls and platform variance
   (ChatGPT absent on web and phone), and mixing them would put a
   key field inside the teaching image.
5. **How it looks.** §4.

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
welcome notes: the selection/highlight gesture (folded into screen 3's
image — fill is yours, underline is Delu's — and taught again by the
selection bar itself in context); Links/Connections, search and the
palette, Graph (an empty or six-note library has nothing to link,
find or draw; the Graph onboarding card at 12+ notes already teaches
Graph in place); the slash-menu catalogue and Markdown table (screen 2
shows the two doors; Markdown basics note holds the rest); the
shortcuts list (key caps in situ, Shortcuts and tips note); Your files
and Network and privacy beyond one file chip (the welcome notes and
the just-in-time consent sheet own both); voice, sync, import and
the reader schedule (each has a just-in-time moment of its own).
Provider and key setup has its own step now (screen 4, owner
decision 13 Dec 2026) and stays optional: none of them is needed to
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
- One per window, like the consent sheet. Finishing in one window
  marks the device seen; another window already showing the flow keeps
  showing it until closed.
- It is a pop-up over the app: a centred card on a flat scrim token
  (desktop, medium layouts) or a bottom sheet (Compact). It opens no
  panel, drawer, sheet or note, makes no AI call, and writes nothing
  except the preferences in §4 and §7 and any credential saved on
  screen 4 (§5.4).
- **It never blocks writing.** There is no required step: Skip
  advances to the next screen from any screen, and the close
  affordance, Esc and system Back leave the flow from any screen
  (§5.2), landing in the
  editor with the caret where it was. No account, key, provider or
  folder choice stands between first launch and the first typed
  word — screen 4's sign-in and key entry are optional credential
  saves in place, never a gate (§5.4). What the flow demos lives in
  its own sample page; it never edits, selects in or borrows the
  user's note (the joyride's temporary-selection machinery is not
  carried over).

### 5.2 Skip, finish, resume, reopen

- **Finish** (Start writing or Skip on screen 5) and **close** (the
  close affordance, Esc, system Back, from any screen) both write
  `getting_started_seen = true` at the moment of the press.
  Already-made appearance picks stay made (§4), and a credential
  saved on screen 4 stays saved (§5.4). Nothing else writes it:
  Skip on screens 1–4, a crash and a window close mid-flow all
  leave it false.
- **Not resumable.** A mid-flow quit restarts at Welcome next launch.
  Five screens are cheaper than resume state, and a restarted flow
  preselects the current stored preferences and connection state, so
  nothing picked is lost or mis-shown.
- **Reopen** later, starting at screen 2 (Write) with current
  preferences preselected: the palette command **Getting started**
  (no key caps; a command with no binding shows none, the existing
  palette rule) and a **Getting started** row in Settings › General,
  replacing the joyride's "Take the tour" row and command. Reopening
  never clears `getting_started_seen`; closing a reopened flow by any
  route simply closes it.
  With a provider already connected, reopen skips the AI screen:
  Continue from screen 3 lands on screen 5 (§5.4, owner decision
  13 Dec 2026).
- **Existing installs** get the flow once on first launch of the new
  build. The owner confirmed 13 Dec 2026 that no one saw the joyride
  (it never reached users), so there is no population to skip: the
  mark-and-skip migration first drafted here is dropped, and a
  stored `joyride_seen` changes nothing — its field is deleted with
  the tour, so the stored value is simply unread (§10 item 4, test 2).

### 5.3 Phone and desktop

Width classes and input mode follow design-notes §11.1 as implemented
(Compact under 600, medium to 1000, docked above); the flow reads the
same layout the shell already resolved, adding no threshold.

| | Desktop / docked | Medium | Compact (phone) |
|---|---|---|---|
| Form | Centred card, ≤ 720 px wide, pop shadow, radius 10–14 | Centred card, ≤ 640 px | Bottom sheet, top radius 22, max 92% of viewport height |
| Screen 5 layout | Controls left, sample page right | Sample on top, controls below | Sample on top, controls below, sheet scrolls |
| Screen 4 layout | Rows stack full width; the picked row's control opens in place under it | Same, key field and buttons at 44 px | Same at 48 px; the sheet scrolls and the field keeps the caret visible |
| Controls | 28 px pointer height | 44 px touch rows | 48 px hit rows |
| Key hints | Palette key via `shortcuts::hint` where shown | Same | None shown; tap wording (§3) |
| Back | Esc closes (skip semantics) | Esc | System Back closes, same semantics |

Screens 1–3 previews centre under the title at every width; only
screen 5 uses the two-column arrangement, and only where it fits.
Screen 4 is one column at every width.

### 5.4 The AI screen (screen 4)

Between It asks, you answer and How it looks. A separate screen, not
folded into screen 3: screen 3's job is the promise (it asks, it
never writes) and its image is a sample page; connecting is a task
with credential controls and platform variance, and mixing them
would put a key field inside the teaching image.

- **What it shows.** Title "Add AI", the §3 line, then the same
  connect choices as Settings › Delu AI
  ([`delu-ai-settings.md`](delu-ai-settings.md) §4): one row per
  choice that can run here. Tapping a row selects it and opens its
  connection control in place — "Continue with ChatGPT", or the
  API-key field with Paste — reusing the Settings controls, not
  copies. A saved credential shows the same check and state text as
  Settings. No model picker, cadence or caps here, and no Test key
  (a live check would be a network call; Settings' test makes
  none): connecting is the step's whole job.
- **Nothing is sent.** Picking saves the credential through the same
  paths Settings uses (key to the keychain, sign-in tokens
  likewise) and the SIWC first-use confirmation may appear
  (`delu-ai-settings.md` §4.1). The flow makes no AI call, opens no
  consent sheet and writes no consent answer: the first send is
  still gated just in time, whenever it happens. Sign-in's browser
  trip is authentication, not a reader call, and it is the user's
  own press that starts it.
- **Skipping.** Skip on this screen advances to screen 5 without
  connecting, exactly as on every other screen; Continue with a
  row picked does the same with the credential saved. Back
  returns to screen 3. Esc and the close affordance leave the
  whole flow (§5.2).
- **Platform variance is the Settings rule, not a second one.** Rows
  that cannot run here are absent: ChatGPT on web. The
  OpenCode key field works everywhere it can run; alpha builds
  arrive with OpenCode already connected (built-in key, no field,
  `delu-ai-settings.md` §4.3). On web the screen shows OpenAI and
  OpenCode (once its CORS support is verified), never ChatGPT.
- **Reopen.** Starting at screen 2 (§5.2), the flow passes through
  this screen with the current connection preselected — unless a
  provider is already connected, when reopen skips this screen
  entirely (screen 3 advances straight to screen 5; owner decision
  13 Dec 2026). The flow never removes a saved key or sign-in;
  disconnecting stays in Settings › Delu AI.

## 6. Motion, accessibility, cost

- **Motion.** Arrival is the one `--dur-long` (400 ms) fade with a
  small translate, the first-run token DESIGN.md §9 already blesses;
  leaving is the 120 ms exit fade; step changes are opacity-only
  crossfades. Reduced motion (OS override, Motion Off, Paper mode
  stillness) draws every state instantly and requests no frame.
  Nothing loops, pulses or blinks; the samples hold still at rest.
  On screen 4, a picked row's detail swaps on the 120 ms leaving
  fade, opacity only, and a waiting sign-in changes the button's
  label and nothing else: there is no spinner to loop. Fog obeys its
  shipped rule: no veil under Motion Off or reduced motion, in the
  preview exactly as in the editor.
- **Keyboard.** The card holds focus in a `focus::Scope` (the consent
  pattern): Tab order is close, Back, primary — and, on screen 4,
  the connect rows and their open control, and on screen 5 the
  segmented groups and switch, each in reading order — with focus
  landing on the primary control at open, so Enter advances unaided
  (on screen 4, Enter on a row picks it and opens its control; Enter
  on Continue advances). Esc closes; arrow keys work inside the
  segmented controls and the connect list through the existing
  components. Keyboard-only completion is a tested path (§8); a
  pointer is never required and hover is never the only way in.
- **Screen readers.** Native builds expose what `crate::design`
  controls already expose; the flow adds labels, not surfaces: the
  card is labelled by its screen title, each group by its Settings
  name (Look's segments read System / Light / Dark; the fog switch
  reads "Dim other paragraphs", its Settings name). Sample pages are
  decorative and unfocusable — a screen reader hears the step, the
  controls and the choices, not the sample essay. The web build is
  one canvas and the reader sees nothing of the flow there, exactly
  as it sees nothing of the editor (BRIEF §3.3); the keyboard path is
  its equivalent and is tested as such. Step changes announce through
  the focused control's label; no announcement strings are invented.
- **Power and memory (CONSTITUTION Articles 1–2).** No timer, poll,
  subscription or wake-up of its own; state is one small struct per
  window, read during renders already happening. Previews reuse the
  Settings sample-page rendering and theme styles rather than a
  second renderer; the four bundled themes load lazily on first
  reaching screen 5, as the Settings picker already does, and user
  themes are not enumerated. No asset, font or icon beyond what ships
  today (`delu-mark` and Nucleo icons already in the tree). Idle cost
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
  existing default changes in this flow — every screen-5 control
  writes the value it already defaults to in Settings. If the dev step
  changes any existing default, it bumps `PREFS_SCHEMA` and adds the
  `migrate_prefs` step then, per the rule.
- Screen 5 writes only `appearance`, `theme` (with `feishu` via the
  picker handler), `doc_size` (preset values only: `"small"`, `""`,
  `"large"`) and `paragraph_focus` — all existing keys, all also
  written by Settings › Appearance.
- Screen 4 writes no new preference key and needs no
  `PREFS_SCHEMA` change: the pick writes the existing
  `reader.provider` through `pick_provider`, and the credential
  itself goes to the secret store (service `pad.delu.reader`)
  through the same `put_key` and sign-in paths Settings uses. It
  sets no consent answer (see `delu-ai-settings.md` §6).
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
3. `flow_makes_no_ai_call` — start, advance, connect on screen 4
   (a key save; sign-in's OAuth trip is faked and is not a reader
   call), pick on screen 5, skip and finish record zero reader
   calls on the `MockLlm` counter and zero consent prompts.
4. `skip_advances_and_close_finishes_from_every_screen` —
   table-driven over Skip (advances on screens 1–4, finishes on
   screen 5), close, Esc, Start writing and system Back (Compact)
   at each of the five screens: only finish controls write
   `getting_started_seen`; Skip on screens 1–4 leaves it false.
   Screen 4's Skip-without-connecting is test 13.
5. `appearance_picks_write_the_settings_keys` — each screen-5 control
   writes its §7 key with the picker's exact value mapping, and the
   preview state follows (fog on veils the non-caret paragraphs in the
   sample; off clears it at once).
6. `reopen_preselects_current_prefs_and_keeps_seen` — palette
   command and Settings row open at screen 2 with stored values
   selected; with a provider already connected, Continue from
   screen 3 lands on screen 5 (the AI screen is skipped, §5.4);
   closing early leaves `getting_started_seen` true.
7. `consent_hides_the_flow_and_it_resumes_on_the_same_screen` —
   opening the consent sheet mid-flow draws no card; closing it
   redraws the same screen; seen untouched.
8. `card_stays_inside_the_pane_at_1440_1024_and_390` — bounds inside
   the window and clear of top bar, dock and status strip at each
   width; Compact controls ≥ 48 px.
9. `keyboard_only_completion` — focus lands on the primary control;
   Tab order as §6; Enter walks all five screens to Start writing
   (on screen 4, Enter on a row picks it, Enter on Continue
   advances); seen written. Esc from screen 3 also ends it
   (covered in 4).
10. `reduced_motion_draws_every_screen_without_travel` — with the OS
    override on, each screen is at its placed bounds on the first
    frame, no animation frame requested, and the fog preview shows no
    veil while the switch still writes `paragraph_focus`.
11. `dark_and_light_cards_use_theme_tokens` — card fill `Token::Raised`,
    border `Token::Rule2`, in both looks.
12. `ai_step_pick_saves_credential_and_sends_nothing` — picking
    OpenAI on screen 4 and pasting the sample key saves it to the
    (test) secret store and sets `reader.provider`; zero reader
    calls and zero consent prompts are recorded; Continue reaches
    screen 5.
13. `ai_step_skip_advances_without_connecting` — Skip on screen 4
    lands on screen 5 with the provider still the mock, no key
    saved, and `getting_started_seen` still false until a finish
    control writes it.
14. `ai_step_rows_follow_platform` — the web shape has no ChatGPT
    row; an alpha shape shows OpenCode connected with its built-in
    label and no key field; other shapes show the `oc_sk_` field.
15. `consent_still_gates_first_read_after_flow` — after connecting
    on screen 4 and finishing, the first automatic read is held
    and the consent sheet names the provider; Check me opens the
    sheet instead of sending.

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
| 2. Card and tutorial screens | Centred card + Compact sheet from the consent sheet's layer pattern, screens 1–3 with live samples, focus scope, layering under consent | Tests 4, 7, 8, 9, 11 |
| 3. Appearance screen | Screen 5 reusing the Settings segmented/switch/sample components and picker handlers; bundled-only theme thumbs; fog preview | Tests 3, 5 |
| 4. AI screen | Screen 4 reusing Delu AI's connect controls (`delu-ai-settings.md` slices 1–3 land first: shown set, ChatGPT states, OpenCode provider); in-place sign-in/key save, no-send rule, platform row variance, Not-now advance | Tests 12, 13, 14, 15 |
| 5. Remove the joyride | Delete `joyride.rs`, its render tests, anchor cells and `Act::Tour`; retarget the Settings › General row and palette command; update FEATURES/DESIGN pointers | Joyride suites gone, consent/selection/settings/phone suites green; `cargo xtask guard brand` clean |
| 6. QA | Web build in Orca at 1440 and 390 against both mockups; idle-probe spot check (dismissed flow draws nothing, requests no frame; screen 4's waiting state requests none either); reduced-motion walk | This spec's §5–§6 verified by eye and probe |

## 10. Decisions recorded

Owner answers, 13 Dec 2026. Every item below is decided; nothing in
this section is still open.

1. Decided: desktop form is a centred card over a flat scrim (like
   the consent sheet); phone stays a bottom sheet. No full-window
   page.
2. Decided: the appearance screen (screen 5) keeps the four bundled
   themes and no page-width control.
3. Decided: flow copy goes through `tr()` like the rest of the app
   (English ships first through the same path).
4. Decided: no one saw the joyride, so Getting started shows to
   everyone; the mark-and-skip migration is dropped (§5.2, test 2).
5. Decided: reopen entries are the palette command and Settings ›
   General only; no third door from the welcome note.
6. Decided 13 Dec 2026: Skip means the same on every screen — it
   advances, and finishes on screen 5; only the close affordance,
   Esc and system Back leave the whole flow early (§5.2).
7. Decided 13 Dec 2026: reopening with a provider already
   connected skips the AI screen (§5.4).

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
  hold Markdown notes: the helper line ("Pick the folder that holds
  your Markdown (.md) notes. Delupad opens it where it is. Nothing
  is copied." — on a beta first run: "Delupad creates the notes
  folder when you continue. Or pick a folder that already holds your
  Markdown (.md) notes; it opens where it is and nothing is
  copied.") and the picker's own message ("Choose a folder with
  Markdown (.md) notes") both say so.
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
reaches §11.1's choice with nothing created yet.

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
