# Delu Pad: design notes

Rationale for `mockup.html` and the PNGs beside it. Working name; nothing here depends on it.

Brief as I read it: the audience is people who write to think (essayists, researchers, students, engineers with a notes habit). The one job is getting words down, then being challenged on them. The tone is soft and playful on the surface, exact underneath.

## 1. Direction

**A paper pad with one highlighter, and a second reader who writes only in the margin.**

Three rules carry the whole design:

1. **Typeface tells you who is speaking.** Serif is the writer. Sans is the app and the AI. Mono is the file. The AI never speaks in serif, so its words cannot be mistaken for prose even in a screenshot.
2. **Fill is yours, underline is the reader's.** The writer highlights with a filled marker. The AI may only underline. Accepting a note never inserts text.
3. **Paper and ink do the work; colour is a signal.** Warm neutrals everywhere. One brand colour (pear highlighter). Five annotation hues that appear only as an underline, a 20 px glyph tile and a label.

Why this and not a chat sidebar: a chat panel invites the AI to write. Marginalia invites it to object. The fun comes from stationery (the highlighter, the spectacles icon for the reader, a wavy "spellcheck for logic" underline, labels like *Fair point* and *Argue back*), not from gradients or motion, which keeps it cheap to render.

## 2. Type

| Role | Face | Used for |
| --- | --- | --- |
| Prose | Newsreader 400 (370 in dark), italic for the writer's own margin notes | Body text, to-dos, callouts, quoted earlier notes |
| UI and headings | Bricolage Grotesque 500 to 750 | Titles, headings, chrome, menus, every AI word |
| Machine | Geist Mono 400/500 | Paths, key caps, Markdown syntax hints, model ids, frontmatter chips |

All three are OFL, so they can be bundled. Editor typeface should be a user setting (serif, sans, mono); the rule "AI never uses the prose face" must survive that choice.

Scale (desktop px): 11 micro, 13 UI, 13.5 margin note, 20 prose at 1.55 line height, 24 H2, 38 title. Mobile: 17.5 prose, 21 H2, 29 title. Measure is 620 px, about 70 characters. Headings are roman, tracking -0.02 to -0.03 em. Prose uses old-style figures; mono columns use tabular.

## 3. Colour tokens

Anchor hue 85 (warm). No pure black or white. Hue stays fixed between themes; only lightness and chroma move. Dark elevation is a lighter surface, never a glow. Hex values are sRGB conversions for native code.

| Token | Role | Light | Dark |
| --- | --- | --- | --- |
| `--paper` | Editor surface | `oklch(97.5% 0.008 85)` `#f9f6f1` | `oklch(18.5% 0.008 80)` `#15120f` |
| `--paper-2` | Sidebar, status strips | `oklch(95% 0.010 85)` `#f1eee7` | `oklch(15.5% 0.008 80)` `#0e0c08` |
| `--paper-3` | Hover, selected row, wikilink chip | `oklch(91.6% 0.013 85)` `#e7e3da` | `oklch(24% 0.010 80)` `#221f1a` |
| `--well` | Callout, quoted earlier note | `oklch(95% 0.010 85)` `#f1eee7` | `oklch(22.5% 0.010 80)` `#1e1b17` |
| `--raised` | Popovers, open note, inputs | `oklch(99% 0.005 85)` `#fdfcf8` | `oklch(22.5% 0.010 80)` `#1e1b17` |
| `--rule` | Hairline dividers | `oklch(89% 0.012 85)` `#dedad2` | `oklch(26.5% 0.010 80)` `#282520` |
| `--rule-2` | Borders of buttons and popovers | `oklch(80% 0.014 85)` `#c2bdb4` | `oklch(36% 0.012 80)` `#403d36` |
| `--rule-3` | Borders that identify a control (inputs, switch track) | `oklch(62.5% 0.014 82)` `#8c877e` | `oklch(52% 0.012 80)` `#6d6861` |
| `--ink` | Text, primary button fill | `oklch(21% 0.012 70)` `#1c1712` | `oklch(93% 0.008 85)` `#eae7e2` |
| `--ink-2` | Secondary text, margin-note body | `oklch(37% 0.012 70)` `#443f39` | `oklch(80% 0.008 85)` `#c0bdb8` |
| `--ink-3` | Meta text, icons, placeholders | `oklch(49.5% 0.012 75)` `#66615a` | `oklch(66% 0.010 85)` `#95928b` |
| `--ink-4` | Disabled and decorative only | `oklch(68% 0.012 80)` `#9c9890` | `oklch(48% 0.010 85)` `#605d57` |
| `--hl` | Brand highlighter: logo, Check me, callout glyph | `oklch(91% 0.17 108)` `#ede94e` | `oklch(88% 0.16 108)` `#e2df50` |
| `--hl-edge` | Highlighter border and hover | `oklch(80% 0.17 108)` `#c9c510` | `oklch(88% 0.16 108)` `#e2df50` |
| `--hl-mark` | The writer’s highlight fill in text | `oklch(92.5% 0.14 106)` `#f3ec76` | `oklch(44% 0.095 108)` `#585600` |
| `--hl-ink` | Text on highlighter | `oklch(27% 0.05 108)` `#292807` | `oklch(24% 0.05 108)` `#222101` |
| `--caret` | Text caret | `oklch(21% 0.012 70)` `#1c1712` | `oklch(88% 0.16 108)` `#e2df50` |
| `--focus` | Focus ring | `oklch(21% 0.012 70)` `#1c1712` | `oklch(88% 0.16 108)` `#e2df50` |

Annotation kinds. Each has three steps: line (underline, glyph), tint (glyph tile, active anchor background), ink (label text).

| Kind | Underline | Glyph | Hue | Light line / tint / ink | Dark line / tint / ink |
| --- | --- | --- | --- | --- | --- |
| Counterpoint | solid 2 px | opposing arrows | 240 azure | `#007cbd` / `#ddf0fe` / `#004776` | `#5cb4ef` / `#0f293a` / `#9ed5fd` |
| Strongest opposing view | dotted 2.5 px | diamond | 158 green | `#048b56` / `#dbf4e4` / `#004b2a` | `#61c28e` / `#142c1f` / `#9be0b7` |
| Fallacy (named) | wavy 1.5 px | wave | 30 vermilion | `#da4433` / `#ffe6e2` / `#8d1c11` | `#f87966` / `#3b1c17` / `#febbaf` |
| Unstated assumption | dashed 2 px | dashed circle | 62 amber | `#d27908` / `#fee9d0` / `#713a00` | `#eea753` / `#37240e` / `#f9cb92` |
| Contradiction with an earlier note | double 1.5 px | not-equal | 330 plum | `#a53d9f` / `#f9e6f7` / `#6b1f68` | `#dc82d4` / `#351c33` / `#f0bfea` |

Measured WCAG contrast: ink on paper 16.5:1 (dark 15.2:1); ink-2 on paper 9.7:1 (10.0:1); ink-3 on paper 5.7:1 (6.0:1); ink-3 on paper-3 4.8:1 (5.3:1); highlighter text 11.7:1; rule-3 on paper 3.3:1 (3.4:1); weakest underline, amber on paper, 3.0:1 (9.1:1); kind label text is at least 8.5:1. Colour is never the only signal: every kind also differs by underline style, glyph and written label.

## 4. Space, radius, elevation

- Spacing: 4 pt scale, 4 / 8 / 12 / 16 / 24 / 32 / 48 / 72.
- Radius: 4 (key caps, anchors), 6 (buttons, rows, glyph tiles), 10 (callouts, menus, open note), 14 (palette), 22 (mobile sheet top), pill for mobile dock controls. Window corners follow the OS.
- Elevation: two levels only. A 1 px border plus a whisper shadow for the open note; one soft shadow for transient popovers (palette, menus, sheet, dragged block). Nothing else casts a shadow.
- Desktop anatomy at 1440: sidebar 248, block handle gutter 64, text 620, gap 52, margin 340. Top bar 44, status bar 28. Below about 1100 wide, or in focus mode, the margin collapses to a 40 px glyph gutter.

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
- Budget: one note per paragraph, three per read by default. "Nothing to add" is a normal result and shows nothing.
- Notes arrive closed and silent. No badge, sound, toast or count animation; the underline simply appears.
- No scores, streaks or "issues found" totals. The top bar states facts: how far it read, how many notes, how many open points.
- Focus mode (Cmd+.) hides the sidebar, all underlines and all notes except pinned glyphs.
- On battery the default drops to on-demand only. Each kind can be switched off in settings.

**Room to grow.** Kinds are data: a kind is an id, label, hue triple, underline style and glyph. New kinds, or a different reader persona, slot in without layout changes. The cadence chip in the top bar is the single place for future modes.

## 6. Motion

Motion is rare, short and never loops.

- Durations: 90 ms (press, hover colour), 160 ms (palette, menus, note open, sheet). Exits at about 75 percent. Ease-out on entry, ease-in on exit; no spring or overshoot.
- Only opacity and a translate of 4 to 8 px. No layout animation; an opening note pushes neighbours instantly.
- Focus rings appear instantly. New underlines fade in over 160 ms, once.
- The reader's working state is a text change in the status bar ("reading paragraph 6"), not a spinner or pulse.
- Reduced motion: everything becomes instant.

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

| Desktop | Mobile |
| --- | --- |
| Sidebar | Notes list screen, back chevron |
| Margin column | 30 px gutter of kind glyphs; underlines stay in the text |
| Open note card | Bottom sheet over the lower half; the anchored sentence scrolls into view above it |
| Next / previous note | Glyph tabs in the sheet, or swipe |
| A / D keys | Swipe right for fair point, left to dismiss, with undo |
| Palette | Search screen; pull down on the list |
| Slash menu and block handle | Plus button in the dock; long-press a block to lift and drag |
| Status bar | Removed. The dock shows note count and *Check me* |

Touch targets are 44 pt. Hardware keyboards get the desktop shortcuts.

## 9. Notes for the native build (GPUI on desktop)

- **No blur, no translucency.** Every surface is opaque. The palette scrim is a flat tint. Window vibrancy differs per platform and compositor, so the design does not use it.
- **No gradients, no glows, one shadow recipe.** Shadows appear only on transient layers, so idle frames draw flat quads and text.
- **Nothing animates at rest.** GPUI animations request a new frame on every tick while they run, so a looping indicator keeps the GPU awake. The only periodic repaint allowed is the caret blink; stop it after a few seconds idle and when the window is inactive.
- **Underlines.** GPUI's `UnderlineStyle` has thickness, colour and a `wavy` flag (checked against docs.rs, December 2026). Solid and wavy are free. Dashed, dotted and double need a small custom paint pass over the shaped line's runs. If that is not worth it at first, ship solid plus wavy and rely on glyph and hue for the rest.
- **Highlights and tints** are background quads behind text runs with a 3 px radius. No blend modes.
- **Icons** are one monochrome 16 px set at 1.5 px stroke, tinted with the text colour. The five kind glyphs belong to the same set.
- **Fonts.** Ship static instances, not full variable files (Bricolage 500/650/750, Newsreader 400, 400 italic, 600, Geist Mono 400/500), Latin subset, with system fallback for other scripts. This keeps startup and memory low and avoids uneven variable-axis support across platform text stacks.
- **Colour.** Tokens are authored in OKLCH; use the sRGB hex values above. Keep the token names so themes stay a table swap.
- **Lists.** Virtualise blocks. Lay out margin notes only for visible blocks and resolve anchors lazily.
- **AI work stays off the UI thread** and is debounced. Never start a read from a keystroke handler. Respect OS low-power mode as on-demand only.
- **Keys** go to the system keychain (Keychain, Credential Manager, Secret Service). The settings copy promises this.
- **Hover is never the only way in.** Block handles appear on hover, but every handle action has a key and a palette entry.

## 10. Files and caveats

- `mockup.html`: all frames, light and dark, one file, no scripts needed to read it (a small script flips themes). Web fonts load from Google Fonts; without network it falls back to system faces.
- `desktop-main.png`, `desktop-palette.png`, `desktop-blocks.png` (slash menu and block drag), `mobile.png`, `settings.png`, `dark.png`, `focus.png`: rendered at 2x with headless Chromium. To re-render one frame: `chrome-headless-shell --headless --force-device-scale-factor=2 --window-size=1488,1148 --screenshot=desktop-main.png "mockup.html?shot=desktop-main"` (window size is the frame plus 48).
- Sample content is illustrative. Model ids, note counts and dates are placeholders. The essay is a draft with deliberate flaws for the reader to catch.
- Hallmark was used for the rules (OKLCH tokens, tinted neutrals, three faces, roman headings, restrained motion, no fabricated marketing claims). Two deliberate departures: window and phone frames are drawn because the brief asks for realistic frames, kept neutral (grey window controls, no notch); and the five annotation hues exceed "one accent" because they encode data, each confined to an underline, a glyph and a label. No `.hallmark/log.json` or root `tokens.css` was written, because the brief limits output to this folder; the token tables above stand in for it.
