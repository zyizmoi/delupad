# Empty states and finding the command panel

Status: owner decisions made 14 Dec 2026 (Q1 = A, Q2 = P with the sidebar rule in §6, Q3 direct create, Q4 keep trash illustration). Implementation follows §7–§8.
Mockup: [design/mockup-empty-folder.html](../../../design/mockup-empty-folder.html).
Audit captures: [design/empty-folder-audit/](../../../design/empty-folder-audit/) (web build on a fresh origin, 1280 and 390, light and dark, 13–14 Dec 2026; built-state captures `11`–`16` added 14 Dec 2026).
It amends DESIGN.md §7 "Empty states" (the anatomy there is quoted in §3) and the copy rules in DESIGN.md §2. Files named in §8 are the implementation surface when the owner approves.

## 1. Research (read 14 Dec 2026)

### Empty states and the primary action

- Nielsen Norman Group, Kaplan, "Designing Empty States in Complex Applications: 3 Guidelines" (19 Sep 2021): an intentionally designed empty state should (1) communicate system status, (2) provide in-context learning cues, and (3) "provide direct pathways for getting started with key tasks" — the article's good example is a *Create* button inside the empty state, with a secondary *Learn more* link. Totally blank containers "create confusion and decrease user confidence". <https://www.nngroup.com/articles/empty-state-interface-design>
- Apple HIG, Toolbars (updated 16 Dec 2025): "Use the `.prominent` style for key actions such as Done or Submit… Only specify one primary action, and put it on the trailing side of the toolbar." Apple has no floating action button; the prominent toolbar button is its one-primary-action equivalent. <https://developer.apple.com/design/human-interface-guidelines/toolbars>

### The floating action button

- Material 3, Floating action button guidelines: "Use a FAB for the most important action on a screen; it appears in front of all other content." One FAB per screen, for the single primary action (Create, Reply). <https://m3.material.io/components/floating-action-button/guidelines>
- Practitioner critique, Kroes, "Floating Action Buttons are bad, and what to do instead": FAB placement at the end of the page makes keyboard reach poor (long tab path). <https://www.erikkroes.nl/blog/floating-action-buttons-are-bad-and-what-to-do-instead-1>

### Making a keyboard-only command panel discoverable

- Nielsen Norman Group, Kaley, "UI Copy: UX Guidelines for Command Names and Keyboard Shortcuts" (3 Mar 2019): shortcuts accelerate frequent tasks, but "UI copy and familiar conventions are needed to make users aware of these time savers and remember them"; show the shortcut beside the command (tooltip/menu), keep command labels short verb phrases, avoid vague names ("New" alone is called out as too general where a noun can be added). <https://www.nngroup.com/articles/ui-copy/>
- Setproduct, "Command Palette UI Design, 8 States and 10 Teardowns" (25 Sep 2026), trigger rule: "The visible trigger sits in the header as a clickable button styled to look like a search field, with the shortcut printed on the right… Printing the binding on it is the cheapest adoption tool you have." <https://www.setproduct.com/blog/command-palette-ui-design-guide>
- Apple HIG, Search fields (updated 8 Jun 2026): on macOS/iPadOS, "Put a search field at the trailing side of the toolbar" for cross-column search or at the top of the sidebar to filter navigation; placeholder text should say what can be searched. <https://developer.apple.com/design/human-interface-guidelines/search-fields>

### How shipped apps do it

- Notion Help, Search: "Click `Search` at the top of your sidebar"; the same window opens with ⌘P (⌘K when not in a block). A labelled sidebar entry is the documented front door. <https://www.notion.com/help/search>
- Obsidian Help, Quick switcher: ⌘O on desktop, File → Open Quickly in the app menu, and on mobile "tap the plus icon at bottom center of the app" when not editing. Keyboard-first, with a menu item and a touch affordance as twins. <https://obsidian.md/help/plugins/quick-switcher>
- Linear enablement guide, Navigating Linear: the command menu is presented as ⌘K-first ("Press `Cmd + K`… then type the page or action you need"). <https://linear.app/enablement/guide/navigating-linear>
- VS Code user interface docs: Command Palette ⇧⌘P is "the most important key combination to know"; VS Code also carries the search box in the title bar. <https://code.visualstudio.com/docs/getstarted/userinterface>

### Where sources disagree, and what this spec takes from each

Material gives the one primary action a floating button; Apple gives it a prominent toolbar button and no float. Both enforce one primary action per screen. Delupad takes Apple's side (its chrome already is toolbar/sidebar shaped, DESIGN §5) and Material's rule (never two competing primaries — §6): in an empty folder the centred "New note" is the primary action, so a palette FAB would either duplicate or fight it. NN/g and the Setproduct teardown agree that a shortcut alone does not teach itself; the shortcut must be printed on a visible, labelled twin (button or field). Obsidian's mobile plus icon and Notion's sidebar Search confirm the twin pattern on touch and desktop respectively.

## 2. Audit: what Delupad does today

Captured in the web build (fresh origin on 127.0.0.1:8840, demo library, an "Untitled folder" created in Essays through the header "+" → Folder), 1280×800 and 390×844, light and dark. Captures in `design/empty-folder-audit/` (`01`–`07`).

| Surface | Today | Evidence |
|---|---|---|
| Empty folder, desktop | 120 px illustration (`illus/empty-list.svg`: blue tray and document, off-token blue) centred, caption "This folder is empty" at 13 px (`trash::empty_state`, `folders.rs` `render_folder`). No button in the pane. Only creation path: 32 px unlabeled "+" in the folder header (`folder_header.rs`, tooltip "New ⌘N"), opening a menu (Markdown / Folder / Import ›). | captures 01 (light), 02 (dark), 07 (menu) |
| Empty folder, phone (390) | Same illustration + caption. Five unlabeled icons in the 48 px top bar ("+", grid, search, "…", "×"); the folder title already truncates. No bottom action; the labelled "New note" pill exists only on the library screen (`delu_mobile/shell.rs` `phone_library_footer`, `lib-new`). Touch has no hover, so "+" is unnamed. | captures 03 (light), 04 (dark) |
| Empty library | No empty library bundle ships in the web build: `?lib=delu-empty-probe` returns 404 for the `.qmdb`. In code, an empty default view renders the same illustration+caption (`View::Default` → `render_folder` with no children), and first launch is gated by Getting started. | probe capture, 14 Dec 2026; `app.rs` default view |
| Empty search (palette) | "Nothing matches. Try fewer letters." with prefix chips (`> Commands`, `# Tags`, `[[ Links`, `/ Blocks`) and footer key hints (`delu_palette.rs`). | capture 06 |
| Quick pages empty (Today/Inbox/Pinned) | Heading + count, then one 14 px ink-3 line "Nothing here yet" (`delu_shell.rs` `render_quick_page`). | code, `delu_shell.rs:1666` |
| Command panel, desktop | Sidebar top carries a labelled fake field "Search or jump to… ⌘K" (`delu_shell.rs:1213`); clicking opens the palette (`FocusSearch`). The note top bar has no palette entry; the folder top bar has a search icon button only (tooltip "Search notes ⌘K", `folder_header.rs`). With the sidebar hidden (focus mode, expanded with sidebar closed) only ⌘K remains. Getting started's five screens never mention ⌘K or the palette (no match in `getting_started.rs`). | captures 01, 05; code |
| Command panel, phone | Library screen has the labelled search field at the top (`delu_mobile/shell.rs:1453`). The note dock search is an icon-only 48 px circle (`bb-search`, `delu_mobile/bottom_bar.rs:93`): no label, and touch has no tooltip. | code |

Findings:

1. The folder empty state states the truth ("This folder is empty") but offers no next step — the exact failure NN/g's third guideline names. The palette's no-results state already does state-plus-next-step correctly.
2. The only creation affordance is a 32 px unlabeled icon in the corner; on a phone it is one of five identical icons and its tooltip can never show.
3. The current illustration contradicts DESIGN §7 ("No illustrations, no mascots" for empty states) and uses off-token blue. The folder page list empty (`folder_page.rs`) reuses the same illustration with the generic caption "Nothing here yet" (`当前列表暂无内容`).
4. The palette entry exists and is labelled on desktop — but only inside the sidebar, worded as search-only, and absent from the note top bar, focus mode, and (labelled form) the phone dock. The gap is distribution and wording, not existence; the FAB question is therefore "add a floating twin?" not "add any twin?".

## 3. Rules this spec keeps

- DESIGN §7 empty-state anatomy: centred block 360 wide at about 44% height; 44 px `--paper-3` tile (radius 10) with a 22 px icon; heading 19/700 −0.02 em; body 14/1.5 `--ink-2`; at most one default (primary) button. "Say what is true and what to do next. Don't show sample content. No illustrations, no mascots."
- DESIGN §1: let the UI do the talking; copy short, only what the UI cannot say. DESIGN §2: sentence case, no full stop on buttons, one word per thing ("New note" everywhere, never "New"/"Create" synonym drift).
- DESIGN §9 motion: entry is one shot (fade + ≤8 px nudge on the long token, 240 ms card token), nothing loops at rest, reduced motion drops travel. Press feedback 90 ms. Focus ring instant.
- CONSTITUTION Articles 1–2: no new dependency, asset, timer, or idle wake-up. The centred block is text layout the app already performs; the illustration SVG leaves this surface.

## 4. Empty folder: options

Common to all: the header "+" and its create menu (Markdown / Folder / Import ›) stay exactly as today for non-empty folders, so the folder page reads as one system (mockup frame A5). ⌘N on a folder page creates a note in that folder (existing "New note here" behaviour; §7 AC-3 makes it a test).

### Option A — centred block, one primary button (chosen, owner 14 Dec 2026)

Tile (folder icon) → heading "This folder is empty" → body "Add a note, a folder, or import something." → primary ink button "+ New note ⌘N" (34 px desktop Lg button, radius 6 — recorded deviation from the 36 px/8 first drafted: the design system's prominent sizes are Default 28 px and Lg 34 px, and a one-off 36 px button would be a second convention) → ghost row "New folder" · "Import…". The primary creates a Markdown note in the folder directly, caret in the title; it does not open the create menu. On a phone: same block, primary 48 px touch button "New note" (no shortcut hint), ghost actions 48 px. The block takes keyboard focus on landing (the ring shows under keyboard modality, as everywhere in the app); Enter/Space activates; ⌘N works regardless of focus. Follows NN/g guideline 3 (direct pathway inside the empty state), Apple (one prominent primary, here centred because the pane *is* the task), and DESIGN §7 anatomy verbatim.

### Option B — ghost first page

A dashed 300 px "page" tile with serif placeholder "Start writing" and skeleton lines; click/Enter creates the note with caret ready. Lowest friction, and it shows where words will go. Rejected: DESIGN §7 forbids sample content in empty states and this reads as an editable page before it is one; it needs a button role and label on a fake page for assistive technology; discoverability of "clickable" depends on the dashed border alone. (Obsidian's quick-switcher create-on-Enter works because a typed name already exists; here nothing is typed.)

### Option C — labelled header button only

Replace the header "+" with a primary "New note" button; keep the caption-only centre. Rejected: the action stays in the corner, far from the empty centre the eye lands on; on a phone the bar already truncates the folder title (capture 03) and a labelled button pushes the title to "Untitled…" and evicts grid/close (mockup C2); it also diverges empty vs non-empty headers (the button would have to shrink back to "+" once notes exist, or stay and crowd every folder page).

## 5. Other empties (same component, smaller forms)

- Empty library (default view, no tops): reuse Option A's block with heading "This library is empty", body "Add a note, or import a folder of notes.", primary "New note", ghost "Import…". First launch still shows Getting started first (§2 of the getting-started spec); this block is what remains after it.
- Folder page list view empty: same block as Option A (replaces the `folder_page.rs` illustration reuse). One empty-folder component for grid and list.
- Quick pages (Today/Inbox/Pinned): keep the small form but add the action where one exists: Inbox empty gets a ghost "New note" button under "Nothing here yet"; Today/Pinned stay text-only (no honest primary action). Pinned's honest next step is pinning, which is a context action, not a page action.
- Palette no-results: unchanged. It already states the fact and the next step; §7 AC-9 pins its copy so the folder work does not regress it.
- Trash: unchanged. Deleting is not creating; its bin illustration (`illus/empty-trash.svg`) and caption stay. Recorded here so the folder change does not silently unify unlike surfaces.

## 6. Command panel entry: options

Requirement (owner, 14 Dec 2026): a first-time, non-technical user must find the palette without knowing ⌘K, on desktop and phone, without covering text or competing with "New note".

### Option P — visible search-field trigger, one entry per layout (chosen, with the sidebar rule)

Owner's rule (14 Dec 2026): there is exactly one labelled palette entry per layout state. When the sidebar is open beside the page, the existing sidebar field is that entry and the header shows no second trigger. Only when the sidebar is closed — or hidden by the narrow layout (drawer, phone library screen) — does the header carry the trigger.

1. Rename the sidebar field from "Search or jump to…" to "Search or do anything…" (keeps the ⌘K keycap at its right on pointer layouts; on touch layouts the chip appears only with a hardware keyboard attached, the existing `show_hints` gate, and the phone library field never carries it). The palette already does notes, commands (`>`), tags (`#`), links (`[[`) and blocks (`/`); the old wording undersells commands to exactly the users who need them.
2. Folder page header: the header search control exists only when the sidebar is not beside the page (`!sidebar_beside(layout, sidebar_open)`). In that state it is the same field-styled trigger ("Search or do anything…" + ⌘K keycap, 30 px raised, `--rule-2` border — the sidebar field's existing tokens) at pane widths of 1000 px and up, collapsing to today's search icon button (tooltip "Search or do anything… (⌘K)") below that. When the sidebar is beside the page there is no search control in the folder header at all. The trigger is a button, never a text input: click or Enter opens the palette with the input focused, as ⌘K does today.
3. Note top bar: same rule — the trigger appears only when the sidebar is not beside the page (and never on the phone bar, whose dock pill is P.4). It takes leftover room only (the bar plan's fold order gains it last, after the status words), field form first, icon form when only icon room remains, absent when neither fits; the title floor is never spent on it. In focus mode the bar hides as today and ⌘K still works (DESIGN §10b, unchanged).
4. Phone: the dock search (`bb-search`) is a labelled pill "Search" (icon + text, 48 px, no keycap) at 400 px width and up, and the 48 px icon circle (aria-labelled "Search") below it. The Search word is the first thing the dock gives up; the notes pill never truncates at 360 px and up, with the dock mic present or absent (review B1: the labelled pill at every width starved the notes pill, the dock's only flexible child). "Check me" (pear) is untouched. The library screen's labelled field stays as it is (new copy, still no chip).
5. Getting started, screen 2 ("Start typing"): add one line under the sample — "⌘K finds notes and commands." — on pointer layouts only. Complement only; the permanent entries above carry the requirement.

Width rule (all triggers): the trigger is the first control to shrink (field → icon button) and the title is the last thing to give up room after the existing folder-crumb rule (navigation spec §6.1: folder leaves the crumb first, then title ellipsis; controls never shrink). The trigger never causes title truncation that does not already happen without it at the same width.

Follows: Apple HIG search placement (trailing toolbar / sidebar top, placeholder says what search reaches — here, anything); Setproduct trigger rule (field-styled button, shortcut printed); NN/g UI copy (shortcut printed beside the command, verb phrase "Search or do anything"); Notion/Obsidian twins pattern.

### Option F — floating action button for the palette (rejected)

A 56 px ink FAB (search icon) bottom-right, opening the palette. Rejected for four measured reasons: (1) two primaries — on an empty folder it sits opposite the centred "New note", and Material's own rule allows one FAB for the one action; making the FAB *be* "New note" instead abandons the palette goal. (2) It floats over content at rest (desktop: note cards and the margin column; phone: the dock, and the keyboard when it rises), violating DESIGN §1 "earns its pixels" and §5 "shadows only on transient layers" — a FAB is permanent chrome with a permanent pop shadow. (3) Desktop note apps (Notion, Obsidian, Apple Notes, Bear) ship no FAB; the idiom belongs to Android/Material shells, and Delupad's chrome is toolbar-shaped on every platform (CLAUDE.md: one code path). (4) An icon-only FAB repeats today's unnamed-icon failure on touch. Mockup frames F1/F2 draw it so the owner can judge the collisions directly.

### Option S — sidebar only, renamed (rejected as sole entry)

Keeps the current single entry with the new wording. Rejected: focus mode and closed-sidebar layouts — the layouts a writer actually uses — would still have no labelled entry. Retained inside Option P as one of two entries.

### Option H — one-time hint only (rejected as sole entry)

Rejected as the entry point (decays on skip/forget; NN/g in-context cues still need a permanent control to point at). Adopted as P.5's complement.

## 7. Acceptance criteria

Desktop (pointer + keyboard), folder page:

- **AC-1** An empty folder (grid and list views) shows: 44 px `--paper-3` tile with folder icon, heading "This folder is empty", body "Add a note, a folder, or import something.", primary button "New note" with ⌘N keycap, ghost buttons "New folder" and "Import…". No illustration. (Debug selector `folder-empty` on the block, `folder-new-note` on the primary.)
- **AC-2** Activating the primary (click, Enter/Space when focused, or ⌘N) creates a Markdown note in that folder and opens it with the caret in the title. The folder page then shows the note (non-empty state, AC-5) and the header "+" menu still offers Markdown/Folder/Import.
- **AC-3** "New folder" creates a subfolder here and starts its rename; "Import…" opens the same import submenu the header "+" menu opens, targeting this folder.
- **AC-4** On landing on an empty folder the primary button holds keyboard focus (its ring shows under keyboard modality, per the app's focus-visible rules). Landing focus never steals keys from typing: if a text input or the editor already has focus when the landing retries run, they stop without focusing (bounded retries). Tab order after it: "New folder", "Import…", then the header controls. Esc leaves the folder page per navigation spec (unchanged).
- **AC-5** Non-empty folder: no empty block; header, grid/list, and "+" menu byte-identical in layout to today. Screenshot parity check at 1280 light/dark.
- **AC-6** Entry motion: block arrives once (opacity + ≤8 px rise, 240 ms ease-out); at Motion Off/reduced-motion it is static. No loop, no idle frame requests after arrival (idle probe: CPU unchanged).

Phone (390, touch):

- **AC-7** Same block and copy; primary is a 48 px touch button "New note" with no shortcut hint; ghost actions are 48 px targets. Header keeps today's five icons (folder title may truncate exactly as today, no worse). No dock or FAB appears on the folder page.

Command panel entry:

- **AC-8** Sidebar field reads "Search or do anything…" on desktop and phone library screens: with the ⌘K keycap on pointer layouts, without it on touch layouts (chip only when a hardware keyboard is attached, existing `show_hints` gate). Clicking/tapping it (or ⌘K) opens the palette with input focused; Esc returns focus to the field.
- **AC-9** Header trigger exists only when the sidebar is not beside the page. Folder header, sidebar closed, pane ≥1000 px: field-styled trigger "Search or do anything…" + ⌘K (debug selector `palette-trigger`); below 1000 px pane: today's search icon button with tooltip "Search or do anything… (⌘K)" (`palette-trigger-icon`). Folder header, sidebar beside the page: no search control (`palette-trigger` and `palette-trigger-icon` absent, debug-bounds empty) at every width. At no width does the trigger truncate a title that today's header leaves whole (checked at 600/820/1000/1280 panes, sidebar open and closed).
- **AC-10** Note top bar follows the same sidebar rule and width rule (field → icon → absent, leftover room only, title floor untouched); in focus mode the bar hides as today and ⌘K still opens the palette.
- **AC-11** Phone dock fits at 360 px and up with the mic present: at ≥400 px search is a labelled "Search" pill (icon + text, 48 px, no keycap, `bb-search-label` bounds inside `bb-search`); below 400 px it is the 48 px icon circle with aria-label "Search" and no label element. The notes pill label ("5 notes") is whole at 360 and 390 px in both forms; "Check me" keeps its pear pill and position. (Amended by review B1: the previous "notes pill truncates first" rule starved it to "5 no…" at 390 and ".." at 360.)
- **AC-12** No FAB is drawn in any layout. The palette's no-results copy remains "Nothing matches. Try fewer letters." and the palette footer hints are unchanged.
- **AC-13** Getting started screen 2 carries the line "⌘K finds notes and commands." (desktop/pointer only; omitted on touch layouts). Skipping Getting started never removes AC-8–AC-11.

Copy/locale:

- **AC-14** All new strings go through the existing `tr()`/localisation table (zh + en), sentence case, no full stop on button labels. Fixed vocabulary: "note", "folder", "library" (DESIGN §2). The strings "This folder is empty", "Add a note, a folder, or import something.", "New note", "New folder", "Import…", "Search or do anything…", "This library is empty" are the whole surface; no other copy is added.

Cost:

- **AC-15** No new crate, asset, font, network host, timer, or animation loop. `cargo xtask guard size`-relevant wasm delta expected 0 (text/layout only; `illus/empty-list.svg` stops being used by folder surfaces). Idle CPU/memory probes unchanged (CONSTITUTION Articles 1–2).

## 8. Implementation surface

- `apps/delu-pad/src/folders.rs` `render_folder`: replace the `trash::empty_state` branch with the §4 block (new `folder_empty` helper beside it, shared with the list view).
- `apps/delu-pad/src/folder_page.rs` `render_page_list`: replace its illustration empty with the same helper.
- `apps/delu-pad/src/trash.rs` `empty_state`: unchanged (Q4); the folder block is built in `folders.rs`, not by extending the trash helper.
- `apps/delu-pad/src/folder_header.rs`: header search control gated on `!sidebar_beside(...)`; field trigger at ≥1000 px pane, today's icon below; absent when the sidebar is beside the page.
- `apps/delu-pad/src/delu_shell.rs`: sidebar field copy change; note-bar trigger in the bar plan (sidebar-closed only); `render_quick_page` Inbox-empty ghost button.
- `apps/delu-pad/src/delu_mobile/bottom_bar.rs`: `bb-search` circle → labelled pill at ≥400 px, aria-labelled icon circle below (`SEARCH_LABEL_MIN`).
- `apps/delu-pad/src/getting_started.rs`: screen 2 line under the sample (pointer layouts only).
- Tests beside the code (`#[cfg(test)]`): AC-2/AC-3 creation targets, AC-4 focus, AC-9/AC-10 width collapse points, AC-11 dock fits at 360/390 (icon form) and 430 (labelled form); render tests in `app/render_tests/` for both empty views at desktop and phone sizes, light retained as the render-test theme with token-level dark parity (existing pattern).
- DESIGN.md §7 "Empty states" gains one sentence pointing here (block replaces illustration for task empties); §2's example copy list gains "Search or do anything…".

## 9. Decision record

Owner decisions, 14 Dec 2026.

| # | Question | Options | Pick |
|---|---|---|---|
| Q1 | Empty-folder primary action | A centred block / B ghost page / C header button | **A** (§4): tile, heading, one line, filled "New note ⌘N" primary (direct create), ghost "New folder" and "Import…" below, primary focused on open; non-empty folders unchanged |
| Q2 | Palette entry for non-keyboard users | P visible trigger / F FAB / S sidebar-only / H hint-only | **P with the sidebar rule** (§6): sidebar open → existing sidebar field only (copy "Search or do anything…", ⌘K chip on pointer, none on touch), no second header trigger; sidebar closed/hidden → header trigger (folder + note bars); phone dock labelled "Search" pill; Getting started one-line hint as complement |
| Q3 | Primary button behaviour | direct create / open create menu | **direct create** (fewest steps to words; menu remains on "+") |
| Q4 | Trash illustration | keep / unify with folder block | **keep** (§5) |

Review addendum (14 Dec 2026, post-build review): B1 dock fit rule replaces AC-11's truncate-first rule (above). B2 landing focus gained the typing guard (AC-4). Deviations recorded: primary is the Lg button (34 px, radius 6) not a bespoke 36 px/8 (§4); the Getting started word budget rises 85 → 90 in getting-started.md §3 (hint is pointer-only, phone count unchanged); DESIGN.md §2/§7 updated.
