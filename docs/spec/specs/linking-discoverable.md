# Linking notes without knowing `[[`: name the action, keep `[[` as the expert shortcut

Status: built 14 Dec 2026. The owner answered §9 the same day (recorded
under §9) and approved the build; §8 was the build order, followed in
commits. One addition beyond the proposal: a playable tutorial welcome
note, "A short tour of the editor" (owner, 14 Dec 2026), which opens
first when the welcome notes are imported. Mockup:
[`design/mockup-linking.html`](../../../design/mockup-linking.html) (desktop and
phone, light and dark, before and after for every surface in §2).

Owner, 14 Dec 2026: "the suggestion to the user to use '[[' to link notes also
can be confusing and unclear". Delupad is for non-technical writers; `[[` is a
wiki/Obsidian convention most people do not know.

## 1. The decision in one page

One name for the action everywhere: **Link to a note**. One name for what the
other note shows: **Linked here** (already the sidebar and Connections-panel
name). `[[` stays in the file format and as a typed shortcut, but in user-facing
copy it is always second, after the action and after `@`:

> Link to a note: type `@` or `[[` and pick one.

Three visible doors into the same picker, so nobody has to recall syntax:

| Door | Where | Today |
|---|---|---|
| Slash menu `/` | New item **Link to a note** (the existing item labelled "Link" is renamed **Link to a website**) | No note item; "Link" opens the web-address panel |
| Selection bar | Desktop floating bar and phone Aa group gain **Link to a note** beside the renamed **Link to a website** | One "Link" action (web address only); on the phone its glyph is `[[`, which promises a note link it does not make |
| Phone keyboard toolbar | The `[[` key becomes a chain-link icon over a "Link" label, tooltipped "Link to a note", opening the same picker | A mono `[[` key with no label |
| Typing `@` | Already opens the picker and inserts a link chip; now headed "Link to a note" like the `[[` picker already is | Works silently: no hint anywhere names `@` |
| Typing `[[` | Kept working, demoted in copy to the second trigger | The only trigger most copy names |

Nothing about storage changes: links still save as `[[title]]` /
`[[title|label]]` Markdown (`crates/delu-md`, `crates/delu-doc` untouched), so
Obsidian vaults look identical before and after.

## 2. Audit: every user-visible `[[` today

Method: every `[[` string and link action in `apps/delu-pad/src` and the
welcome library, read in source (the GPUI canvas renders exactly these
strings). Rendered at issue time: phone layout is the compact 390-wide shell;
desktop strings are the same literals at 1280+.

| # | Surface | Today (file) | Problem |
|---|---|---|---|
| 1 | Connections panel, empty (desktop column and phone sheet) | "No connections yet" / **"Link with [[, or keep writing."** (`delu_graph/ui/panel.rs:2270`) | Names syntax, not the action; `@` never mentioned |
| 2 | Graph empty, 0 notes | "Write a few notes and link them with [[. The graph fills in as you go." (`delu_graph/ui/graph_view.rs:2667`) | Same |
| 3 | Graph empty, 1 note | "Write another and link the two with [[…" (`graph_view.rs:2662`) | Same |
| 4 | Graph empty, ≥2 notes, none connected | "Link two with [[ and the graph starts there." (`graph_view.rs:2655`) | Same |
| 5 | Graph first-open card (loose wording) | "…each one joins in the moment you link it with [[." (`graph_view.rs:2532`) | Same |
| 6 | Loose notes panel help | "Not tied to anything yet. Link one with `[[` and it joins the graph." (`delu_graph/ui/loose.rs:319`) | Same; a key cap is the only hint |
| 7 | Phone keyboard toolbar | Mono `[[` key, 14 px (`delu_mobile/toolbar.rs:181`, pressed in `layer.rs:345`) | A glyph only a wiki user can read; no label or tooltip |
| 8 | Touch selection bar, Aa group | `[[` glyph (`delu_mobile/layer.rs:570`) dispatching the **web-address** panel (`BarItem::Link` → `k::Link`, `selection.rs:38`) | Glyph says "note link", action makes a web link |
| 9 | Desktop selection bar | Chain icon, tooltip "Link" (`editor/overlays.rs:2446`), opens the web-address panel (`editor/link.rs:225`) | "Link" alone cannot mean both link kinds |
| 10 | Slash menu | Item "Link" (`editor/menus.rs:204`) opens the web-address panel (`editor/view.rs:2465`); the reduced Delu set (`menus.rs:596`) has no link item at all | There is no "Link to a note" slash item |
| 11 | Command palette chip | Chip `[[` / "Links" sets the query to `[[` (`delu_palette.rs:1974`) | `compute_palette_rows` special-cases `#` and `>` but not `[[`, so the chip searches for titles containing `[[`: an empty result with a confident label |
| 12 | Command palette command | "Add link / to the selected text" (`delu_palette.rs:370`) opens the web-address panel | No palette command links to a note |
| 13 | Typing `@` | Opens the note/folder picker, inserts a link chip (`editor/links.rs:147`, `pick_mention` `:329`) | The friendliest trigger is the invisible one: nothing names it |
| 14 | Typing `[[` | Opens the same picker with a "Link to a note" header (`editor/links.rs:386`) | The one plainly named surface already exists — behind the syntax |
| 15 | Welcome: Markdown basics | "Link to another note with two brackets… shows the link back as a backlink." (`welcome/Learn/Markdown basics.md:45`) | "two brackets" assumes the convention; "backlink" is jargon this app does not use elsewhere |
| 16 | Welcome: Shortcuts and tips | Table row "Link a note \| `[[`"; tip "Link ideas as you go with `[[double brackets]]`. Backlinks do the filing." (`welcome/Learn/Shortcuts and tips.md:8,15`) | Same two problems |
| 17 | README | "Link notes with `[[note]]` links." (`README.md:19`) | First public sentence about linking teaches syntax |
| 18 | DESIGN.md mirrors | Empty-Graph example `:494`, palette chips `:658`, loose/empty wordings `:806,810,812` | Spec record of the same strings; must move with the code (§8 slice 1) |
| 19 | Getting started flow | Screens teach `#` and `/` chips; linking is never mentioned (`getting_started.rs`, screen 2) | First-run silence: linking is discovered only by hitting an empty state |
| 20 | Phone top-bar graph icon | Tooltip "Links" (`delu_mobile/shell.rs:2213` area) opens the Connections panel | Adjacent naming, not the linking action; left alone in this proposal (§9 Q5) |

What already works and is kept: `@` opens the picker (`links.rs:147`); `[[`
opens it too (`links.rs:148`); both insert a chip that saves as `[[…]]`;
the `[[` picker's header already reads "Link to a note" (`links.rs:395`);
"Linked here" is already what the other note calls the incoming list
(`delu_graph/ui/panel.rs:1589`, sidebar section label in DESIGN.md:217).
The gap is naming and doors, not machinery.

## 3. Research (accessed 14 Dec 2026)

| App | How linking to a note/page is exposed | Visible label? | Typed triggers |
|---|---|---|---|
| Notion | Help lists `@`-mention first, `[[`, then `+`; `/link` inserts a "Link to page" block via slash or the hover `+` menu ([Notion Help, "Links & backlinks"](https://www.notion.com/help/create-links-and-backlinks)) | Yes: "Link to page" | `@`, `[[`, `+`, `/link` |
| Apple Notes | Edit › Add Link opens a labelled dialog ("Link to a note: start typing the title"); `>>` is only a tip ([Apple Support, "Add links in Notes on Mac"](https://support.apple.com/guide/notes/add-links-apde615d29c2/mac)) | Yes: menu command + dialog | `>>` (secondary) |
| Craft | "@ Command" is the documented way; "Typing `[[` will convert to `@`, and the same dropdown will appear" ([Craft Help, "Links and Backlinks"](https://support.craft.do/en/organize-and-find/linking)) | `@` is the named command | `@`, `[[` → `@` |
| Bear | "Wiki Link": type `[[`, pick from autocomplete; web links via Cmd+K or the keyboard shortcut bar's link button ([Bear FAQ, "How to link notes together"](https://bear.app/faq/how-to-link-notes-together/)) | No note-link label; the shortcut bar button is the visible door on touch | `[[`, Cmd+K (web) |
| Obsidian | Type `[[` or select text and type `[[`; Command palette "Add internal link" ([Obsidian Help, "Internal links"](https://obsidian.md/help/links)) | Palette command only | `[[` |
| Logseq | Page reference by "placing its name between [[double brackets]]"; block references with `((…))`, also by right-click "Copy block ref" ([Logseq docs, "The basics of block references"](https://github.com/logseq/docs/blob/master/pages/The%20basics%20of%20block%20references.md)) | Right-click copy only | `[[…]]`, `((…))` |
| Google Docs / Word | Insert › Link, toolbar chain button, Cmd/Ctrl+K; the dialog asks for Text and Link ([Google Docs Editors Help, "Work with links & bookmarks"](https://support.google.com/docs/answer/45893?hl=en)) | Yes, everywhere linking lives | Cmd/Ctrl+K |

NN/g, recognition over recall: "Recalling items from scratch is harder than
recognizing the correct option in a list"… "Command-line interfaces are based
on recall" — the fix is visible chrome: commands shown, then picked
([Budiu, NN/g, 15 Jan 2024](https://www.nngroup.com/articles/recognition-and-recall/)).
A typed `[[` with no visible door is a command line of two characters.

NN/g, accelerators: an accelerator is "an additional, alternate way" —
"those users who never discover the accelerator should be able to complete
the same task in another way"; show shortcuts inline next to the command,
styled differently, "so expert users can quickly spot them while novice
users can ignore them" ([Harley & Krause, NN/g, 18 Oct 2024](https://www.nngroup.com/articles/ui-accelerators/)).
That is exactly `@`/`[[` after this change: the button and the slash item are
the way; the typed triggers are accelerators, hinted inline (`@ or [[`)
beside the action, never instead of it.

Pattern across the table: every app that serves non-technical writers leads
with a labelled command or a one-character mention (`@`, `>>`, Insert › Link)
and treats bracket syntax as the expert path. Delupad today is the Obsidian
row with a phone toolbar glyph on top.

## 4. Proposal: mechanics per surface

Storage and the picker engine do not change. `MentionKind::At` and
`MentionKind::Wiki` both keep working; the `[[` picker keeps its header.

1. **Picker header and footer for both kinds** (`editor/links.rs:386`): show
   "Link to a note" for `@` too, with a muted right-aligned hint `@ or [[`,
   and a one-line footer: desktop "Click a note, or press Enter, to link to
   it · Esc to cancel", phone "Tap a note to link to it · tap outside to
   cancel" (§10: without the footer a cold reader cannot tell tap from
   Enter). The header is the teaching moment: whichever trigger the writer
   used, the picker names the action, shows the other trigger, and says
   how picking works.
2. **Slash menu** (`editor/menus.rs`): add SlashKind handling for a new item
   **Link to a note** (icon: link, keywords `note page mention connect`),
   placed before the website item. Picking it clears the slash query and
   opens the `@` picker at the caret (the `touch_insert("@")` path the phone
   toolbar already uses). Rename the existing "Link" item to **Link to a
   website** (keywords add `website web`). The reduced Delu set
   (`DELU_SLASH`, `menus.rs:596`) gains the same item so the two menus
   cannot drift on this.
3. **Selection bars**: two actions where there is one.
   - Desktop (`editor/overlays.rs` `toolbar`): the chain toggle becomes
     **Link to a note** (opens the picker with the selection as the display
     label, `[[target|selection]]` on pick; Esc leaves text untouched), and
     a globe toggle beside it is **Link to a website** (the old chain
     panel, retitled — globe so the pair can be told apart at a glance).
   - Touch Aa group (`delu_mobile/selection.rs` `bar_slots`,
     `delu_mobile/layer.rs` `bar_item`): the `[[`-glyph `Link` item is
     replaced by a text item **Link** that opens a second step in the same
     bar: **Link to a note** and **Link to a website** as labelled rows
     (Back returns to the format group). Two full labels cannot join Cut,
     Paste, B and I in one 390-wide row, so they get the step; the step
     itself (~290 px) fits 390 and 320. With no selection the note row
     inserts `@` at the caret; with a selection it wraps the selection as
     above.
   The desktop bar's width table (`toolbar_widths`, `design/toolbar.rs`)
   grows one toggle; the phone bar at 390 and 320 must still fit (test ids
   in §7).
4. **Phone keyboard toolbar** (`delu_mobile/toolbar.rs` `key_button`): the
   WikiLink key draws the chain-link icon over a 9 px "Link" label instead
   of mono `[[`, tooltip "Link to a note", press inserts `@` (picker with
   folders, as typing `@` does). Position between Italic and Todo
   unchanged; Reduced mode same. The label is the §10 cold-read fix: an
   unlabelled chain key was guessed, not recognised.
5. **Palette** (`delu_palette.rs`): chip symbol `@`, label "Link to a note";
   pressing it runs a new command **Link to a note** (sub "insert a link to
   another note") that closes the palette and opens the `@` picker at the
   caret — the chip stops setting a query nothing matches. Rename "Add
   link" to **Link to a website**, sub unchanged.
6. **Empty states and welcome copy**: §5 strings, verbatim. Where the
   component already lays out key caps (loose panel, `delu_graph/ui/loose.rs:319`),
   `@` and `[[` render as two caps with "or" between; elsewhere plain text.
7. **Getting started** (optional slice, §9 Q3): screen 2's tappable chips
   gain `@ link to a note`, demonstrating the picker over the sample page.
   Owned by `getting-started.md`; needs its §2 screen-2 row updated in the
   same commit if picked.

Deliberately not proposed: changing the saved format, removing `[[` typing,
renaming "Connections"/"Linked here", or touching the CLI's `[[…]]`
(`apps/delu-cli` speaks to files, not to writers mid-sentence).

## 5. Final copy (exact strings for the build)

| Surface | Before | After |
|---|---|---|
| Connections empty body (`panel.rs:2270`) | Link with [[, or keep writing. | Link to a note — type @ or [[ — or keep writing. |
| Graph empty, 0 notes (`graph_view.rs:2667`) | Write a few notes and link them with [[. The graph fills in as you go. | Write a few notes and link them together. In a note, type @ or [[ and pick one to link to. The graph fills in as you go. |
| Graph empty, 1 note (`graph_view.rs:2662`) | Write another and link the two with [[. The graph fills in as you go. | Write another note and link the two together: type @ or [[ in one and pick the other. The graph fills in as you go. |
| Graph empty, ≥2 notes (`graph_view.rs:2655`) | None of your {n} notes connect yet. Link two with [[ and the graph starts there. | None of your {n} notes connect yet. Link two together — type @ or [[ in one and pick the other — and the graph starts there. |
| Graph first-open card (`graph_view.rs:2532`) | …each one joins in the moment you link it with [[. | …each one joins the graph the moment you link to it from another note (type @ or [[). |
| Loose panel help (`loose.rs:319`) | Not tied to anything yet. Link one with [[ and it joins the graph. | Not tied to anything yet. Link to one from another note (type @ or [[) and it joins the graph. |
| Welcome, Markdown basics (`Markdown basics.md:45`) | Link to another note with two brackets, like [[Welcome to Delupad]]. The note you link to shows the link back as a backlink. | To link to another note, type @ (or [[) and pick its title, like [[Welcome to Delupad]]. The other note lists your link under Linked here. |
| Welcome, Shortcuts table (`Shortcuts and tips.md:8`) | Link a note \| `[[` | Link to a note \| `@` or `[[` |
| Welcome, Shortcuts tip (`Shortcuts and tips.md:15`) | Link ideas as you go with `[[double brackets]]`. Backlinks do the filing. | Link ideas as you go: type @ or [[ and pick a note. The other note shows it under Linked here. |
| README (`README.md:19`) | Link notes with `[[note]]` links. | Link notes together — type @ or [[ and pick a note; the other note shows it under Linked here. |
| Slash item (new) | — | Link to a note (hint `@`) |
| Slash item (renamed) | Link | Link to a website |
| Palette chip | `[[` Links | `@` Link to a note |
| Palette commands | Add link / to the selected text | Link to a website / to the selected text; plus Link to a note / insert a link to another note |
| Picker header (`links.rs:395`) | Link to a note (Wiki kind only) | Link to a note (both kinds) + hint `@ or [[` |
| Picker footer (new) | — | Desktop: Click a note, or press Enter, to link to it · Esc to cancel. Phone: Tap a note to link to it · tap outside to cancel |
| Phone toolbar key | mono `[[` key, no label | Chain-link icon over a "Link" label. No tooltip: touch keys carry none, and the label is the affordance (owner answer 2; amended after build, review S3) |
| Selection tooltips/rows | Link (`[[` glyph on touch) | Link to a note · Link to a website |

DESIGN.md mirrors move in the same commit as their code: `:494` example to
the §5 Graph-empty-0 wording, `:658` to "`@` notes", `:806` `:810` `:812`
to the §5 wordings.

## 6. Mockup guide

`design/mockup-linking.html`, one board, light/dark toggle, each surface as
a before/after pair (desktop 1280-class frames, phone 390 frames):

1. Slash menu open in a desktop note — note item new, website item renamed.
2. Picker after typing `@` — before: bare list; after: "Link to a note" header with `@ or [[` hint.
3. Desktop selection bar — before: one chain toggle; after: two toggles with tooltips spelled out.
4. Phone keyboard toolbar strip — before: mono `[[` key; after: chain-link key.
5. Phone selection Aa group — before: `[[` glyph row; after: two labelled rows over a selected phrase wrapped as a link label.
6. Palette (phone) — before: `[[` Links chip; after: `@` Link to a note chip over the two commands.
7. Graph empty (desktop) — before/after body copy.
8. Connections empty (desktop panel and phone sheet) — before/after.
9. Loose notes header — before/after with key caps.
10. Welcome notes — Markdown basics paragraph and Shortcuts table/tip, before/after.
11. Phone editor, picker open (the after frame cold readers judge).

## 7. Acceptance criteria (when built)

- `rg 'Link with \[\[|link them with \[\[|Link two with \[\[|Link one with|two brackets|double brackets|Backlinks do|backlink' apps/delu-pad/src apps/delu-pad/welcome README.md DESIGN.md` returns nothing outside tests and format code (`delu-doc`/`delu-md` keep `[[…]]` by design).
- Slash: typing `/` lists "Link to a note"; picking it opens the picker at the caret and inserts a chip that saves as `[[title]]`; Esc leaves the text untouched. "/link" finds both link items.
- Selection: "Link to a note" on a selection inserts `[[target|selection]]`; with a caret it inserts at the caret. "Link to a website" still opens the URL panel in both bars.
- Palette chip and command open the picker at the caret (no `[[` query is ever set); the chip row still fits 390 and 320 (existing `surfaces.rs` chip test).
- Phone toolbar key shows the link icon over its "Link" label, tooltip
  "Link to a note"; the touch Aa bar fits 320 (`phone_selection` fit test)
  and 390.
- Picker header and footer appear for `@` and `[[` alike; empty-library
  welcome still renders its live `[[Welcome to Delupad]]` example chip.
- File format unchanged: `cargo test -p delu-doc -p delu-md` link round-trips pass untouched; an Obsidian-authored `[[Note|label]]` still renders as a chip.
- Scoped checks per CLAUDE.md: `cargo clippy -p delu-pad --all-targets -- -D warnings`, `cargo test -p delu-pad` (formatting, phone, phone_selection, surfaces, palette suites), `cargo xtask guard brand`, `cargo xtask fmt`.
- Cold read (§10 of the build, done for this proposal): a reader shown only the after screenshots can say how to link two notes, unprompted, on desktop and phone.

## 8. Build order (built 14 Dec 2026)

1. Copy only: §5 strings in `panel.rs`, `graph_view.rs`, `loose.rs`,
   welcome notes, README, DESIGN.md mirrors. Updates render tests that
   assert the old strings.
2. Picker header both kinds; slash items (new + rename, both menus);
   palette chip + two commands. Tests: `render_tests/formatting.rs`
   (picker), slash filter tests in `editor/menus.rs`.
3. Selection bars (desktop toggle + touch Aa rows) and the phone toolbar
   key icon/tooltip. Tests: `render_tests/phone_selection.rs`,
   `delu_mobile/selection.rs` width tests, `surfaces.rs` chip test.
4. Optional: getting-started screen 2 chip (§9 Q3).

Each slice is copy-and-chrome only: no new dependency, no format change, no
timer, no idle cost (CONSTITUTION Articles 1–4 unaffected; the only new
pixels are one toolbar toggle and one slash row, drawn on demand).

## 9. Open questions for the owner

1. Slash order: "Link to a note" before "Link to a website" (proposed —
   this is a notes app), or keep today's order with the rename only?
2. Phone keyboard toolbar: chain icon over a 9 px "Link" label (proposed
   after the §10 cold read, where the unlabelled key was only guessed), or
   icon-only with tooltip? The label costs nothing at 48 px height; owner
   to confirm it does not crowd neighbours.
3. Getting started screen 2: add the `@ link to a note` demo chip now, or
   leave first-run linking to the empty states?
4. `@` inserts a document-link mark; `[[` inserts `[[title]]` text. Both
   save as `[[…]]` today. Converge `@` onto the wikilink insert in the
   same slice, or keep both write paths (smaller diff, two paths to test)?
5. Phone top-bar graph icon tooltip "Links" → "Connections" to match the
   panel heading, or leave it (it is navigation, not the linking action)?

Answers, 14 Dec 2026: (1) note-link before website-link in the slash menu;
(2) phone toolbar key gets icon + "Link" label; (3) add the `@ link to a
note` chip to Getting started screen 2; (4) phone Graph tooltip becomes
"Connections"; (5, delegated) converge `@` note picks onto the wikilink
insert — one write path; folder picks keep the document link. Built as
answered.

## 10. Cold read

Done for this proposal before handover, 14 Dec 2026. Method: rendered
`design/mockup-linking.html` in the Orca browser (desktop width, 390 px
device emulation, light and dark); screenshots with board captions
stripped went to a fresh subagent with one question: "I want to link to
another note (Zoning basics). From these pictures only, what exactly do I
do, on a phone and on a desktop?"

First read: the `@`/`[[` route, the picker and the target row were
derivable on both form factors, but four steps were guesses: how the
desktop slash menu opens (no `/` in frame), tap-vs-Enter confirmation (no
picker footer), the phone toolbar key (unlabelled chain icon, confused
with the top-bar graph icon), and the result (no pictured chip). Fixes
folded into the mockup and §4/§5: `/` typed at the caret in the slash
frames, picker footers (both platforms), the toolbar key carries a "Link"
label, a finished chip pictured in the phone frame, the `@ or [[` hint
enlarged, and shotmode hides board furniture (theme toggle, footer) that
had leaked into the screenshots.

Second read (fresh subagent, updated screenshots): phone route fully
derivable (type `@`/`[[` or tap Link → "Link to a note" picker → tap
"Zoning basics" → chip in the sentence); desktop derivable both ways
(`/` menu → "Link to a note", and type `@` → click or Enter, Esc cancels).
Accepted residues, recorded not hidden: the sidebar row of the same name
opens the note rather than inserting a link (the picker header is the
distinguisher); slash-menu-to-picker is one cross-frame inference; the
phone has no Esc, hence "tap outside to cancel". The `@zon` query wording
in the first mock (`@zon` with unfiltered rows) was corrected to a bare
`@` trigger, matching the picker's recent-first list.

Review round (audit-deferred/REVIEW-linking.md, 14 Dec 2026; fixes on top
of the build): B1 welcome-import tests now count Markdown pages and expect
the tour first (behaviour was already right). B2 the tour only teaches
paths the shipped app has: the Delu slash menu's real rows, Table via
right-click/⌘⌥A, `1.` typing for numbered lists; Columns, Countdown,
Button and Date reminder sections removed (no shipped path reaches them
from a Markdown note). B3 palette chips are compact on the phone so all
four fit on-row at 360 and 390, and the surfaces fit test is back to
requiring every chip inside the row. S1 getting-started.md now accounts
for the screen-2 `@` chip as preview text (89/90 budget unchanged). S2
fixed in code: **Link to a website** is now a shipped Delu slash row, so
`/link` finds both kinds as §7 requires. S3 amended above. Known edge,
recorded: picking a folder from a selection-opened picker drops the
selected words (the folder document link shows the folder title); note
picks wrap the selection correctly.
