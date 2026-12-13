# Getting started: a first-run pop-up flow

Status: spec for owner approval, 13 Dec 2026. Replaces the joyride tour
(`docs/plans/joyride.md`, `apps/delu-pad/src/joyride.rs`) once approved; the
joyride stays in the tree until the dev step. Mockup:
[`design/mockup-getting-started.html`](../../design/mockup-getting-started.html).

Owner, 13 Dec 2026: scrap the joyride; a full pop-up "getting started" flow
like other apps; a brief tutorial plus selected appearance settings
(including fog) to customise; measured and controlled, not everything
stuffed in; let the UI do the talking.

## 1. The decision in one page

Four screens, one pop-up, under a minute. No account, no key, no library
choice, no AI call. Every pick applies at once through the same preference
writes Settings already uses, so skipping keeps what was already picked.

| # | Screen | Idea it teaches | Live preview |
|---|---|---|---|
| 1 | Welcome | Delu reads along while you write | The pad mark beside six lines of page, one phrase underlined |
| 2 | Write | The page is blocks; `#` and `/` are the doors | Tappable `#` / `/` chips change the sample page |
| 3 | Delu asks in the margin | The reader underlines and asks; it never writes | A margin card on a dashed underline, your pear fill beside it |
| 4 | Make it yours | Look, page, text size, fog — picked by eye | One sample page re-draws as each control moves |

Controls on every screen: a close affordance, **Not now** (skip, ghost),
**Back** (outline, absent on screen 1) and one primary control — Begin,
Continue, Continue, then **Start writing** on screen 4. Screen 4's primary
label is the exit the whole flow promises: a caret in the open note.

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
it is asked just in time, before anything leaves the device, and this
flow never sends anything, so it never triggers or waits on consent
beyond sitting underneath it (§5).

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

## 3. The four screens

Copy budget, hard limits: title ≤ 6 words; one line ≤ 12 words, only
where the line carries a fact the preview cannot show; ≤ 45 words of
instructional copy in the whole flow. Sample text inside previews does
not count, and stays under 30 words per preview. Tone follows DESIGN.md
§2: sentence case, plain, a little dreamy, no exclamation marks, no
full stop on titles or labels. English only in this flow (open
question 3). The shipped copy is 40 words in total:

| Screen | Title | Line | Why the line earns its place |
|---|---|---|---|
| 1 Welcome | Getting started | Write first. Delu reads along. | The order of operations — writing before reading — is the one fact the cover image only implies |
| 2 Write | This page is yours | `#` makes a heading. `/` makes a block. | The two invisible keystrokes; the preview shows the keys, the line says what they make |
| 3 Delu asks in the margin | Delu asks in the margin | It never writes your words. | Promise 3 (BRIEF §1). The preview shows underlines; it cannot show the absence of a write path |
| 4 Make it yours | Make it yours | Tried here, kept everywhere. Settings keeps every choice. | Picking applies immediately and Settings remains the home — a plumbing fact the controls cannot state |

What each preview shows, and why no more words are needed:

1. **Welcome.** The Delu mark over a small page: six serif lines, one
   phrase dashed-underlined, one glyph in the margin. No feature list.
   The cover's job is a rate, not a syllabus: this is calm, start when
   ready.
2. **Write.** A live sample page. Two chips sit in the sample itself —
   `#` and `/` — and pressing one re-draws the sample (a heading
   appears; the block menu opens a thumb's height). A mono file chip,
   `first-note.md`, sits at the sample's foot: notes are plain files,
   shown, not said. (Phone copy keeps the same words; the `/` chip is
   labelled with a `+` beside it on Compact, because the block handle,
   not the keyboard, is the phone's menu key — the one copy split,
   justified by input, as in the joyride.)
3. **Delu asks in the margin.** One paragraph, two marks: your words
   carry a pear fill, Delu's question hangs on a dashed underline with
   its card in the margin — kind label, one question, and the three
   action chips (Fair point, Dismiss, Argue back) drawn as they ship.
   Tapping Fair point in the sample ticks and closes the card, still
   inside the sample. Typeface tells you who is speaking (DESIGN.md
   §1): the question is sans, your text serif, even here.
4. **Make it yours.** §4.

There is no final "that's everything" screen. Screen 4's primary
control, **Start writing**, is the ending.

## 4. The appearance screen

One screen, four groups, one sample page that re-draws live. Browsing
is free order: any control can move any number of times; every move
writes its preference at once through the existing Settings handlers
(`set_pref` paths in `settings.rs`), so the app behind the pop-up and
the preview agree, and Not now keeps whatever was picked.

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
the just-in-time consent sheet own both); voice, sync, import, reader
schedule and provider/key setup (each has a just-in-time moment of its
own, and none of them is needed to write the first line).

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
  panel, drawer, sheet or note, calls no provider live or mock, and
  writes nothing except the preferences in §4 and §7.
- **It never blocks writing.** There is no required step: Not now, the
  close affordance, Esc and system Back all leave the flow from any
  screen, landing in the editor with the caret where it was. No
  account, key, provider or folder choice stands between first launch
  and the first typed word. What the flow demos lives in its own
  sample page; it never edits, selects in or borrows the user's note
  (the joyride's temporary-selection machinery is not carried over).

### 5.2 Skip, finish, resume, reopen

- **Finish** (Start writing on screen 4) and **skip** (Not now, close,
  Esc, system Back, from any screen) both write
  `getting_started_seen = true` at the moment of the press. Already-made
  appearance picks stay made (§4). Nothing else writes it: a crash or
  window close mid-flow leaves it false.
- **Not resumable.** A mid-flow quit restarts at Welcome next launch.
  Four screens are cheaper than resume state, and a restarted flow
  preselects the current stored preferences, so nothing picked is lost
  or mis-shown.
- **Reopen** later, starting at screen 2 (Write) with current
  preferences preselected: the palette command **Getting started**
  (no key caps; a command with no binding shows none, the existing
  palette rule) and a **Getting started** row in Settings › General,
  replacing the joyride's "Take the tour" row and command. Reopening
  never clears `getting_started_seen`; closing a reopened flow by any
  route simply closes it.
- **Existing users** who finished or skipped the joyride
  (`joyride_seen == true`) are marked `getting_started_seen` on first
  load of the new build and never see the flow uninvited. Users who
  never saw the joyride get the flow once, in place of the tour.

### 5.3 Phone and desktop

Width classes and input mode follow design-notes §11.1 as implemented
(Compact under 600, medium to 1000, docked above); the flow reads the
same layout the shell already resolved, adding no threshold.

| | Desktop / docked | Medium | Compact (phone) |
|---|---|---|---|
| Form | Centred card, ≤ 720 px wide, pop shadow, radius 10–14 | Centred card, ≤ 640 px | Bottom sheet, top radius 22, max 92% of viewport height |
| Screen 4 layout | Controls left, sample page right | Sample on top, controls below | Sample on top, controls below, sheet scrolls |
| Controls | 28 px pointer height | 44 px touch rows | 48 px hit rows |
| Key hints | Palette key via `shortcuts::hint` where shown | Same | None shown; tap wording (`+` chip, §3) |
| Back | Esc closes (skip semantics) | Esc | System Back closes, same semantics |

Screens 1–3 previews centre under the title at every width; only
screen 4 uses the two-column arrangement, and only where it fits.

## 6. Motion, accessibility, cost

- **Motion.** Arrival is the one `--dur-long` (400 ms) fade with a
  small translate, the first-run token DESIGN.md §9 already blesses;
  leaving is the 120 ms exit fade; step changes are opacity-only
  crossfades. Reduced motion (OS override, Motion Off, Paper mode
  stillness) draws every state instantly and requests no frame.
  Nothing loops, pulses or blinks; the samples hold still at rest.
  Fog obeys its shipped rule: no veil under Motion Off or reduced
  motion, in the preview exactly as in the editor.
- **Keyboard.** The card holds focus in a `focus::Scope` (the consent
  pattern): Tab order is close, Back, primary — and the segmented
  groups and switch on screen 4 in reading order — with focus landing
  on the primary control at open, so Enter advances unaided. Esc
  closes; arrow keys work inside the segmented controls through the
  existing component. Keyboard-only completion is a tested path (§8);
  a pointer is never required and hover is never the only way in.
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
  reaching screen 4, as the Settings picker already does, and user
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
  existing default changes in this flow — every screen-4 control
  writes the value it already defaults to in Settings. If the dev step
  changes any existing default, it bumps `PREFS_SCHEMA` and adds the
  `migrate_prefs` step then, per the rule.
- Screen 4 writes only `appearance`, `theme` (with `feishu` via the
  picker handler), `doc_size` (preset values only: `"small"`, `""`,
  `"large"`) and `paragraph_focus` — all existing keys, all also
  written by Settings › Appearance.
- Migration for existing users (§5.2) is a read of the still-stored
  `joyride_seen` at load: `joyride_seen && !getting_started_seen`
  writes `getting_started_seen = true` once. The dev step decides
  whether `joyride_seen` remains as a dead field for one release or is
  removed with the tour; nothing new writes it.

## 8. Tests (replacing the joyride render tests)

Written next to the code (`#[cfg(test)]` in `getting_started.rs`) and
in `app/render_tests/`, following the consent patterns the joyride
tests used (`draw`, `debug_bounds`, `assert_inside`). The joyride
render-test file is deleted with the tour; the consent and
selection-bar suites must stay green untouched.

1. `getting_started_seen_defaults_false_and_round_trips` — fresh
   preferences are unseen; the flag survives a save/load.
2. `joyride_seen_marks_getting_started_seen` — a stored
   `joyride_seen = true` yields seen, writes the new key once, and the
   flow never opens.
3. `flow_makes_no_ai_call` — start, advance, pick on screen 4, skip
   and finish record zero calls on the `MockLlm` counter and zero
   consent prompts.
4. `skip_and_done_write_seen_from_every_screen` — table-driven over
   Not now, close, Esc and Start writing at each of the four screens;
   system Back on Compact included.
5. `appearance_picks_write_the_settings_keys` — each screen-4 control
   writes its §7 key with the picker's exact value mapping, and the
   preview state follows (fog on veils the non-caret paragraphs in the
   sample; off clears it at once).
6. `reopen_preselects_current_prefs_and_keeps_seen` — palette command
   and Settings row open at screen 2 with stored values selected;
   closing early leaves `getting_started_seen` true.
7. `consent_hides_the_flow_and_it_resumes_on_the_same_screen` —
   opening the consent sheet mid-flow draws no card; closing it
   redraws the same screen; seen untouched.
8. `card_stays_inside_the_pane_at_1440_1024_and_390` — bounds inside
   the window and clear of top bar, dock and status strip at each
   width; Compact controls ≥ 48 px.
9. `keyboard_only_completion` — focus lands on the primary control;
   Tab order as §6; Enter walks all four screens to Start writing;
   seen written. Esc from screen 3 also ends it (covered in 4).
10. `reduced_motion_draws_every_screen_without_travel` — with the OS
    override on, each screen is at its placed bounds on the first
    frame, no animation frame requested, and the fog preview shows no
    veil while the switch still writes `paragraph_focus`.
11. `dark_and_light_cards_use_theme_tokens` — card fill `Token::Raised`,
    border `Token::Rule2`, in both looks.

Scoped checks per slice: `cargo clippy -p delu-pad --all-targets --
-D warnings`, `cargo test -p delu-pad getting_started`, plus the
consent, selection-bar, settings-appearance and phone render tests.

## 9. Dev slices after approval

Half a day each; each ends green on its named tests. The joyride's
placement and anchor machinery is deleted, not adapted — a centred
pop-up needs none of it.

| Slice | Work | Acceptance |
|---|---|---|
| 1. State, prefs, entries | `getting_started_seen`, the joyride_seen migration, per-window flow state, palette command and Settings row wired to open/close with no drawing yet | Tests 1, 2, 6 (state half) |
| 2. Card and tutorial screens | Centred card + Compact sheet from the consent sheet's layer pattern, screens 1–3 with live samples, focus scope, layering under consent | Tests 4, 7, 8, 9, 11 |
| 3. Appearance screen | Screen 4 reusing the Settings segmented/switch/sample components and picker handlers; bundled-only theme thumbs; fog preview | Tests 3, 5 |
| 4. Remove the joyride | Delete `joyride.rs`, its render tests, anchor cells and `Act::Tour`; retarget the Settings › General row and palette command; update FEATURES/DESIGN pointers | Joyride suites gone, consent/selection/settings/phone suites green; `cargo xtask guard brand` clean |
| 5. QA | Web build in Orca at 1440 and 390 against the mockup; idle-probe spot check (dismissed flow draws nothing, requests no frame); reduced-motion walk | This spec's §5–§6 verified by eye and probe |

## 10. Open questions for the owner

1. Desktop form: centred card over a flat scrim (chosen, like the
   consent sheet) — or a full-window page like settings apps use?
2. Screen 4 swaps page width out entirely for the four bundled page
   themes. Would you rather width (Standard / Wide / Full) appear and
   one theme go?
3. English only for the flow, though the app is bilingual elsewhere —
   acceptable for v1, localised later through `tr()`, or bilingual
   from the start?
4. Users who saw the joyride are skipped silently (§5.2). Prefer a
   one-time offer of the new flow instead?
5. Reopen entries are the palette command and Settings › General. Add
   the welcome note ("Start here") as a third door, or keep two?
