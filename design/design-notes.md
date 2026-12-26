# Delupad: design notes

Rationale for `mockup.html` and the PNGs beside it. Working name; nothing here depends on it.

Brief as I read it: the audience is people who write to think (essayists, researchers, students, engineers with a notes habit). The one job is getting words down, then being challenged on them. The tone is soft and playful on the surface, exact underneath.

## 1. Direction

**A paper pad with one highlighter, and Delu, who reads along and writes only in the margin.**

Three rules carry the whole design:

1. **Typeface tells you who is speaking.** Serif is the writer. Sans is the app and the AI. Mono is the file. The AI never speaks in serif, so its words cannot be mistaken for prose even in a screenshot.
2. **Fill is yours, underline is the reader's.** The writer highlights with a filled marker. The AI may only underline. Accepting a note never inserts text.
3. **Paper and ink do the work; colour is a signal.** Warm neutrals everywhere. One brand colour (pear highlighter). Five annotation hues that appear only as an underline, a 20 px glyph tile and a label.

Why this and not a chat sidebar: a chat panel invites the AI to write. Marginalia invites it to object. The fun comes from stationery (the highlighter, the Delu mark, a one-colour dog-ear pad with shut eyes and a small round mouth, for the reader, a wavy "spellcheck for logic" underline, labels like *Fair point* and *Argue back*), not from gradients or motion, which keeps it cheap to render.

## 2. Type

| Role | Face | Used for |
| --- | --- | --- |
| Prose | Newsreader 400 (370 in dark), italic for the writer's own margin notes | Body text, to-dos, callouts, quoted earlier notes |
| UI and headings | Bricolage Grotesque 500 to 750 | Titles, headings, chrome, menus, every AI word |
| Machine | Geist Mono 400/500 | Paths, key caps, Markdown syntax hints, model ids, frontmatter chips |

All three are OFL, so they can be bundled. Editor typeface should be a user setting (serif, sans, mono); the rule "AI never uses the prose face" must survive that choice.

Scale (desktop px): 11 micro, 13 UI, 13.5 margin note, 20 prose at 1.55 line height, 24 H2, 38 title. Phone: 17.5 prose, 21 H2, 29 title. Tablet: 19 prose, 23 H2, 34 title (§11.2). Measure is 620 px, about 70 characters. Headings are roman, tracking -0.02 to -0.03 em. Prose uses old-style figures; mono columns use tabular.

## 3. Colour tokens

Anchor hue 85 (warm). No pure black or white. Two exceptions: the paper set of Paper mode (black on white) and the black dark style. Hue stays fixed between themes; only lightness and chroma move. Dark elevation is a lighter surface, never a glow. Hex values are sRGB conversions for native code.

| Token | Role | Light | Dark | Paper | Black |
| --- | --- | --- | --- | --- | --- |
| `--paper` | Editor surface | `oklch(97.5% 0.008 85)` `#f9f6f1` | `oklch(18.5% 0.008 80)` `#15120f` | `#ffffff` | `#000000` |
| `--paper-2` | Sidebar, status strips | `oklch(95% 0.010 85)` `#f1eee7` | `oklch(15.5% 0.008 80)` `#0e0c08` | `#ffffff` | `#000000` |
| `--paper-3` | Hover, selected row, wikilink chip | `oklch(91.6% 0.013 85)` `#e7e3da` | `oklch(28.5% 0.010 80)` `#2d2a25` | `#ececec` | Dark |
| `--well` | Callout, quoted earlier note | `oklch(95% 0.010 85)` `#f1eee7` | `oklch(22.5% 0.010 80)` `#1e1b17` | `#ffffff` | Dark |
| `--raised` | Popovers, open note, inputs | `oklch(99% 0.005 85)` `#fdfcf8` | `oklch(22.5% 0.010 80)` `#1e1b17` | `#ffffff` | Dark |
| `--rule` | Hairline dividers | `oklch(89% 0.012 85)` `#dedad2` | `oklch(26.5% 0.010 80)` `#282520` | `#999999` | Dark |
| `--rule-2` | Borders of buttons and popovers | `oklch(80% 0.014 85)` `#c2bdb4` | `oklch(36% 0.012 80)` `#403d36` | `#767676` | Dark |
| `--rule-3` | Borders that identify a control (inputs, switch track) | `oklch(62.5% 0.014 82)` `#8c877e` | `oklch(52% 0.012 80)` `#6d6861` | `#000000` | Dark |
| `--ink` | Text, primary button fill | `oklch(21% 0.012 70)` `#1c1712` | `oklch(93% 0.008 85)` `#eae7e2` | `#000000` | Dark |
| `--ink-2` | Secondary text, margin-note body | `oklch(37% 0.012 70)` `#443f39` | `oklch(80% 0.008 85)` `#c0bdb8` | `#000000` | Dark |
| `--ink-3` | Meta text, icons, placeholders | `oklch(49.5% 0.012 75)` `#66615a` | `oklch(66% 0.010 85)` `#95928b` | `#555555` | Dark |
| `--ink-4` | Disabled and decorative only | `oklch(68% 0.012 80)` `#9c9890` | `oklch(48% 0.010 85)` `#605d57` | `#767676` | Dark |
| `--hl` | Brand highlighter: logo, Check me, callout glyph | `oklch(91% 0.17 108)` `#ede94e` | `oklch(88% 0.16 108)` `#e2df50` | `#000000` | Dark |
| `--hl-edge` | Highlighter border and hover | `oklch(80% 0.17 108)` `#c9c510` | `oklch(88% 0.16 108)` `#e2df50` | `#000000` | Dark |
| `--hl-mark` | The writer’s highlight fill in text | `oklch(92.5% 0.14 106)` `#f3ec76` | `oklch(44% 0.095 108)` `#585600` | `#e0e0e0` | Dark |
| `--hl-ink` | Text on highlighter | `oklch(27% 0.05 108)` `#292807` | `oklch(24% 0.05 108)` `#222101` | `#ffffff` | Dark |
| `--caret` | Text caret | `oklch(21% 0.012 70)` `#1c1712` | `oklch(88% 0.16 108)` `#e2df50` | `#000000` | Dark |
| `--sel` | Text selection, neutral. Never pear: pear means highlighted | `oklch(86% 0.022 85)` `#d8d0c1` | `oklch(35% 0.018 80)` `#403a30` | `#bdbdbd` | Dark |
| `--focus` | Focus ring | `oklch(21% 0.012 70)` `#1c1712` | `oklch(88% 0.16 108)` `#e2df50` | `#000000` | Dark |
| destructive | Delete actions only (no mockup uses it) | `oklch(57.7% 0.245 27.3)` `#e7000b` | `oklch(70.4% 0.191 22.2)` `#ff6467` | `#b00020` | Dark |
| link | Links in prose (wikilinks stay a `--paper-3` chip in ink) | `oklch(42% 0.11 108)` `#545000` | pear, same as `--hl` | `#000000` | Dark |

Annotation kinds. Each has three steps: line (underline, glyph), tint (glyph tile, active anchor background), ink (label text).

| Kind | Underline | Glyph | Hue | Light line / tint / ink | Dark line / tint / ink |
| --- | --- | --- | --- | --- | --- |
| Counterpoint | solid 2 px | opposing arrows | 240 azure | `#007cbd` / `#ddf0fe` / `#004776` | `#5cb4ef` / `#0f293a` / `#9ed5fd` |
| Strongest opposing view | dotted 2.5 px | diamond | 158 green | `#048b56` / `#dbf4e4` / `#004b2a` | `#61c28e` / `#142c1f` / `#9be0b7` |
| Fallacy (named) | wavy 1.5 px | wave | 30 vermilion | `#da4433` / `#ffe6e2` / `#8d1c11` | `#f87966` / `#3b1c17` / `#febbaf` |
| Unstated assumption | dashed 2 px | dashed circle | 62 amber | `#d27908` / `#fee9d0` / `#713a00` | `#eea753` / `#37240e` / `#f9cb92` |
| Contradicts an earlier note | double 1.5 px | not-equal | 330 plum | `#a53d9f` / `#f9e6f7` / `#6b1f68` | `#dc82d4` / `#351c33` / `#f0bfea` |

Measured WCAG contrast: ink on paper 16.5:1 (dark 15.2:1); ink-2 on paper 9.7:1 (10.0:1); ink-3 on paper 5.7:1 (6.0:1); ink-3 on paper-3 4.8:1 (5.3:1); highlighter text 11.7:1; rule-3 on paper 3.3:1 (3.4:1); weakest underline, amber on paper, 3.0:1 (9.1:1); kind label text is at least 8.5:1. Colour is never the only signal: every kind also differs by underline style, glyph and written label.

Status is not a colour. "Connected" and "Key works" in Settings are ink with the check icon, and a neutral state such as a local provider's "3 models" or "reader idle" is a 6 px `--ink-4` dot beside its text. Green stays what it is in the table above, the steelman hue, and is not used for "on", "ok" or "connected" (owner decision, 4 Dec 2026).

## 4. Space, radius, elevation

- Spacing: 4 pt scale, 4 / 8 / 12 / 16 / 24 / 32 / 48 / 72.
- Radius: 4 (key caps, anchors), 6 (buttons, rows, glyph tiles), 10 (callouts, menus, open note), 14 (palette), 22 (phone sheet top), pill for phone dock controls. Window corners follow the OS.
- Elevation: two levels only. A 1 px border plus a whisper shadow for the open note; one soft shadow for transient popovers (palette, menus, sheet, dragged block). Nothing else casts a shadow.
- Desktop anatomy at 1440: sidebar 248, block handle gutter 64, text 620, gap 52, margin 340. Top bar 44, status bar 28. In focus mode the margin collapses to a 40 px glyph gutter. Narrower windows follow the breakpoints in §11.1.

## 5. Annotation system

**Anatomy.** A note is a kind glyph, a kind label (plus the named fallacy where relevant), one to four lines of sans text, and for contradictions a quoted line from the earlier note with its title and date. Closed notes are plain text in the margin with no box. Exactly one note can be open; it becomes a raised card with a 2 px leader line in its hue, and its anchor gets the tint.

**Anchoring.** The anchor is the exact span, drawn as an underline in the kind's style. The note sits at the top of the block that contains the anchor; when notes collide, later ones are pushed down and keep their leader. Store each anchor as block id plus a text-quote selector (exact text with a little prefix and suffix) so it survives edits elsewhere and edits made by other tools. If the anchored text changes, the note turns grey ("text changed") and is dropped at the next read unless pinned.

**Storage.** Notes, replies and the writer's highlights live in a sidecar next to the vault (for example `.delu/margin/<note-id>.json`), never in the Markdown body. The `.md` file stays clean for other tools.

**Actions** (open note, or the mobile sheet):

| Action | Label | Key | Effect |
| --- | --- | --- | --- |
| Accept | Fair point | A | Note closes to a small tick in the margin and joins the note's *open points* list (count in the top bar). It clears when the anchored text is revised. Nothing is written into the body. |
| Dismiss | Dismiss | D | Gone at once, with undo for 8 s. That anchor and kind are not raised again. A second dismissal of the same kind offers "fewer like this". |
| Reply | Argue back | R | Opens a thread under the note. The writer types in serif, the reader answers in sans, and it answers with questions and objections, not replacement sentences. |
| Pin | pin icon | P | Stays visible in focus mode and survives re-reads. |

**How it avoids nagging.**

- It never reads mid-sentence. A read starts only at a boundary: paragraph finished and typing paused, the timer while idle, or *Check me* (Cmd+Enter).
- Budget: one note per paragraph, three per read by default. "Nothing to add" is a normal result and shows nothing in the margin. After *Check me* the top bar says "nothing new" until the note changes or the next check; after a read of its own, for a few seconds.
- Notes arrive closed and silent. No badge, sound, toast or count animation; the underline simply appears.
- No scores, streaks or "issues found" totals. The top bar states facts: how far it read, how many notes, how many open points.
- Focus mode (Cmd+.) hides the sidebar, all underlines and all notes except pinned glyphs.
- On battery the default drops to on-demand only. Each kind can be switched off in settings.

**Room to grow.** Kinds are data: a kind is an id, label, hue triple, underline style and glyph. New kinds, or a different reader persona, slot in without layout changes. The reader's schedule is chosen in Settings › Delu AI (its one home) and by the palette commands; the top-bar status names a non-default choice and is silent at the default.

## 6. Motion

The motion system has its own file: [motion.md](motion.md), with the interactive prototype [mockup-motion.html](mockup-motion.html). In short:

- Durations: 90 ms (press, hover colour), 120 ms (leaving), 160 ms (menus, switches), 240 ms (cards, palette, sheet, toast), 400 ms (focus mode, theme). Ease-out on entry, ease-in on exit.
- Opacity and a translate of 4 to 16 px. Panels and text never overshoot; small marks pop on a spring; Delu and the pear button hop. No layout animation; an opening note pushes neighbours instantly.
- Focus rings appear instantly. New underlines are drawn along their words over 240 ms, once.
- Delu, the pad in the sidebar, reacts to what the writer does, in short rate-limited moments.
- The reader's working state is a text change in the status bar ("reading paragraph 6"), not a spinner or pulse. Nothing loops and nothing moves at rest.
- Reduced motion: fades only.

## 7. Keyboard model

Everything is reachable without the pointer, and every palette row shows its shortcut. Cmd is Ctrl on Windows and Linux.

| Keys | Action |
| --- | --- |
| Cmd+K | Palette: notes, commands, blocks. Prefix `>` commands, `#` tags |
| / at line start | Slash menu. Typing the Markdown itself (`#`, `-`, `- [ ]`, `>`, three backticks) converts with no menu |
| [[ | Link autocomplete |
| Cmd+/ | Turn block into another kind |
| Alt+Up / Alt+Down | Move block |
| Tab / Shift+Tab | Nest, un-nest |
| Cmd+Enter | Check me |
| Alt+] / Alt+[ | Next, previous margin note (opens it; the caret stays put) |
| A, D, R, P | Fair point, dismiss, argue back, pin (while a note is open) |
| Esc | Close the top transient layer, then return to the caret |
| Cmd+. , Cmd+\ , Cmd+, | Focus mode, sidebar, settings |

## 8. Desktop to mobile

Superseded by §11, "Responsive and touch". The earlier plan was a phone companion with a reduced feature set; phones and tablets now get the whole app. The mapping table that lived here is replaced by §11.3.

## 9. Notes for the native build (GPUI on desktop)

- **No blur, no translucency.** Every surface is opaque. The palette scrim is a flat tint. Window vibrancy differs per platform and compositor, so the design does not use it.
- **No gradients, no glows, one shadow recipe.** Shadows appear only on transient layers, so idle frames draw flat quads and text.
- **Nothing animates at rest.** GPUI animations request a new frame on every tick while they run, so a looping indicator keeps the GPU awake. The only periodic repaint allowed is the caret blink; stop it after a few seconds idle and when the window is inactive.
- **Underlines.** GPUI's `UnderlineStyle` has thickness, colour and a `wavy` flag (checked against docs.rs, December 2026). Solid and wavy are free. Dashed, dotted and double need a small custom paint pass over the shaped line's runs. If that is not worth it at first, ship solid plus wavy and rely on glyph and hue for the rest.
- **Highlights and tints** are background quads behind text runs with a 3 px radius. No blend modes.
- **Icons** are one monochrome 16 px set at 1.5 px stroke, tinted with the text colour. The five kind glyphs belong to the same set.
- **Fonts.** Ship static instances, not full variable files (Bricolage 500/650/750, Newsreader 400, 400 italic, 600, 600 italic, Geist Mono 400/500), Latin subset, with system fallback for other scripts. This keeps startup and memory low and avoids uneven variable-axis support across platform text stacks.
- **Colour.** Tokens are authored in OKLCH; use the sRGB hex values above. Keep the token names so themes stay a table swap.
- **Lists.** Virtualise blocks. Lay out margin notes only for visible blocks and resolve anchors lazily.
- **AI work stays off the UI thread** and is debounced. Never start a read from a keystroke handler. Respect OS low-power mode as on-demand only.
- **Keys** go to the system keychain (Keychain, Credential Manager, Secret Service). The settings copy promises this.
- **Hover is never the only way in.** Block handles appear on hover, but every handle action has a key and a palette entry.

## 10. Files and caveats

- `mockup.html`: all frames, light and dark, one file, no scripts needed to read it (a small script flips themes). Web fonts load from Google Fonts; without network it falls back to system faces.
- `desktop-main.png`, `desktop-palette.png`, `desktop-blocks.png` (slash menu and block drag), `settings.png`, `dark.png`, `focus.png`: rendered at 2x with headless Chromium. To re-render one frame: `chrome-headless-shell --headless --force-device-scale-factor=2 --window-size=1488,1148 --screenshot=desktop-main.png "mockup.html?shot=desktop-main"` (window size is the frame plus 48).
- `settings-general.png`, `settings-editor.png`, `settings-appearance.png`: the settings page pane on its own, 964 × 776 (the 1180 × 820 window less the 216 section column and the 44 top bar), so they show rows and not chrome. Same command with `--window-size=1012,824` and `?shot=settings-general`. Rules in DESIGN.md §7, Settings rows.
- `mockup-mobile.html`: the same app on a phone and a tablet in both orientations, with the same essay and library. Its PNG frames are not kept in git; render the ones you need (§11.14). See §11.14.
- Sample content is illustrative. Model ids, note counts and dates are placeholders. The essay is a draft with deliberate flaws for the reader to catch.
- Hallmark was used for the rules (OKLCH tokens, tinted neutrals, three faces, roman headings, restrained motion, no fabricated marketing claims). Two deliberate departures: window and phone frames are drawn because the brief asks for realistic frames, kept neutral (grey window controls, no notch); and the five annotation hues exceed "one accent" because they encode data, each confined to an underline, a glyph and a label. No `.hallmark/log.json` or root `tokens.css` was written, because the brief limits output to this folder; the token tables above stand in for it.

## 11. Responsive and touch

Frames: `mockup-mobile.html` (PNGs are rendered on demand into `design/mobile/`, which git ignores). The "mobile companion" is gone. Phones and tablets, in a mobile browser and native on Android, get the whole app: library, folders, search and palette, backlinks, the block editor, your highlights and margin notes, the detached list, every reader kind and action, triggers, Check me, focus mode, dark theme and the Bring-your-own-key settings. Nothing in this section removes a feature; it only moves it.

Two things decide the layout, and they are independent:

- **Width class** decides how many panes there are and where the margin goes.
- **Input mode** (touch, pointer, hardware keyboard) decides target sizes, hover behaviour and whether shortcut hints show. A landscape tablet is wide and touch at once, so touch metrics never follow width.

### 11.1 Breakpoints

Measured on the window's logical width, re-read on every resize and rotation, with 20 px of hysteresis so a window dragged across a boundary does not flicker.

| Class | Width | Panes | Library | Margin | A note opens as |
| --- | --- | --- | --- | --- | --- |
| Compact | under 600 | 1 | Its own screen; the note pushes over it | 32 px glyph gutter | Bottom sheet |
| Medium | 600 to 999 | 1 | 320 px drawer over the page, flat scrim | 44 px glyph gutter | Card in the flow, under its paragraph |
| Expanded | 1000 to 1323 | Editor plus one side pane | Pinned 280 px, or closed | 280 to 340 px column when the library is closed; glyph gutter when it is pinned | Margin card (column) or in-flow card (gutter) |
| Wide | 1324 and up | 3 | Pinned 248 px | 340 px column | Margin card, as in §5 |

1324 is the sum of the desktop anatomy in §4 (248 + 64 + 620 + 52 + 340). Below it one side pane has to give, and the rule is: the measure never shrinks to make room for chrome. A window shorter than 500 px (a phone on its side) keeps its width class but hides the dock and status strip and uses the tile-row slash menu.

Reference sizes: phone portrait 390 × 844 is compact, tablet portrait 820 × 1180 is medium, tablet landscape 1180 × 820 is expanded.

**Owner's change (6 Dec 2026).** The GPUI build uses two thresholds, 600 and 1000 (phone,
overlay, docked), and the margin column is a measured fit on the page pane (at least 1028 px),
not a 1324 class. Type and target sizes come from the input mode, as §11.12 asks: the sidebar
and every bar have one type with a mouse (13) and one with a finger (14.5), at every width
above the phone. The tables above remain the per-device design; see
the chrome and breakpoints plan (kept by the maintainers).

### 11.2 Layout per size (logical px)

| | Phone 390 | Tablet portrait 820 | Tablet landscape 1180 |
| --- | --- | --- | --- |
| Columns | handle 32, text 326, glyphs 32 | pad 50, handle 48, text 620, gap 8, glyphs 44, pad 50 | pad 56, handle 48, text 620, gap 44, margin 340, pad 72 |
| Fluid rule | text = width − 64 | text = clamp(440, width − 132, 620), centred | text 540 to 620, gap 32 to 52, margin 280 to 340 |
| Top bar | 48: back, folder, reader chip (only while the dock is away), more | 56: sidebar, title, reader status, Check me, new note pen (drawer shut), more | Same, with the folder crumb and "read to ¶5"; the pen goes when the sidebar is pinned |
| Bottom | Dock: 48 controls (search, notes pill, new note pen, Check me), 8 above, safe area below | Status strip 28 plus safe area | Status strip 28 plus safe area |
| Prose | 17.5 / 1.52 | 19 / 1.55 | 19 / 1.55 |
| H2, title | 21, 29 | 23, 34 | 23, 34 |
| UI text | 15 to 15.5 | 14.5 | 14.5 |
| Note text | 15.5 in the sheet | 15.5 in the card | 14 in the margin |
| Smallest text | 11.5 mono | 11.5 mono | 11.5 mono |

Other fixed sizes: keyboard toolbar 48; docked slash list 226 (four and a half rows of 44, so the cut row says "scroll"); slash tile row 56; selection bar 48 high, radius 14; sheet top radius 22; palette 640 wide (680 on landscape), 72 from the top; drawer 320.

### 11.3 Where each desktop element goes

| Desktop | Compact | Medium | Expanded |
| --- | --- | --- | --- |
| Sidebar: vault, New note, Today, Inbox, Pinned, Graph, folders | Library screen, 48 px rows, note rows show "edited" and note counts | Drawer, 44 px rows | Pinned, 28 px rows |
| Sidebar search field | Field at the top of the library; search button in the dock | In the drawer | In the sidebar |
| "Links" (linked notes) | A short strip at the end of the note | End of the note, and in the drawer | In the Connections list |
| Settings gear | Library header | Drawer foot | Sidebar foot |
| New note | Labelled pill in the library foot; pen in the open note's dock | First quick row in the drawer (44 px rows); pen and words (ghost) in the top bar when the drawer is shut, folding to the pen | First quick row under the search field (28 px rows); pen and words (ghost) in the top bar when the sidebar is shut, folding to the pen |
| Breadcrumb | Back chevron and folder name | Note title | Folder and title |
| Reader status text | Reader sheet; the dock pill shows the count and, while it works, "reading ¶6" | Top bar, short form, and status strip | Top bar and status strip |
| Reader schedule | Settings › Delu AI and the palette commands; the consent sheet asks once | Same | Same |
| Check me | Dock; on the toolbar while the keyboard is up | Top bar; on the toolbar while the keyboard is up | Top bar |
| Margin notes, closed | Glyphs in the gutter | Glyphs in the gutter | Marginalia text |
| Open note card | Sheet | In-flow card | Margin card |
| Note 2 of 4, next and previous | Glyph tabs in the sheet | Counter in the card; tap another glyph | Counter; Alt+] and Alt+[ |
| Argue-back thread | Sheet grows to full height on the keyboard | Inside the card | Inside the card |
| Contradiction quote | Stacked: quote, then the reader | Two wells side by side: this draft, the earlier note | Quote in the card |
| Detached list, open points, all notes | Reader sheet | Same panel, dropped from the reader status | Same panel |
| Block handle (hover) | Handle on the block that holds the caret | Same | Same; hover as well when a pointer is present |
| Slash menu | List docked on the toolbar | Popover at the caret | Popover; tile row when under 320 px is free |
| Palette | Full screen, prefix chips on the keyboard | Centred, 640 | Centred, 680, with the key-hint footer |
| Settings | Pushed screens, one column, providers as a 2 × 3 grid | Full page with back, two columns (292 + rest) | Section list 248 plus two columns |
| Status bar | Removed; path and word count live in the note's "more" menu | Kept, hidden while the keyboard is up | Kept |
| Focus mode | Bars, dock and underlines hide; a "Focus ×" chip is the exit | Same, with the pinned count | Same; chip shows Cmd+. when a keyboard is attached |

**New note, always in sight (§11.3 row).** One form per layout state, never two. With a sidebar beside the page it is the first quick row under the search field, above Today: the same row component and grid as Today, Inbox and Graph (28 high, radius 6, the same icon column, label left, its ⌘N hint at the right in the same mono style as Graph's), so the sidebar has one box, not two competing ones. It is an action, not a page: no border and no fill at rest, set apart by ink text at 600 with an ink pen, and it never takes the selected fill. In the tablet drawer it is the same row at that drawer's touch height (44). With no sidebar beside it, the top bar carries the pen with its words as the design's ghost button (28 high, 12.5/600) while there is room and folds to the 28 square pen alone before Check me, Links or search give way; there the pen stands down on an empty folder, whose centred block owns the page (focused primary, empty-states). On the phone the library footer's labelled pill and the open note's dock pen are the one-tap paths (the dock, not the top bar, so the folder title keeps its whole width at 360). Never the pear accent: Check me stays the one filled button. Every form runs the ⌘N action itself (`new_doc`), so it creates where ⌘N does (the open folder page, or beside the open note), opens the note and puts the caret in its title. The target folder is never in the label -- a long name would not fit, and the row must not move -- the tooltip names it ("New note in Essays") whenever ⌘N would not create at the top level. The sidebar row is always there, empty folder included, so no row ever moves. Every form is Tab reachable through the shared focus path, ring and all.

Hallmark (component scope; DESIGN.md tokens win over the skill's defaults): slop test -- one box, one grid, shared with the row's neighbours (no second bordered box competing with the search field); the label is plain "New note" (no sentence, the folder in the tooltip); one icon set and stroke (the neighbours' 16 px glyphs); tokens only, no new colours; clickable text never wraps (the row's label truncates on its one line); the focus ring appears instantly under keyboard modality (shared focus path, no fade). Interaction states -- default: ink 600 on the sidebar paper, no fill; hover: the rows' paper-3 fill at 60%; focus-visible: the shared 2 px ring outside the row corners; active: the shared row path (no separate pressed paint, as with Today and Graph; the press lands and the note opens at once); disabled, loading, error, success: not applicable -- creation is synchronous and local with no interim state, and its result (the new note, caret in its title) is visible immediately, so no spinner and no toast. Contrast: ink on the sidebar paper and the ring colour against it are the locked tokens' own pairs, unchanged.

### 11.4 Where the margin goes

The underline is the constant: it is in the text at every size, so the reader's presence never depends on a panel being open. What changes is where the words are.

- **Column** (1000 and up, library closed): marginalia, as on desktop.
- **Gutter** (everything narrower, and expanded with the library pinned): one kind glyph per note at the top of its block, 26 px tile, 48 px hit area. Your own notes show the pear tile.
- **Sheet** (compact): tapping a glyph or an underline raises a sheet and scrolls the sentence to sit just above it. Glyph tabs across the top of the sheet move between notes. The sheet has two heights: content height (never more than 60 % of the viewport) and full height, which it takes when Argue back opens the keyboard. At full height the anchored sentence is pinned as the first line of the sheet, still underlined in its kind.
- **In-flow card** (medium, and gutter mode on expanded): the card is inserted under the block that holds the anchor, across the text column and the gutter, and pushes later blocks down at once. A 2 px leader in the kind's hue runs from the glyph to the card. Nothing covers the text, the keyboard can be up while you reply, and for GPUI it is one more row in the block list instead of an overlay. This is also the answer for narrow desktop windows, which §4 left open.

Considered and dropped: inline chips after the sentence (they put reader words inside the prose line, which breaks "the reader only underlines"); a right-hand slide-over on tablet portrait (it covers 240 px of a 620 px measure); a sheet on tablets (a full-width sheet on an 820 px screen hides the paragraph it is about).

### 11.5 Touch targets

- Hit area 48 × 48 logical px minimum for anything tappable, with 8 px between neighbouring hit areas. Drawn size is usually 44 (buttons, toolbar keys, sidebar rows on tablets); the hit area extends past the drawn edge. 48 rather than 44 because Android's guidance is 48 dp and one number for both platforms is simpler.
- Small marks keep their size and get a large hit area: gutter glyph 26 drawn, 48 hit; to-do box 22 drawn, 44 × 48 hit; selection handle 14 px knob on a 2 px stem, 44 hit; block handle 20 px icon, 44 high and gutter-wide (it may overlap the first 8 px of text on phones); fold arrow 16 drawn, 44 high and gutter-wide up to 44, never over the text.
- List rows: 48 on the phone, 44 on tablets, 52 to 60 where a row has two lines. Switches are 44 × 26. Steppers have 44 px keys.
- Touch density applies whenever the primary pointer is coarse, at every width. Attaching a mouse or keyboard to a tablet does not shrink anything.

### 11.6 Gestures

Every gesture has a visible control that does the same thing. Edge swipes are not used: the browser and Android own the screen edges.

| Gesture | Where | Result |
| --- | --- | --- |
| Tap | Text | Place the caret, raise the keyboard |
| Tap | Underline or gutter glyph | Open that note |
| Tap | To-do box | Toggle |
| Tap | A toggle's arrow | Fold or open it |
| Double tap, triple tap | Text | Select the word, the paragraph |
| Long press (500 ms, 8 px slop) | Text | Select the word, show handles and the selection bar |
| Long press | Gutter glyph | Menu: Fair point, Dismiss, Argue back, Pin |
| Long press | Library row | Menu: rename, move, pin, duplicate, delete |
| Long press | Wikilink | Menu: open, open beside (tablets), copy link |
| Long press | Your highlight | Menu: add note, remove highlight, copy |
| Touch and move | Block handle | Lift the block and drag |
| Tap | Block handle | Block menu: turn into, move up, move down, duplicate, delete |
| Swipe right | Open card or sheet | Fair point |
| Swipe left | Open card or sheet | Dismiss, with "Undo" for 8 s |
| Swipe down | Sheet | Close; from full height, first drop to content height |
| Drag with a stylus | Text | Highlight directly, no selection step |
| System back | Anywhere | Same as Esc: close the top layer, then go back to the library |

A toggle is a callout whose arrow stands where the `!` sits; folded, it shows its first line. The file's sign sets how the note opens (`[!note]-` folded, `[!note]+` open), and a tap on the arrow changes only the view. Find and a link or comment that points inside open it. The caret rests and types on the first line, arrow keys pass over the rest, and folding with the caret inside takes it to the end of that line. Folded headings and list items follow the same rule.

The two swipes from the first design stay. They work on the phone sheet, the in-flow card and the margin card alike. The card follows the finger (translate only), a flat label shows behind it ("Fair point" on the left, "Dismiss" on the right), and it commits past 96 px or 35 % of the card width, whichever is smaller; short of that it returns. After a right swipe the next open note opens, so a run of notes can be cleared with one thumb; a left swipe does what the Dismiss button does, its "Dismissed · Undo" line staying where the card was. A swipe that starts in the system's back-gesture strip at a screen edge is left to the system. Swiping sideways no longer moves between notes: that job belongs to the glyph tabs.

Block drag: the block lifts under the finger with the one popover shadow, the source dims to 32 %, and an ink line with a ring shows the landing place. Moving more than 32 px right of the line's start nests under the block above, and the label says so. Near the top or bottom 64 px the list scrolls in steps. Dropping shows "Moved · Undo". The toolbar arrows and Alt+Up, Alt+Down do the same without dragging.

Text drag (pointer and touch): the held words are shown where letting go leaves them, and the place is read in the note without them, so the same pointer gives the same place however it got there. Words from one paragraph go in at the word edge nearest the pointer. A run over several paragraphs goes **between** paragraphs (in a list, between items), at the boundary nearest to where its top would be (the pointer, less how far down the run it was picked up), and never inside one, not even between two wrapped lines, so no paragraph is cut in two. Below the last line is after the last paragraph; over the title, left of the text, or on a table or code block there is no place. A pointer back at the press puts everything back.

Pinch is used in two places only: the Graph canvas and the local graph (§12.6). It is not used on text (text size is a setting), in lists or anywhere else. Also not used: shake, multi-finger shortcuts, pull to refresh, pull to search.

### 11.7 Selecting, highlighting and writing a margin note by touch

The canvas has no native selection, handles, magnifier or edit menu, so all of this is drawn by the app.

1. Long-press or double-tap a word. It is selected with a neutral fill (`--sel`: light `oklch(86% 0.022 85)`, dark `oklch(35% 0.018 80)`), never pear, because pear means "already highlighted".
2. Two handles appear at the ends, in the caret colour. Dragging one extends the selection by character; held near the top or bottom of the visible text (cut at the top bar above and the keyboard or bottom bar below, not the screen edge) the page scrolls that way and the selection keeps extending under the finger, even still, faster the closer to the edge, stopping when the finger leaves the zone or lifts and at the ends of the note (Android's selection behaviour). The long-press drag that extends by words scrolls the same way.
3. The selection bar sits 22 px above the first selected line (below the last line if there is no room), kept 8 px inside the viewport. Order: **Highlight**, **Note**, Copy, Copy all, then Cut, Paste, bold, italic, link on tablets; the phone keeps those behind "more" (Aa). Highlight and Note come first because they are what this app is for. Copy all copies the whole note in Copy's formats, identical to Copy with everything selected (a Markdown note's `# Title` line is its first block, so it rides along there too; a title held outside the blocks stays out in both), and leaves the selection and scroll alone. At 360 px the closed bar holds five items by going tight: Highlight shows only its pear tile (no word), all targets stay 48; at 411 px every label fits, and under 360 Note goes glyph-only too.
4. **Highlight** fills the selection in pear and clears the selection. **Note** highlights and opens a note for you to write: a small sheet on the keyboard (compact), an in-flow card (medium) or a margin card with the caret in it (expanded). Your note is serif italic. Done, or Cmd+Enter, saves it; an empty note is discarded and the highlight stays.
5. Tapping an existing highlight opens its note if it has one. Long-pressing it gives add note, remove highlight, copy.
6. With a stylus, dragging across text highlights at once and the finger still scrolls.

### 11.8 Keyboard toolbar, on-screen keyboard and IME

A 48 px toolbar sits on top of the on-screen keyboard whenever the caret is in the note. It scrolls sideways; the right-hand group is fixed.

| Group | Keys |
| --- | --- |
| Block | Add block (opens the slash menu), turn into |
| Inline | Bold, italic, highlight, wikilink `[[`, to-do |
| Structure | Un-nest, nest, move up, move down |
| History | Redo |
| Fixed, right | Undo, Check me, hide keyboard |

- Scroll hint: where the scrolling part has more keys beyond an edge, that edge carries a 24 px fade from `--paper-2` (the toolbar's own colour) to transparent, so a cut key reads as cut, not missing. It follows the scroll offset — at the start only the right edge, in the middle both, at the end only the left, and none at all when every key fits — and it never blocks a tap. No chevron. This surface-to-transparent fade over a sideways-scrolling row is the one gradient the app draws (the Graph chips row does the same); it is static at rest, asks for no frame, and costs nothing when the keys fit.

- Undo is pinned so it never scrolls away, dimmed while there is nothing to undo. On a bar under 380 px every key draws 40 wide instead of 44 (the touch floor stays 48), so that add block, turn into, bold, italic and link are whole at 360.
- In a reply or in your own margin note the toolbar drops to Undo and Redo at the left, with Done and hide keyboard pinned at the right. Both fields are plain text and cards draw the words as typed, so there is no bold, italic or link key to offer. Undo and Redo act on that field alone and are dimmed when it has nothing to take back or put again. Done saves your own note, as the card's Done does; in a reply it closes the field and keeps the words as the card's draft, and sends nothing (the send arrow sends).
- In the palette it becomes prefix chips: `>` commands, `#` tags, `[[` links, `/` blocks.
- With a hardware keyboard attached there is no on-screen keyboard and no toolbar.
- The slash menu takes the shape the free space allows: a popover at the caret when at least 320 px is free above or below it; otherwise a list docked on the toolbar (compact); otherwise a single row of tiles (short viewports such as a tablet in landscape with the keyboard up). Typing filters all three, and each row still shows the Markdown it writes.
- The keyboard never covers the caret: the editor's visible height is the visual viewport, and the caret line is kept at least 72 px above the toolbar. The top bar stays; the dock and status strip hide while the keyboard is up.
- Composition (IME, swipe typing, autocorrect) draws a 1 px ink underline under the composing run, which cannot be mistaken for a reader underline (2 px, coloured). Markdown shortcuts and the slash trigger act only on committed text. The reader does not read while a composition is open, and "paragraph finished" is judged on committed text.
- Field settings: autocorrect, suggestions and sentence capitals on for prose and replies; all off for search, tags, paths and the API key. Return inserts a block in the editor, runs the selection in the palette, and sends in a reply (Shift+Return for a new line with a hardware keyboard).
- The keyboard in the mockup is a sketch of the system keyboard for scale. We do not draw it.

### 11.9 Hardware keyboards on tablets

- Every shortcut in §7 works. Cmd on iPadOS, Ctrl on Android and ChromeOS. Do not bind paste; let the platform deliver it.
- The first physical key press switches hints on: key caps appear on Check me, on card actions (A, D, R, P) and in the palette footer. They go again when the on-screen keyboard next opens. The mockup's landscape frames show this state.
- Tab and arrow keys move focus through chrome with the same 2 px focus ring as desktop. Esc and the system back gesture share one handler.
- Hover-only affordances are never the only way in (§9), so a tablet with a trackpad gains hover block handles and loses nothing without one.

### 11.10 Safe areas and orientation

- The app draws edge to edge. `--paper` (or `--paper-2` for the library) runs under the status bar and the home indicator; controls and text stay inside the insets.
- Tap targets stay clear of the system bars and the cutout. Something that ends at the bottom edge (dock, drawer foot, sheet, card, menu) keeps 8 px between its lowest control and the inset: its own bottom padding, or inset + 8 when that is more. A text strip (status bar, Graph strip) adds the inset below its 28 px line. With no inset nothing changes. In landscape the left and right insets are added to the page padding, and fills run to the edges.
- Why 8: Material 3's 64 dp bottom bar leaves 8 around a 48 dp target, above the inset ([AppBar.kt](https://github.com/androidx/androidx/blob/androidx-main/compose/material3/material3/src/commonMain/kotlin/androidx/compose/material3/AppBar.kt)), and it is the gap between neighbouring targets in 11.5. Over a 24 dp gesture bar it also clears the 32 dp the home gesture takes on current phones.
- A sideways drag must also start outside the system gesture insets (the back swipe), while a tap may sit inside them ([edge to edge](https://developer.android.com/develop/ui/views/layout/edge-to-edge), [WindowInsets.Type](https://developer.android.com/reference/android/view/WindowInsets.Type)). A block drag starts with a long press, not a swipe, so it is left where the text is.
- Rotation is a resize. The caret block, an open note and the scroll position are kept by block, so the same paragraph is on screen afterwards. A sheet that is open when the class changes becomes the card for the new class, with its thread and draft reply intact.

### 11.11 Motion on touch

Same system as §6 and [motion.md](motion.md). The sheet rises by its own height and the drawer slides its own width over 240 ms; the selection bar enters over 160 ms with opacity and an 8 px translate. A dragged sheet, card or block follows the finger one to one and settles on the soft spring (1 % overshoot). The in-flow card appears at full height with no height animation. Scrolling momentum is the platform's. Reduced motion keeps fades and finger-following and drops the rest.

### 11.12 Notes for the GPUI build

Layout
- GPUI has no media queries. Read `window.viewport_size().width` in render and derive one enum, `Layout::{Compact, Medium, Expanded, Wide}`, in one place, with the 20 px hysteresis. Everything else matches on it. The existing "margin hides below 1000 px" check becomes `Expanded`.
- Input mode is separate state: `touch` from the coarse-pointer check at window creation (gpui_web does not expose it yet; read it through web-sys or patch), `hardware_keyboard` from the first physical key event. Sizes come from a `Density` value chosen by input mode, not from `Layout`.
- Insets: `delu_mobile/insets.rs` is the one place that turns them into room; no surface adds its own. It reads `window.insets()` (`safe_area`, and `system_gestures` for sideways drags). For the keyboard use `window.fully_visible_bounds()` or `visual_viewport_bounds()`; `insets().ime` is empty on the web. Write the layout against the visible bounds so native Android, which does fill `ime`, needs no second path. The web shell needs `viewport-fit=cover`, `overscroll-behavior: none`, and no `interactive-widget` override.
- The in-flow card is a row in the virtualised block list, keyed by annotation id. The sheet, drawer, palette, selection bar and lifted block are the only overlays, and the only users of the one shadow.

What gpui already provides
- Tap as click, pan as scroll with momentum, long press (500 ms), back gesture, pointer capture, the hidden text area for the keyboard and IME, visual-viewport and safe-area readings.

What needs custom paint or code
- Selection fill, the two handles and their hit areas, and the selection bar. The browser context menu is always suppressed, so long press or a visible "more" must reach every context action.
- The keyboard toolbar and its three modes; the docked and tile-row slash menus.
- Dashed, dotted and double underlines (as §9), the composition underline, and the 2 px leader.
- Swipe on cards: a horizontal pan claimed by the card once it passes the 8 px slop mostly sideways, so the note list still scrolls vertically.
- Edge scrolling during block drag and handle drag. Upstream turned autoscroll off for touch, so step the scroll offset from the drag handler while the pointer is in the 64 px zone, and stop when it leaves. No timer runs otherwise.
- Stylus highlighting needs the pointer type; gpui_web reports pen as mouse today, so this waits for a small patch and is not required for launch.
- Haptics: one light tick on block lift and on swipe commit where the platform offers it (Android; `navigator.vibrate` on the web where present). Never required.

Still cheap to draw
- Every surface stays opaque; the scrim is the same flat tint as the palette's. No blur, gradient or new shadow was added. Nothing animates at rest: the dock's "reading ¶6" is a text change, and there is no pulsing handle, shimmer or spinner. The 8 s undo is a single scheduled callback, not a countdown that repaints.

### 11.13 Where this departs from the Delta research

A review of other mobile editors came after the first pass. Adopted: breakpoints at 600 and 1000, touch metrics by pointer type, 500 ms long press and 8 px slop, visible-bounds keyboard avoidance, self-drawn handles and selection bar, a toolbar on the keyboard, a touch path for every context action. Different on purpose:

| Research suggests | This design | Why |
| --- | --- | --- |
| 44 px targets | 48 px hit area, 44 px drawn | Android's minimum is 48 dp; one rule for web and Android |
| Medium: margin hidden behind the status toggle | Glyph gutter, note opens in the flow | A hidden margin hides the product; the gutter costs 44 px and the card needs no overlay |
| Compact: sidebar as a sheet | Library is the home screen | A writing app is entered through its notes list, and a full screen gives folders 48 px rows |
| One expanded class above 1000 | Expanded (two panes) and wide (three, from 1324) | 1000 to 1323 cannot hold sidebar, a 620 px measure and a readable margin together |
| Pinch available | Only on the Graph and the local graph | Text size is a setting; on text, pinch would fight selection and scroll. A graph canvas has neither |

### 11.14 Rendering the mobile frames

`mockup-mobile.html?shot=<frame id>` shows one frame; add `&theme=dark` or `&theme=light` to force a theme. Frame ids are `<size>-<screen>`, with sizes `phone`, `tablet-portrait`, `tablet-landscape` and screens `library`, `writing`, `card`, `contra`, `slash`, `drag`, `highlight`, `note`, `palette`, `settings`, `focus`, plus phone-only `thread`, `reader` and `settings-triggers`. `writing` and `card` also have `-dark` renders; `focus` is dark by default.

`chrome-headless-shell --headless --hide-scrollbars --force-device-scale-factor=2 --window-size=458,912 --virtual-time-budget=6000 --screenshot=mobile/phone-writing.png "mockup-mobile.html?shot=phone-writing"`

Window size is the frame plus its bezel plus 48: 458 × 912 for the phone, 896 × 1256 and 1256 × 896 for the tablets. Phones are rendered at 2x and tablets at 1.5x, then reduced to a 256-colour palette.

## 12. Idea visualisation

Mockup: `mockup-ideas.html`, 36 frames, rendered on demand to `ideas/<frame id>.png` (git ignores the folder): the 32 idea frames (one is a crop) and the four `desktop-graph-loose*` frames of §12.5, added on 4 Dec 2026. The graphs are computed, so the HTML is generated: `node design/mockup-ideas.build.mjs` rewrites it, copying the CSS and icons of `mockup-mobile.html` so the tokens cannot drift. The layout is seeded and gives the same picture every run. Names are settled: the whole-library view is the **Graph** (sidebar row "Graph ⇧⌘G"); Connections, Area, Tensions and "Pulls against" stay.

### 12.1 Colour

The `--g-*` names only say which existing token a part uses. Three relations have a hue: Disagrees plum, Agrees teal (`--r-agrees`), Same question indigo (`--r-asks`), with the values in DESIGN.md §3.2. Pear still means "yours, here", and everything else is ink on paper.

| Graph part | Alias | Token | Light | Dark |
| --- | --- | --- | --- | --- |
| Canvas | `--g-canvas` | `--paper` | `oklch(97.5% 0.008 85)` | `oklch(18.5% 0.008 80)` |
| Note | `--g-node` | `--ink-3` | `oklch(49.5% 0.012 75)` | `oklch(66% 0.010 85)` |
| Note, dimmed | `--g-node-dim` | `--rule-2` | `oklch(80% 0.014 85)` | `oklch(36% 0.012 80)` |
| Loose note (ring, no fill) | `--g-node-loose` | `--rule-3` | `oklch(62.5% 0.014 82)` | `oklch(52% 0.012 80)` |
| The note you are in | `--g-here` | `--hl` | `oklch(91% 0.17 108)` | `oklch(88% 0.16 108)` |
| Its ring | `--g-here-ring` | `--hl-edge` | `oklch(80% 0.17 108)` | `oklch(88% 0.16 108)` |
| Line at rest | `--g-edge` | `--rule-2` | `oklch(80% 0.014 85)` | `oklch(36% 0.012 80)` |
| Line in focus | `--g-edge-focus` | `--ink-3` | `oklch(49.5% 0.012 75)` | `oklch(66% 0.010 85)` |
| Line, dimmed | `--g-edge-dim` | `--rule` | `oklch(89% 0.012 85)` | `oklch(26.5% 0.010 80)` |
| Similar topic, Tags | `--g-similar`, `--g-tag` | `--rule-3` | `oklch(62.5% 0.014 82)` | `oklch(52% 0.012 80)` |
| Expands on | `--g-expands` | `--ink-3` | as above | as above |
| Same question | `--g-question` | `--r-asks` | `#6148d1` | `#8d82f8` |
| Its tile, glyph | `--g-question-tint`, `--g-question-ink` | `--r-asks-tint`, `--r-asks-ink` | `#e9e9fe`, `#3a2786` | `#242142`, `#c4c4fd` |
| Cites | `--g-cites` | `--ink-4` | `oklch(68% 0.012 80)` | `oklch(48% 0.010 85)` |
| Agrees | `--g-backs` | `--r-agrees` | `#015a66` | `#71d9eb` |
| Its tile, glyph | `--g-backs-tint`, `--g-backs-ink` | `--r-agrees-tint`, `--r-agrees-ink` | `#ddf1f5`, `#004046` | `#0e2b2f`, `#9adfe7` |
| Disagrees | `--g-tension` | `--k-contra` | `oklch(54% 0.18 330)` | `oklch(73% 0.15 330)` |
| Tension tile | `--g-tension-tint` | `--k-contra-tint` | `oklch(94.5% 0.03 330)` | `oklch(27% 0.055 330)` |
| Tension glyph and label | `--g-tension-ink` | `--k-contra-ink` | `oklch(39% 0.14 330)` | `oklch(86% 0.08 330)` |
| Collapsed area disc | `--g-area`, `--g-area-ring` | `--paper-3`, `--rule-2` | `oklch(91.6% 0.013 85)` | `oklch(28.5% 0.010 80)` |
| Path | `--g-path` | `--ink` | `oklch(21% 0.012 70)` | `oklch(93% 0.008 85)` |

Dark is not a black canvas with lit nodes: notes are mid grey on the same warm paper as the editor, and the only saturated marks are the pear note and the plum, teal and indigo lines.

### 12.2 Line styles

A relation is told apart by shape first, so the graph reads in greyscale. Colour only repeats what the shape says, and only for Disagrees, Agrees and Same question.

| Relation (label) | Line | Mark | Token |
| --- | --- | --- | --- |
| Linked | 1 px solid; 1.5 px in focus | arrowhead at the target, in focus only | `--g-edge` / `--g-edge-focus` |
| Similar topic | 1 px, dash 2 3 | none | `--g-similar` |
| Same question | 1.5 px solid | "?" on an indigo tint tile at the midpoint | `--g-question` |
| Cites | 1 px solid | quote tile near the cited note | `--g-cites` |
| Tags | 1 px, round dots 1 4 | "#" tile | `--g-tag` |
| Agrees | 1.5 px solid | "=" on a teal tint tile at the midpoint, filled arrowhead on the Graph | `--g-backs` |
| Expands on | 1.5 px, dash 4 3 | filled arrowhead | `--g-expands` |
| Disagrees | two parallel 1.5 px lines, 3.5 px apart | "≠" on a plum tint tile | `--g-tension` |
| Path | 2 px solid | arrowhead per step | `--g-path` |
| Between collapsed areas | 1 to 3 px by count | none; tensions keep the double line and a count | `--g-edge` |

A sample (chip, card, menu, table) has its sign on the same tile, 14 px, and only the kinds without a sign can have an arrowhead, so Agrees never reads as the Links arrow, with or without colour. Tiles are 16 px squares, radius 5, filled with the canvas colour so the line appears to pass behind them; the tension tile is 20 px high, radius 6, on the plum tint, and the "=" and "?" tiles stand on theirs. When two notes share several relations, one line is drawn in the strongest style, tension first, with a small count pill. Similar-topic lines are never drawn for the whole library, only around a focused note. Tags draw as round dots with a "#" tile.

### 12.3 Notes, areas and labels

| Thing | Size |
| --- | --- |
| Note | radius 3 to 9 px by connection count; 2.5 px minimum when zoomed out |
| The note you are in | radius 12 px (10 on the phone graph), pear fill, 1.5 px ring |
| Note on a path | radius 7 px, `--ink` |
| Collapsed area | disc radius 3.3 × √notes, minimum 15 px; the count sits inside in mono 11 |
| Opened area | 1 px `--rule` circle 6 px outside its notes |
| Note label | Bricolage 12/500, `--ink-2`; the current note 12/650 `--ink` |
| Area label | Bricolage 13/650, `--ink-2`, under the hub note or the disc |
| Area keywords | Geist Mono 11, `--ink-3`, at most three, lifted from the notes |
| Note excerpt (close zoom) | Sans 12/400, `--ink-3`, line height 16; box at most 220 × 36 px, 4 px under the label; at most 12 on screen |

Labels carry a 4 px canvas-coloured stroke so a line never runs through a letter. An area is named after the folder most of its notes sit in, else its most connected note, in the app's sans because it is a name the writer typed; the mono keywords are words that occur in those notes. Neither is generated text.
Excerpts are the note's own first lines, read on this device and kept in memory only. The same declutter that places labels places their boxes, so an excerpt never covers a label, tile or another excerpt.

### 12.4 The compass

The small graph around one note sorts neighbours by what they do to it: west agrees (agrees, expands on), east disagrees, north asks the same question, south is context (linked, similar topic, cites). Ring 1 is 72 px from the centre on desktop and tablet and 108 px on the phone, where 72 px would put the southern notes 23 px apart. South folds into a "+n" disc after five notes; the other sectors hold up to seven. The compass is 340 × 260 in the Connections panel, 340 × 250 in the Graph side panel and 358 × 372 on the phone. The four sector names are mono 10 in `--ink-4` and show only where there is room (the docked Connections panel and the phone screen).

Tension sits east. That keeps "for" and "against" facing each other across the note, which is the comparison the feature exists for.

### 12.5 Chrome

- The Graph has two bars: the 44 px top bar (scope, find, the layout switch "Links · Table", then "Tensions n" at the right) and a 36 px row of relation chips. Each chip carries a sample of its line, so the row is also the legend. Chips are 24 px high on desktop. An off chip is outlined and its sample fades; an unavailable chip (still indexing, empty library) is fainter still. In Tensions a view row (Show, the order, move keys) takes the chip row's place. There is one order, so it is plain words ("Sorted: most recent first"), not a control.
- The side panel is 340 px. It holds the note head, a compass about 250 px high and the grouped list. On tablet portrait it is a drawer over the flat scrim.
- Tension cards reuse the margin card's wells: two passages in Newsreader, the plum "≠" between them, Delu's question in sans beneath.
- Agrees and Expands on rows carry the same mono arrow as Linked rows (← into this note, → out of it), so a row says which note holds it.
- Loose notes do not float in the graph, at any library size. The canvas draws connected notes only and "fit" fits those (72 px margins, never past 100 %). A library with areas keeps them in the "Loose notes n" pill at the bottom left. A library with no areas keeps them in one row along the bottom (title "Loose notes · n" in mono 11, 250 px a note, most recently edited first) that ends in "+n more" when they do not all fit; compact and medium windows use the pill. With no connections at all there is only the empty state.
- The pill, the row's title, "+n more" (24 high, radius 6, `--raised`, 1 px `--rule-2`, 12/600 `--ink-2`) and the palette command "Loose notes" open one list in the 340 side panel: the ring, "Loose notes" and the count in the 44 px head; one line of help in 12.5 `--ink-2` over a hairline; rows 36 high (ring, title 13/500, folder in mono 11) grouped by when they were last edited, newest first; a 28 px mono foot. Frames: `desktop-graph-loose`, `-dark`, `-first` (the first-open card for a library with no areas) and `-list`.
- Why a row and not dots: 400 dots with no lines say nothing, cost a draw each, and hide the seven notes that do connect. A row of real titles says what "loose" means, and a count says how many. Nothing in it asks the writer to do anything.
- In a large library (the 2,014-note frames) the graph shows areas as discs and only the links between areas; the status bar says so and offers "Show all".

### 12.6 Touch

Rows are 48 px, chips 36 px, the zoom control three 48 px buttons (32 px on desktop). The phone peek sheet is 308 px: a title row, three 44 px actions and three 48 px rows. Pinch-to-zoom is allowed on the Graph canvas and the local graph and nowhere else (owner decision, 4 Dec 2026; the one exception to §11.6). The zoom buttons stay visible on the Graph and "Make centre" sits beside the double tap on the compass, so nothing depends on a gesture.

### 12.7 What Delu finds, and the card's menu

With comparing on, a relation Delu finds counts at once and is written into no note. It draws like any other line: there is no Confirm, no queue and no dashed mark. The `mockup-ideas.html` frames that show a proposal are superseded; the approved mock-up is [`mockup-agree-yourself.html`](mockup-agree-yourself.html).

**The card's line.** Above the title, the Graph's line sample and one or two words (Linked, Similar topic, Agrees, Disagrees, Expands on, Same question) with a small arrow: Bricolage 12/600 `--ink-2`, 28 high (48 on touch), `--paper-3` on hover and while open. The menu under it is the app's menu; its foot says where the card comes from, in mono.

**Picking writes.** Agrees or disagrees writes the relation into the open note's frontmatter, and that is the writer's own edit. The key is the relation type in snake_case, the value a list of `"[[Note]]"` wikilinks; only that key changes.

- **Message**: `--raised`, 1 px `--rule-2`, radius 10, the popover shadow, 44 high, at least 356 wide, bottom centre (full width less 16 px margins above the dock on the phone). Check icon, "Marked as agreeing", an "Undo" button with no key name. It stays 8 seconds.
- **The frontmatter**, when shown as source: mono 12.5/1.65 on `--paper-2` with a `--rule` border; the added lines sit on `--paper-3` with a 2 px `--ink-3` bar at the left. Not pear: pear is the writer's highlighter, and this is a file diff.

Finds arrive as counts. No sound, no badge, no message on arrival.

### 12.8 Rendering the frames

`node design/mockup-ideas.build.mjs --shots` rebuilds the HTML and renders every frame to `design/ideas/<frame id>.png` (a folder git ignores); `--shots=id,id` renders some. It needs `chrome-headless-shell` (set `CHROME_HEADLESS_SHELL` to its path if it is not on `PATH`; a Puppeteer cache is found by itself) and ImageMagick for the palette step.

`mockup-ideas.html?shot=<frame id>` shows one frame; `&theme=dark` or `&theme=light` forces a theme. Window sizes: 1488 × 1148 for desktop (1440 × 1100 plus 48), 458 × 912 for the phone, 896 × 1256 and 1256 × 896 for the tablets, 1240 × 378 for `desktop-graph-indexing-notice`. Desktop and phone are rendered at 2x, tablets at 1.5x, then reduced to a 256-colour palette.

By hand: `chrome-headless-shell --headless --hide-scrollbars --force-device-scale-factor=2 --window-size=1488,1148 --virtual-time-budget=6000 --screenshot=ideas/desktop-graph-2000.png "mockup-ideas.html?shot=desktop-graph-2000"`
