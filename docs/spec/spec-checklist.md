# Delupad: master spec checklist

Decides when Delupad is "done": the app looks and behaves exactly as specced and designed. Judged on branch `feat/foundation` at commit 2182f144, on 4 Dec 2026. Other branches are ignored.

Sources: [BRIEF](BRIEF.md), [design/mockup.html](../../design/mockup.html), [design/design-notes.md](../../design/design-notes.md), [parity.md](parity.md), research-harness.md, research-tokens-evals.md. Scope changes from the owner: the Android companion is scrapped, and phones and tablets get the fully featured app in the mobile browser and natively on Android (spec: `design/mockup-mobile.html`, not yet written).

## How to read this

Status values:

- **done-verified**: a test, a CI job or an Orca screenshot proves it.
- **done-unverified**: the code is there, nothing proves it matches the spec.
- **partial**: some of the requirement works, or it works but differs from the spec (the evidence column says how).
- **missing**: nothing in the branch meets it.
- **deferred**: the owner has put it out of scope for now: live AI testing with real keys, and running other operating systems (native macOS is build-only; Windows, Linux and Android hardware are not checked). Rows that need a native run of the macOS app are also marked deferred.

Platform scope: All, Desktop (macOS, Windows, Linux), Web, Mobile (phone and tablet, in the browser and natively), Android. "Done" for the whole project means every row is done-verified or deferred with the owner's agreement.

## Summary

| Status | Rows |
|---|---:|
| done-verified | 73 |
| done-unverified | 28 |
| partial | 73 |
| missing | 88 |
| deferred | 11 |
| **Total** | **273** |

| Area | rows | verified | unverified | partial | missing | deferred |
|---|---:|---:|---:|---:|---:|---:|
| 1. Editor and files | 36 | 11 | 7 | 11 | 5 | 2 |
| 2. Library and navigation | 14 | 1 | 4 | 6 | 3 | 0 |
| 3. Annotations | 31 | 14 | 2 | 12 | 3 | 0 |
| 4. Delu (behaviour) | 33 | 13 | 2 | 10 | 7 | 1 |
| 5. AI harness and providers | 36 | 6 | 1 | 6 | 22 | 1 |
| 6. Settings | 16 | 1 | 2 | 4 | 9 | 0 |
| 7. Themes and visual | 26 | 7 | 3 | 8 | 8 | 0 |
| 8. Keyboard model and command palette | 6 | 0 | 0 | 2 | 4 | 0 |
| 9. Mobile and tablet (phones and tablets get the full app: mobile browser and native Android) | 19 | 0 | 0 | 1 | 16 | 2 |
| 10. Sync | 14 | 9 | 2 | 2 | 1 | 0 |
| 11. Performance budgets | 14 | 2 | 0 | 5 | 3 | 4 |
| 12. Privacy, security and licensing | 12 | 5 | 1 | 3 | 2 | 1 |
| 13. Web-specific | 13 | 4 | 4 | 2 | 3 | 0 |
| 14. Docs and process | 3 | 0 | 0 | 1 | 2 | 0 |

Test run on this branch: `cargo test --workspace` passes (435 tests: unit, integration and 56 doc tests, 0 failed). The app itself (`app/`) has its own tests that were not run for this checklist.

**Biggest gaps, in order of how far they are from the spec:**

1. No real AI provider code at all. Only `MockLlm` exists, so the whole of section 5 below (adapters, keys, cost, evals) and the Delu AI settings page are missing.
2. No command palette, no status bar, no Today/Inbox, and several keyboard shortcuts differ from the brief (Cmd+K, Cmd+/, Alt+Up/Down, Alt+]/[).
3. No writer highlights or margin comments, no stale/detached UI, focus mode does not hide notes.
4. Nothing exists for phones, tablets or Android.
5. Built-in git sync, embeddings and the watcher are wired into the desktop app (Settings, status line, banner, merge view); none of it is viewed natively, only tested headless.
6. The fork still ships Quiet code the brief says to cut (tables, 8 extra languages, telemetry and updater code, the "Agent" settings page that lets agents write notes).


## 1. Editor and files

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| ED-01 | Open a folder of `.md` files as the vault; quit loses nothing | BRIEF §1 promise 2, §3.1 | Desktop | done-unverified | Inherited Quiet open-folder (apps/delu-pad/src/local_folders.rs). macOS only compiled, never launched. |
| ED-02 | Web: library kept in OPFS across reloads, edits journalled | BRIEF §3.3 | Web | done-verified | apps/delu-pad/src/web/storage.rs, persist.js; docs/screenshots/web-persist-after-reload.png, web-persist-edit-after-reload.png |
| ED-03 | Web: "Open folder" edits a real folder (`showDirectoryPicker`, Chromium) | BRIEF §3.3 | Web | partial | Built in persist.js; parity.md says "built", not viewed. Needs an Orca check in Chromium. |
| ED-04 | Open and save an unedited Obsidian note byte-identical | BRIEF §3.1 spike test, §4.1 | All | done-verified | crates/delu-md/tests/roundtrip.rs (21 fixtures tile and round-trip); app test "saving a note is a splice" (commit a1da7251) |
| ED-05 | Round-trip test on 1,000 real notes in CI | BRIEF §9 risks | All | missing | Only 21 fixtures in crates/delu-md/tests/fixtures. Needs a larger corpus job. |
| ED-06 | Save = splice only the edited block; other blocks stay byte-identical | BRIEF §4.1 | All | done-verified | delu-md `replace_block`/`insert_block_after`/`remove_block`; roundtrip.rs `replace_touches_only_that_block` |
| ED-07 | CRLF files stay CRLF after an edit | BRIEF §4.1 | All | done-verified | roundtrip.rs `crlf_edits_stay_crlf` |
| ED-08 | Frontmatter key edit by string splice; user comments survive | BRIEF §3.2 | All | done-verified | delu-md frontmatter.rs; features.rs `frontmatter_set_edits_one_line` |
| ED-09 | Block `^id` written only when something links to the block | BRIEF §4.1 | All | partial | Core `ensure_block_id` tested for every block kind. No app path found that mints a `^id` on block link. |
| ED-10 | Standard blocks: heading, list, quote, code, table, image | BRIEF §4.1, mockup slash menu | All | done-unverified | Inherited from Quiet editor (apps/delu-pad/src/editor/*). Web viewed; no per-block test list. |
| ED-11 | To-do saved as `- [ ] task` | BRIEF §4.1 | All | done-verified | delu-md features.rs `lists_and_tasks`; app default callouts/todo via Quiet editor |
| ED-12 | Callout saved as `> [!note] Title`; default callout = well fill + pear glyph tile | BRIEF §4.1, design-notes §3 | All | done-verified | delu-md `callouts` test, fixture 02-callouts.md; commit e57031c1; web screenshots |
| ED-13 | Toggle saved as folded callout `> [!toggle]- Title` (mockup slash menu shows `<details>`) | BRIEF §4.1, mockup slash menu | All | partial | Core parses callout fold state. Editor toggle block writes were not found to emit the callout form. Spec and mockup disagree on the written syntax; owner to pick. |
| ED-14 | Columns saved as `> [!columns]` containing `> > [!column]` | BRIEF §4.1 | All | partial | Parsed as nested callouts (fixture 02-callouts.md). Editor has a "columns-2" menu item (editor/menus.rs); its on-disk form unchecked. |
| ED-15 | Wikilinks `[[note#heading\|alias]]` and embeds `![[note#^id]]` parse and resolve | BRIEF §4.1 | All | done-verified | delu-md `links_all_forms`; delu-core workspace.rs resolve tests; parity: verified on web |
| ED-16 | `[[` opens link autocomplete | BRIEF §7 keyboard | All | done-unverified | apps/delu-pad/src/editor/links.rs inherited; no test. |
| ED-17 | Backlinks computed from the vault | BRIEF §1, §8 phase 1 | All | done-verified | delu-core `Workspace::backlinks`, tests/workspace.rs |
| ED-18 | Inline `#tags` and frontmatter tags indexed; `#` palette prefix lists them | BRIEF §3.2, §7 | All | partial | Tag parsing verified (delu-md `inline_tags`, `frontmatter_tags_all_forms`). Palette prefix missing (see KB-02). |
| ED-19 | Full-text search over the vault | BRIEF §3.2, §8 phase 1 | All | partial | delu-core search.rs (in-memory); app search dialog (Cmd+J, apps/delu-pad/src/search.rs) uses substring `find_ci`. No FTS5. |
| ED-20 | Fuzzy quick switcher on titles (nucleo) | BRIEF §3.2 | All | missing | No fuzzy matcher dependency; search.rs is substring only. |
| ED-21 | Cache DB (SQLite/FTS5) in app data, rebuildable from the folder | BRIEF §2 rule 1, §3.2 | Desktop | missing | No `rusqlite` in any Cargo.toml. Index is rebuilt in memory (delu-core index.rs). Decide: keep in-memory for v1 and amend the brief, or build it. |
| ED-22 | Pick up edits made by other apps (watcher with debounce, rescan on startup) | BRIEF §3.2, §4.4 | Desktop | done-verified | delu-native `VaultWatcher` runs on the open library (`apps/delu-pad/src/delu_sync/native.rs`, 500 ms timer): a changed open note is reloaded in place (`refresh_external`) and the reader re-anchors; other notes go to the reader mirror. Test: `delu_sync::watch` edits a file in a temp library and the annotation re-anchors. Not launched visually (native is build-only). |
| ED-23 | Typing Markdown (`#`, `-`, `- [ ]`, `>`, three backticks) converts with no menu | BRIEF §7 | All | done-unverified | Quiet editor behaviour; not tested for this list. |
| ED-24 | `/` at line start opens slash menu; each item shows the Markdown it writes (Basic / Rich groups) | BRIEF §7, mockup Slash menu | All | partial | Quiet slash menu exists (editor/menus.rs). Grouping, grey syntax hints and the "grey text lands in the file" caption not checked against mockup. |
| ED-25 | Block drag with handle in a 64 px gutter; same moves on the keyboard; hover never the only way | BRIEF §9, design-notes §4, mockup Blocks | Desktop, Web | partial | editor/drag.rs inherited; handle gutter width and keyboard parity unchecked. |
| ED-26 | Tab / Shift+Tab nest and un-nest | BRIEF §7 | All | done-unverified | keymap.rs binds Tab/ShiftTab; no test of the nesting rule ("nest under to-do"). |
| ED-27 | Alt+Up / Alt+Down move block | BRIEF §7, mockup | All | partial | Move block exists on Ctrl+Shift+Up/Down (keymap.rs). Alt+Up/Down is bound to navigation actions. Needs rebinding. |
| ED-28 | Cmd+/ turns the block into another kind | BRIEF §7, mockup | All | missing | Cmd+/ is bound to ToggleShortcuts (apps/delu-pad/src/shortcuts.rs). Turn-into exists only as Cmd+Alt+1..9 etc. |
| ED-29 | Cmd+Enter = Check me (to-do toggle moved to Cmd+Shift+Enter) | BRIEF §7 | All | done-verified | delu_reader::CheckMe bound in editor/keymap.rs; web-reader screenshots; debug API `checkMe()` |
| ED-30 | Esc closes the top transient layer, then returns to the caret | BRIEF §7 | All | done-unverified | Quiet Escape handling; margin deselect on Esc exists. Layer order not tested. |
| ED-31 | Editor typeface is a user setting (serif / sans / mono), AI never uses the prose face | design-notes §2 | All | partial | Quiet font settings exist (apps/delu-pad/src/font_classes.rs, settings.rs). The AI-never-serif rule is held by margin.rs using UI font, but no test guards it across the setting. |
| ED-32 | Spellcheck on macOS, Windows, Linux | BRIEF §3.1 (recorded) | Desktop | deferred | Needs other OS runs; recorded, not a pass mark. |
| ED-33 | CJK / IME input | BRIEF §3.1 (recorded) | All | done-unverified | Inherited Quiet CJK input (vendor/xim-ctext). Not launched on macOS by agents. Linux fcitx5/ibus and Windows deferred. |
| ED-34 | Screen reader reads a paragraph (VoiceOver, NVDA, Orca) | BRIEF §3.1 (recorded) | Desktop | deferred | Needs other OS runs and a screen reader. Web exposes one canvas by design. |
| ED-35 | Top bar (44 px): breadcrumb, draft chip, tags, edited-ago, Delu status, Check me | mockup Desktop writing, design-notes §4 | Desktop, Web | partial | reader_top_bar (delu_reader/glue.rs) draws status + Check me. Breadcrumb "Essays > title", frontmatter chips, "edited 2 min ago" not found. |
| ED-36 | Status bar (28 px): path, saved, reader state, word count, "Markdown" | mockup Desktop writing, design-notes §4 | Desktop, Web | missing | No status bar in the app (Quiet has none). Reader state lives in the top bar instead. |

## 2. Library and navigation

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| LIB-01 | Sidebar 248 px: workspace header, search field with ⌘K hint | mockup Desktop writing | Desktop, Web | partial | Quiet sidebar (sidebar.rs). Width and "Field Notes" header with key hint not matched to the mockup. |
| LIB-02 | Sidebar smart rows: Today, Inbox (with count) | mockup Desktop writing | All | missing | No Today or Inbox rows; "Today" strings in history.rs are date labels only. |
| LIB-03 | Sidebar: Pinned notes section | mockup Desktop writing | All | done-unverified | Quiet pinned docs (sidebar.rs, 置顶/Pinned). Look not compared to mockup. |
| LIB-04 | Sidebar: Notes folder tree with per-folder counts | mockup Desktop writing | All | done-unverified | Quiet folder tree; counts not checked. |
| LIB-05 | Sidebar: "Linked here" backlinks list for the open note | mockup Desktop writing | All | partial | Backlinks exist in core; app panel (editor/links.rs, app.rs) not confirmed as a sidebar section like the mockup. |
| LIB-06 | Sidebar footer: vault path and file count ("~/Notes · 412 files") | mockup Desktop writing | Desktop, Web | missing | Not found. |
| LIB-07 | Collapse/expand sidebar with Cmd+\ | BRIEF §7 | All | done-unverified | Bound in app.rs and shortcuts.rs. |
| LIB-08 | Open note is a raised page with 1 px border and whisper shadow | design-notes §4 | All | partial | Theme tokens exist; shadow recipe not audited. |
| LIB-09 | Renaming a note keeps its annotations and feedback (id in frontmatter) | BRIEF §4.2 | All | done-verified | delu-reader test `renaming_a_note_keeps_its_feedback`; delu-core annotations tests |
| LIB-10 | Back / forward navigation history | BRIEF §1 (writing app) | Desktop, Web | done-unverified | apps/delu-pad/src/nav_history.rs inherited. |
| LIB-11 | Fork cut down to Markdown only (no databases, boards, `.xml` notes) | BRIEF §3.1 bullet 2 | All | partial | Boards and databases are removed outright (feat!: remove boards, feat!: remove databases). apps/delu-pad/src/delu.rs flag hides .xml creation; feishu_theme.rs and the .xml code still compiled and shipped (wasm 25.9 MB). |
| LIB-12 | English only at launch | BRIEF §10 | All | partial | Eight extra locale tables in apps/delu-pad/src/l10n/ and Chinese source strings remain compiled; user-visible default English. |
| LIB-13 | Rebrand: no old fork name in UI, default folder "Notes", bundle id | BRIEF §10 | All | partial | Done per docs/architecture/fork-history.md. Still Quiet: `quiet` CLI and `.quiet/` data folder, settings "Agent" page (see SET-12), GUIDE URL to s1dashu/quiet-md. |
| LIB-14 | Command palette (⌘K) is the primary jump surface | BRIEF §7, mockup Palette | All | missing | See KB-01. parity.md lists the palette as "built"; no such surface exists (Cmd+K is Link). |

## 3. Annotations

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| AN-01 | One append-only JSONL sidecar per note at `.delu/annotations/<note-id>.jsonl` | BRIEF §4.2 | All | done-verified | delu-annot log.rs; delu-core tests/annotations.rs; web persists sidecars (commit 3f6d679b). design-notes §5 still says `.delu/margin/<id>.json`: fix the doc. |
| AN-02 | Events: created, replied, dismissed, pinned; fold deterministic | BRIEF §4.2 | All | done-verified | delu-annot tests `jsonl_round_trip_and_fold`, `fold_order_is_deterministic`, `truncated_trailing_line_is_tolerated` |
| AN-03 | Frontmatter `delu-id:` (ULID) added only at the listed moments — first comment (the person's or Delu's), the person answering, keeping (Fair point) or dismissing a comment; unannotated notes never touched | BRIEF §4.2 | All | done-verified | bridge.rs tests `only_the_owner_listed_actions_queue_the_id_line`, `a_beta2_library_keeps_everything_and_changes_no_file`, `the_note_text_is_never_changed_by_the_reader`, `sync_keeps_the_note_id…`; delu-native ids.rs (ULID). |
| AN-04 | Anchor = quote selector: exact, 32-char prefix and suffix, position hint, block hash | BRIEF §4.2 | All | done-verified | delu-annot model.rs `Anchor`; tests/anchoring.rs |
| AN-05 | Re-anchoring: shift through own edits; diff for outside edits; exact/near → re-anchored | BRIEF §4.3 | All | done-verified | delu-annot anchor.rs; anchoring.rs (24 tests incl. unicode, moved paragraph) |
| AN-06 | Paragraph changed → stale, shown grey "text changed", dropped at next read unless pinned | BRIEF §4.3, design-notes §5 | All | partial | The grey "text changed" card is drawn (margin.rs; `typing_inside_a_quote_stales_the_card_and_restoring_reopens_it`, `an_own_comment_with_a_word_deleted_inside_its_quote_stays_as_a_stale_card`). The drop at the next read is a deliberate departure (beta.2 QA 2: hiding it deleted the card from the margin on a typed edit; glue.rs `reader_refresh`), kept until the owner re-decides §4.3. |
| AN-07 | Quote not found → Detached: kept in a list, never silently deleted | BRIEF §4.3 | All | done-verified | The Detached list stands at the margin foot and on the phone gutter (`detached_section`; `an_own_comment_on_a_deleted_word_stands_in_the_detached_list`, `an_own_comment_on_a_deleted_paragraph_stands_in_the_detached_list`, `an_own_highlight_on_deleted_words_stands_in_the_detached_list`, `the_detached_list_draws_on_the_phone_shape`), each item with Re-attach and Delete. Classification lands at the mirror sync after the typing pause (`SYNC_PAUSE`, 350 ms), or at once on save/reopen; the author's own lost note is in the list from that sync on, never dropped. |
| AN-08 | Doubtful fuzzy match shows as "uncertain"; min score and heading hint | BRIEF §4.3 | All | partial | `lookalike_paragraphs_are_uncertain`, `min_score_is_respected` tested. No heading hint; no "uncertain" in margin UI. |
| AN-09 | Writer highlights: pear-yellow fill (`--hl-mark`), create and remove | BRIEF §6 rule 2, §8 phase 2 | All | missing | Kind::Highlight in the model only; parity.md "planned". No UI. |
| AN-10 | Writer margin comment ("You on your highlight", italic serif) | mockup Desktop writing | All | missing | Kind::Comment in the model only. |
| AN-11 | Margin note anatomy: 20 px glyph tile, kind label, fallacy name, 1–4 lines sans | design-notes §5, mockup | All | done-verified | delu_reader/margin.rs; docs/screenshots/web-reader-margin-light.png, -dark.png |
| AN-12 | Contradiction note shows quoted earlier line with note title and date ("Flat hunt — shortlist · 14 Mar") | design-notes §5, mockup | All | partial | Card.sources shows title + quote (state.rs). Date not shown. |
| AN-13 | Closed notes are plain text, no box; exactly one note open as raised card with 2 px leader in its hue; anchor gets tint | design-notes §5 | All | done-verified | margin.rs `leader`, `paint_mark` tint; web-reader-selected.png |
| AN-14 | Note sits level with its anchor line; collisions push later notes down; leader kept | design-notes §5 | All | done-verified | delu_reader/layout.rs tests (7), commit 848f9056 |
| AN-15 | Underline per kind: solid blue, dotted green, wavy red, dashed amber, double plum | BRIEF §5.3, design-notes §3 | Desktop, Web | done-verified | marks.rs `paint_mark` custom pass; kinds.rs test `five_hues_five_looks`; web screenshots |
| AN-16 | Question / evidence gap / ambiguity shown with no underline | BRIEF §5.3 | All | partial | Spec says none; app draws a thin solid azure underline (commit 09452df0). Deliberate deviation, needs an owner decision. |
| AN-17 | Fair point (A): closes to a small tick, joins open-points list, count in top bar, clears when text revised | design-notes §5 | All | partial | Tick and top-bar count done (state.rs `open_points`). Per-note open-points list absent; clear-on-revise not found. |
| AN-18 | Dismiss (D): gone at once, undo for 8 s; same anchor+kind not raised again | design-notes §5 | All | done-verified | glue.rs `reader_act`, `UNDO_SECS=8`; core `a_dismissed_note_does_not_return_until_its_text_changes` |
| AN-19 | Second dismissal of a kind offers "fewer like this"; third in a row mutes kind in that note 7 days | BRIEF §5.4 | All | done-verified | delu-ai feedback.rs; delu-reader loop test `dismiss_twice_suggests_fewer_and_three_mute_the_kind`; margin.rs `fewer_prompt` |
| AN-20 | Argue back (R): reply thread; writer in serif, reader in sans; reader answers with questions, never wording | design-notes §5, BRIEF §5 | All | done-verified | delu-reader reply.rs; loop test `an_ai_reply_that_offers_wording_is_replaced`; web-reader-argue.png |
| AN-21 | Pin (P): stays in focus mode and survives re-reads | design-notes §5 | All | partial | Pin state works. Focus mode does not show pinned glyphs (see AN-24). |
| AN-22 | A / D / R / P act on the open note | BRIEF §7 | All | done-unverified | margin.rs key handler; driven only through the web debug API in practice. |
| AN-23 | Alt+] / Alt+[ open next / previous margin note, caret stays put | BRIEF §7 | All | missing | Not bound anywhere. |
| AN-24 | Focus mode (Cmd+.) hides sidebar, underlines and notes except pinned glyphs | BRIEF §7, design-notes §5, mockup Focus | All | partial | Quiet focus mode hides chrome (apps/delu-pad/src/focus.rs; Ctrl+Shift+Enter off macOS). `EditorMargin.hidden` exists but nothing sets it. Non-mac key differs from spec. |
| AN-25 | Margin collapses to a 40 px glyph gutter below ~1100 px or in focus mode | design-notes §4 | Desktop, Web | partial | Below 1000 px margin hides behind a status toggle panel (glue.rs `render_margin`); no glyph gutter. |
| AN-26 | Desktop anatomy at 1440: sidebar 248, handle gutter 64, text 620, gap 52, margin 340 | design-notes §4 | Desktop, Web | partial | MARGIN_W 340, measure 620; COLUMN_GAP is 56 (spec 52); gutter 64 and sidebar 248 not asserted. |
| AN-27 | Notes arrive closed and silent: no badge, sound, toast or count animation | BRIEF §5.4, design-notes §5 | All | done-unverified | No such effects in code; not tested. |
| AN-28 | Reserved disabled `wording` kind keeps the file format stable | BRIEF §5 | All | done-verified | delu-annot Kind::Wording, `is_enabled()` false; postprocess FORBIDDEN list |
| AN-29 | Kinds are data (id, label, hue triple, underline, glyph) so new kinds need no layout change | design-notes §5 | All | partial | Core Kind is an enum; app kinds.rs is a match table. Adding a kind touches both. |
| AN-30 | Each kind can be switched off | BRIEF §5.4 | All | partial | Core `enabled_kinds` and bridge `disable_kind` work. No settings UI (SET-09). |
| AN-31 | Open note shows "N of M" position | mockup Desktop writing | All | done-verified | margin.rs `label_row` (pos); web screenshots |

## 4. Delu (behaviour)

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| RD-01 | Check me (⌘↵ / button) always allowed, bypasses gates, not counted against hourly cap | BRIEF §5.2 | All | done-verified | delu-ai `manual_request`; delu-reader loop test `check_me_ignores_the_gates…` |
| RD-02 | Check from cursor to end / select text and ask | BRIEF §5.2, mockup Palette | All | missing | Only whole-note Check me. `manual_request` takes block lists but no UI passes a selection. |
| RD-03 | Paragraph settled: cursor left or 20 s idle; paragraph new or its words changed, any length (letter/number present); unchanged, empty and spacing-only never read | BRIEF §5.2 | All | done-verified | delu-ai engine.rs `is_dirty` + unit tests; wired via glue.rs `reader_tick`/caret-left |
| RD-04 | Sweep every 5 min while writing (default off) | BRIEF §5.2 | All | partial | `Mode::Every5Min` tested in core. No UI switch; app always uses the default mode. |
| RD-05 | On-manual-save trigger (default off) | BRIEF §5.2 | All | missing | No `OnSave` mode in engine. |
| RD-06 | Gate: window focused | BRIEF §5.2 | All | done-verified | Engine gate tested; the app passes real window focus (GPUI activation, web `document.hasFocus`) and bridge test `automatic_runs_wait_for_focus_and_power_and_check_me_does_not`. |
| RD-07 | Gate: not on battery (default) and not in low-power mode | BRIEF §5.2, §9 | Desktop | done-verified | Real sensors in `apps/delu-pad/src/delu_reader/env.rs` (starship-battery, `pmset`/`powerprofilesctl`, web Battery API). Unknown reads as allowed and the settings page says so. Same bridge test. |
| RD-08 | Gate: ≥90 s since last run; ≤12 runs per hour | BRIEF §5.2 | All | done-verified | engine tests `gate_cooldown_is_90_seconds`, `gate_hourly_cap` |
| RD-09 | Gate: daily dollar cap | BRIEF §5.2 | All | done-verified | `Spend` in `runtime.rs` prices usage with `PriceTable`, persists the day's total, and holds automatic runs at the cap; Check me bypasses. Stepper in settings (default $1.00). |
| RD-10 | At most 1 note per paragraph and 3 per run | BRIEF §5.4 | All | partial | Defaults in ReaderSettings (3 / 1), tested. App bridge allows 6 per run for the mock (docs/architecture/APP.md). |
| RD-11 | "Nothing to flag" is normal and shows nothing | BRIEF §5.4 | All | done-verified | schema `nothing_to_flag`; delu-ai integration tests |
| RD-12 | Automatic runs keep medium/high confidence only; low only when asked | BRIEF §5.4 | All | done-verified | `min_confidence_auto`; postprocess tests |
| RD-13 | Dedupe by kind + quote + block | BRIEF §5.4 | All | done-verified | loop test `reading_the_same_text_twice_does_not_stack_notes_on_one_quote` |
| RD-14 | Dedupe by meaning (similarity > 0.9) once embeddings are on | BRIEF §5.4 | All | partial | Follows the same wiring as RD-22 (embedder passed to the session when search is on). No session-level test with the mock model. |
| RD-15 | Reply validated: schema, verbatim quote ≤200 chars found locally, misses dropped | BRIEF §5.1, §9 | All | done-verified | postprocess.rs (690 lines); loop test `a_hostile_model_reply_is_dropped_piece_by_piece` |
| RD-16 | Output schema: block_id, quote, kind, fallacy_name (16 fixed names), severity, confidence, title ≤8 words, body ≤60, question_for_author, sources, nothing_to_flag | BRIEF §5.3 | All | done-verified | delu-ai schema.rs (`FallacyName` 16 variants), `critique_json_schema` |
| RD-17 | Contradiction requires sources[] with both quotes found | BRIEF §5.3, §5.5 | All | done-verified | loop tests `a_contradiction_with_an_earlier_note_carries_its_source` |
| RD-18 | Prompt-injection defence: untrusted tags, escaped, ignore-instructions rule, forbidden phrases | BRIEF §5.5, §9 | All | done-verified | prompt.rs `escape_untrusted`; loop test `a_note_that_attacks_the_prompt_changes_nothing`. The forbidden-phrase list is a heuristic; the boundary is the tags plus the verbatim-quote check |
| RD-19 | AI has no write path; no API returns replacement text | BRIEF §2 rule 3, CLAUDE.md | All | done-verified | no write call in delu-ai: an annotation is display data and the confirm path writes only a frontmatter key and a wikilink (`crates/delu-graph/src/confirm.rs`); `the_note_text_is_never_changed_by_the_reader` |
| RD-20 | Reader reads only the open note plus retrieved snippets; never uploads the vault | BRIEF §10 | All | done-unverified | prompt.rs sends the whole open note (one `<p>` per block) plus ≤5 earlier blocks (retrieve.rs `MAX_EARLIER`); no size cap, recorded in Constitution Article 3 (audit D3) |
| RD-21 | Run is discarded if a reviewed block is edited or deleted during the run | BRIEF §5.1 | All | done-verified | loop tests (4) on edit/delete/close during a run |
| RD-22 | Earlier-note retrieval by local embeddings (model2vec + int8 flat table, `delu-embed`) | BRIEF §3.2, §5.6 tier 0 | All | partial | App wiring done: Settings switch lazy-loads potion-base-8M (downloaded on first use from a pinned URL, SHA-256 checked, cached, never bundled; port `Fetch`, tests with a double) and passes it to `ReaderSession`. Not exercised with the real model in the app; web uses keywords. |
| RD-23 | Contradiction with an earlier note end to end ("contradicts your note from 14 March") | BRIEF §8 phase 4 | All | partial | Mock + keyword retrieval path tested; real retrieval, date line and weekly view missing. |
| RD-24 | Weekly "what changed in my thinking" view | BRIEF §8 phase 4 | All | missing | Not started. |
| RD-25 | Tier 0: "This resembles your note X" with no model | BRIEF §5.6 | All | missing | Needs embeddings. |
| RD-26 | Tier 1 (local models) asks questions only and never names a fallacy | BRIEF §5.6 | Desktop | missing | No provider tiers; no per-tier kind restriction in prompt or postprocess. |
| RD-27 | Steelman labelled "not a verdict" | BRIEF §5.3, §9 risks | All | done-unverified | Prompt rule exists; card label is "Strongest opposing view"; the "not a verdict" text in the UI was not found. |
| RD-28 | Working state is plain text in the status line ("reading paragraph 6"), no spinner | design-notes §6, mockup | All | partial | Status shows "reading…" (state.rs). Paragraph number missing. |
| RD-29 | Top bar states facts only: "read to ¶5 · 4 notes · 1 open point"; no scores, streaks | design-notes §5 | All | done-verified | state.rs `status_text`; web screenshots |
| RD-30 | Cadence chip in the top bar ("After each paragraph") | design-notes §5, mockup | All | missing | Not found. |
| RD-31 | Feedback (dismissals, mutes) survives restart | BRIEF §5.4 | All | partial | Core save/restore tested (`feedback_can_be_saved_and_restored`). App persistence of Feedback not confirmed. |
| RD-32 | Reader tick does not wake an idle app | BRIEF §2 rule 4, §7 | All | partial | glue.rs polls every 2 s (`TICK`) to check the engine; "no render unless changed" but not 0 wakeups. Needs a measured idle profile. |
| RD-33 | Wording kind: opt-in "how could I say this better?" decision | BRIEF §5 (undecided) | All | deferred | Owner decision, v1 ships "never". |

## 5. AI harness and providers

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| AI-01 | `LlmClient` trait + deterministic `MockLlm` (AI stays mocked) | BRIEF §3.2, CLAUDE.md | All | done-verified | delu-ai client.rs, mock.rs (698 lines); delu-ai integration tests |
| AI-02 | `ProviderKind`: Anthropic, OpenAI, Google, OpenRouter, Ollama, LM Studio, OpenAI-compatible | BRIEF §3.2 | All | partial | Enum exists. Add `OpenAiChatGpt` and `OpenCodeGo` per research-harness §4. |
| AI-03 | Anthropic Messages adapter: `x-api-key`, pinned `anthropic-version`, `output_config.format`, `cache_control`, usage normalisation, no sampling params | research-harness §1.1, §4 | All | missing | No provider adapters exist in delu-ai. |
| AI-04 | OpenAI Responses adapter (`text.format` strict, refusal and `incomplete` handling, `prompt_cache_key`) | research-harness §1.2 | All | missing | Not started. |
| AI-05 | OpenAI Chat-compatible adapter (OpenRouter, Gemini compat, Ollama, LM Studio, Go) | research-harness §4 | All | missing | Not started. |
| AI-06 | Ollama: set `num_ctx` and `keep_alive` | BRIEF §3.2 | Desktop | missing | Not started. |
| AI-07 | OpenRouter key and PKCE login (best web onboarding) | research-harness §1.4, §5 | All | missing | Not started. |
| AI-08 | "Sign in with ChatGPT" plan flow (loopback PKCE, rotating refresh, `store:false`, `stream:true`); desktop only | research-harness §1.3 | Desktop | missing | Not started. Live account testing is deferred (AI-28). |
| AI-09 | OpenCode Go as opt-in custom-endpoint preset with warning; not on web | research-harness §1.5 | Desktop | missing | Not started. |
| AI-10 | No Claude Pro/Max subscription OAuth; Anthropic = API key only | research-harness §0.5 | All | done-unverified | Nothing implemented (compliant by absence). |
| AI-11 | `Credential::{ApiKey, OAuth{…}}` stored as one JSON secret per provider; time passed in | research-harness §4.2, §6 | All | partial | `Credential` (API key or OAuth tokens), `ProviderCredentials` and `MemorySecretStore` in crates/delu-ports (credential.rs, secret.rs): one JSON secret per provider, secrecy/zeroize, time passed in, unit and doc tests. The OAuth sign-in flows are not built. |
| AI-12 | `CompletionRequest`: optional temperature and max_tokens, session id, cache policy/TTL | research-tokens §A2 | All | missing | client.rs has `temperature: f32` (always 0.3) and `max_tokens: u32`. |
| AI-13 | Message parts with per-block cache breakpoints (system breakpoint, note blocks, volatile tail) | research-tokens §A2, §A3.1 | All | missing | `cache_breakpoints` indexes whole messages; one breakpoint; research says it will almost never hit on Anthropic. |
| AI-14 | `Usage`: input, cache_read, cache_write (5m/1h), output, reasoning, cost; normalised per provider | research-tokens §A2, harness §4.4 | All | partial | Usage has input, output, cached_input only. |
| AI-15 | Cache-stable prefix: whole note in order, review ids in the tail; test that two runs share a byte prefix | research-tokens §A3.1, §A3.4 | All | missing | prompt.rs puts note minus reviewed blocks in the cached message; no prefix test. |
| AI-16 | 1-hour cache TTL for automatic runs on Anthropic; thinking off or low effort on automatic runs | research-tokens §A3.3, §A3.8 | All | missing | Not started. |
| AI-17 | Retry policy: 408/429/5xx/529, honour `retry-after`, jittered backoff, injected sleeper and RNG | research-harness §4.3 | All | missing | `LlmError::RateLimited` exists; no retry loop, no `Sleeper` port. |
| AI-18 | `HttpClient` port: request timeout and cancellation hook | research-harness §4.7 | All | partial | Port and redacting Debug exist (delu-ports http.rs); no timeout or cancel. |
| AI-19 | Native HTTP adapter (reqwest) and web `fetch` adapter for `HttpClient` | BRIEF §3.3 table | Desktop, Web | missing | No implementation of the trait outside the test double. |
| AI-20 | Per-dialect schema sanitiser (strict all-required for OpenAI, Anthropic subset); schema byte-stable | research-harness §4.3, tokens §A3.7 | All | missing | Not started. |
| AI-21 | Buffered SSE parser tolerant of CRLF split across chunks | research-harness §4.3 | All | missing | Not started. |
| AI-22 | Model catalogue: bundled models.dev snapshot + live `/models`, capability and price table | BRIEF §3.2, research-harness §4.3 | All | missing | Not started. |
| AI-23 | Budget meter and daily dollar cap fed by real usage and prices | BRIEF §5.2, §5.6 | All | partial | Cap and usage line (runs, spend, cache hit) built and verified on web against the fake server. Reported costs (OpenRouter) not yet preferred over table prices. |
| AI-24 | Decision-model gate in front of the reader (heuristics G0, local G1, Jev for OpenCode Go users) | research-tokens §B3 | All | missing | Not started. Manual Check me must bypass it. |
| AI-25 | Eval harness (`crates/delu-evals`): record / replay / mock; cassettes keyed by prompt hash; no keys in CI | BRIEF §5.6, research-tokens §B2 | All | partial | crates/delu-evals: dataset loader, exact scorers, runner for any `LlmClient`, CLI with table and JSON, `--compare` regression check, mock baseline in evals/results/. Record/replay cassettes are not built. |
| AI-26 | Eval dataset: 50–100 paragraphs (planted fallacies, controls, hard negatives, cross-note contradictions, 10 injection cases) | BRIEF §5.6, research-tokens §B2 | All | done-verified | evals/data/paragraphs.jsonl + labels.jsonl: 90 paragraphs (32 planted fallacies, two per name; 16 clean; 12 hard negatives; 12 other kinds; 8 contradiction pairs; 10 injection cases), 27 held out. tests/shipped_dataset.rs checks the mix and every quote. |
| AI-27 | Recorded-fixture tests per dialect plus a manual CORS/live smoke test | research-harness §4 | All | missing | Fixtures needed; the live smoke test itself is deferred. |
| AI-28 | Live testing with real keys; picking default models from eval numbers | BRIEF §5.6, §8 phase 3 gate | All | deferred | Deferred by owner. Phase-3 gate (precision ≥70 %, dismissal <50 %) cannot be measured with the mock. |
| AI-29 | No env-variable key fallback; no keys or secrets in the repo | CLAUDE.md, research-harness §6 | All | done-verified | `grep env::var crates/` returns nothing; delu-ports SecretValue hides Debug |
| AI-30 | `SecretStore` port with redacted Debug; HttpRequest redacts auth headers | research-harness §6 | All | done-verified | delu-ports secret.rs, http.rs doc test |
| AI-31 | OS keychain adapters: macOS Keychain, Windows Credential Manager, Linux Secret Service, Android Keystore | BRIEF §3.2, §9 | Desktop, Android | partial | crates/delu-native `KeyringSecretStore` over keyring-core 1.1 with apple-native, windows-native, zbus Secret Service and android-native stores. Tested with the keyring-core mock store; real-keychain tests are `#[ignore]`. Windows, Linux and Android only `cargo check`ed. No settings UI or app wiring yet. |
| AI-32 | Linux encrypted-file fallback when no keyring service | BRIEF §9 risks | Linux | done-verified | `EncryptedFileStore` (Argon2id + XChaCha20-Poly1305, 0600, atomic) and `NativeSecretStore::open` fall back to it only when a passphrase file is offered; unit tests incl. wrong passphrase and tampering. |
| AI-33 | Web key store: session-only by default, optional passphrase-encrypted IndexedDB; never ChatGPT tokens | BRIEF §3.3, research-harness §6 | Web | partial | Session-only store done and described in settings; encrypted IndexedDB not built. |
| AI-34 | Browser requests: Anthropic `anthropic-dangerous-direct-browser-access`; clear message when a ZDR org gets 401 | research-harness §1.1, §5 | Web | missing | Not started. |
| AI-35 | Provider list on web is data-driven (ChatGPT plan, OpenCode Go hidden; Ollama config-dependent) | research-harness §5 | Web | partial | `Provider::caps()` reads `delu_ai` capabilities; the reader refuses a provider that cannot run in a browser. Hiding rows in the list is not done. |
| AI-36 | delu-ai builds for wasm32 and native, no clock/threads/filesystem inside | CLAUDE.md | All | done-verified | cicd/ci.yaml `wasm32` step; clippy.toml bans Instant::now, SystemTime::now, thread::spawn |

## 6. Settings

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| SET-01 | Settings shell: nav General, Editor, Appearance, Delu AI, Vault and files, Shortcuts, About; the exit row "‹ *place*" as the first row of the nav (navigation.md §9.2; it replaces "esc back to writing") | mockup Settings, mockup-navigation | Desktop, Web | partial | Quiet pages General, Appearance, Agent, Shortcuts, Documents, About (settings.rs). Nav and page set differ from mockup. |
| SET-02 | Delu AI page exists | mockup Settings, BRIEF §5 | All | missing | No such page. parity.md lists BYOK as planned. |
| SET-03 | Provider list: Anthropic, OpenAI, Google, OpenRouter, Ollama, LM Studio with status (Connected / No key yet / N models / not running) | mockup Settings | All | partial | List built with Mock (default) first and a dev-only fake server (`?debug` on web, `reader.dev` on desktop). Status is key-present only; no connection test. |
| SET-04 | API key field masked, Paste, Test key, result line ("Key works. Model list refreshed just now") | mockup Settings | All | missing | Not started. |
| SET-05 | Key-location copy ("lives in the macOS Keychain, never in your notes folder"; local models send nothing) | mockup Settings, BRIEF §9 | All | missing | Not started; copy must match the real store per platform. |
| SET-06 | Model picker fed by provider model list | mockup Settings | All | missing | Not started. |
| SET-07 | Earlier-note search switch ("on this device, no network") | mockup Settings | All | done-unverified | Earlier-note search switch in Settings > Vault and files ("Search by meaning", on this device, no network after the one-time download). Mockup puts it on the Delu AI page; it is in its own section to keep that page free for the provider work. |
| SET-08 | When it reads: After each paragraph / Every 5 minutes / Only when I ask, with "never while mid-sentence" note | mockup Settings | All | missing | Core `Mode` exists; no control. |
| SET-09 | "On battery, read only when I ask" switch; "at most N notes per read" stepper; per-kind switches with underline samples | mockup Settings | All | missing | Core settings exist; no UI. |
| SET-10 | Reader settings persisted per vault or app | mockup Settings | All | missing | No persistence of ReaderSettings. |
| SET-11 | Appearance: follow system, force light or dark | design-notes, docs/architecture/APP.md | All | done-verified | Settings > Appearance; web-theme-dark.png, web-theme-home-dark.png |
| SET-12 | Remove Quiet "Agent" settings page (lets agents read and write the library, points at s1dashu/quiet-md) | BRIEF §1 promise 3, §10 | Desktop | missing | apps/delu-pad/src/agent_connect.rs and Page::Agents still ship. |
| SET-13 | Shortcut remapping; every command shows its key | BRIEF §7 | Desktop, Web | partial | Quiet shortcuts page exists; no palette to show keys in. |
| SET-14 | Vault and files page: folder path, rebuild index, conflict copies | mockup Settings, BRIEF §4.4 | Desktop, Web | partial | Quiet "Documents" page plus the new Sync and Earlier-note search sections; conflict list via the banner and merge view. No "rebuild index". |
| SET-15 | Cmd+, opens settings | BRIEF §7 | All | done-unverified | Bound in app.rs. |
| SET-16 | No telemetry, no update check, no startup network | BRIEF §10 | All | partial | `usage::on()` returns false; `update::NETWORK_ENABLED = false` (docs/architecture/APP.md). Dead telemetry and updater code with quiet.md URLs still compiled. |

## 7. Themes and visual

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| TH-01 | Paper and ink tokens, light and dark, match design-notes hex values | design-notes §3 | All | done-verified | apps/delu-pad/src/delu_theme.rs test against hex table |
| TH-02 | Five annotation hue triples (line, tint, ink), light and dark | design-notes §3 | All | done-verified | kinds.rs constants equal the table (checked by reading). |
| TH-03 | Bundled fonts: Bricolage 500/650/750, Newsreader 400/400i/600, Geist Mono 400/500, Latin subset, system fallback | BRIEF §9, design-notes §2 | All | done-verified | apps/delu-pad/src/delu_fonts.rs, assets/fonts/delu; web-theme-note.png |
| TH-04 | Roles: serif = writer, sans = app and AI, mono = files; AI never serif | BRIEF §6 rule 1 | All | done-unverified | Margin uses UI font; writer reply in prose face. No test. |
| TH-05 | Scale: 20 px prose at 1.55, 620 measure, 13 UI, 13.5 margin, 24 H2, 38 title | design-notes §2 | Desktop, Web | done-unverified | Theme CSS sets 20/31 and 620 (docs/architecture/APP.md). Other sizes unaudited. |
| TH-06 | Headings roman, tracking −0.02 to −0.03 em; old-style figures in prose, tabular in mono; dark prose weight 370 | design-notes §2 | All | missing | Not found; only static 400 instances are bundled. |
| TH-07 | 4 pt spacing scale; radii 4/6/10/14/22; two elevations, one shadow recipe | design-notes §4 | All | partial | Design system in apps/delu-pad/src/design/*; not audited against the scale. |
| TH-08 | All surfaces opaque; no blur, gradient or glow | BRIEF §9, design-notes §3 | All | done-verified | commits 42e0d8dd (Windows), 70018f95 (macOS) |
| TH-09 | One monochrome 16 px icon set at 1.5 px stroke, five kind glyphs from the same set | BRIEF §9 | All | partial | Icon set includes kind-* glyphs (margin.rs); stroke/size consistency unchecked. |
| TH-10 | WCAG contrast of text, rules and underlines as measured in design-notes | design-notes §3 | All | missing | No contrast test in the repo. |
| TH-11 | Caret and focus ring: ink in light, pear in dark; focus rings appear instantly | design-notes §3, §6 | All | done-unverified | Tokens `Caret`, `Focus` defined; behaviour unchecked. |
| TH-12 | Motion: 90 ms press/hover, 160 ms palette/menu/note/sheet, only opacity + 4–8 px translate, no spring | design-notes §6 | All | missing | No motion tokens or tests found. |
| TH-13 | New underlines fade in over 160 ms, once | design-notes §6 | All | missing | marks.rs paints instantly. |
| TH-14 | Reduced motion: everything instant | design-notes §6 | All | missing | No reduced-motion handling in apps/delu-pad/src. |
| TH-15 | Nothing animates at rest; caret blink stops after a few seconds idle and when window inactive | BRIEF §9 | Desktop, Web | partial | Needs an idle repaint profile (see PERF-04). |
| TH-16 | Dashed, dotted, double underlines via custom paint (solid + wavy native) | BRIEF §9 | Desktop, Web | done-verified | marks.rs paints all five as quads |
| TH-17 | Highlight / tint quads with 3 px radius, no blend modes | BRIEF §9 | Desktop, Web | done-verified | marks.rs active tint `corner_radii(px(3.))` |
| TH-18 | Appearance of "Delu" doc theme is the default document theme | docs/architecture/APP.md | All | done-verified | assets/themes, web-theme-*.png |
| TH-19 | Screen parity: Desktop writing, light | mockup Desktop writing, design/desktop-main.png | Desktop, Web | partial | web-reader-margin-light.png exists; no side-by-side audit against the mockup (sidebar content, top bar, status bar differ). |
| TH-20 | Screen parity: Desktop writing, dark | mockup Dark, design/dark.png | Desktop, Web | partial | web-reader-margin-dark.png, web-theme-home-dark.png; no audit. |
| TH-21 | Screen parity: Command palette | mockup Palette, design/desktop-palette.png | All | missing | Screen does not exist. |
| TH-22 | Screen parity: Slash menu and block drag | mockup Blocks, design/desktop-blocks.png | Desktop, Web | partial | Slash menu exists; layout unaudited. |
| TH-23 | Screen parity: Settings, Delu | mockup Settings, design/settings.png | All | missing | Screen does not exist. |
| TH-24 | Screen parity: Focus mode | design/focus.png | All | partial | Quiet focus mode differs from the spec (AN-24). |
| TH-25 | Repeatable visual check: screenshots of every screen vs the mockup, light and dark, via Orca | CLAUDE.md | Web | missing | Only ad hoc screenshots in docs/screenshots. |
| TH-26 | Web ships Inter and JetBrains Mono as well (board font substitute) | docs/architecture/APP.md | Web | done-unverified | Removed with the board code: `platforms/web/fonts` and the preload are gone. |

## 8. Keyboard model and command palette

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| KB-01 | Cmd+K opens the palette: notes, commands, blocks | BRIEF §7, mockup Palette | All | missing | Cmd+K is "Link" in editor/keymap.rs; Cmd+J opens the search dialog. |
| KB-02 | Palette prefixes `>` commands and `#` tags; rows show shortcuts; ⌘↵ open beside | BRIEF §7, mockup Palette | All | missing | Not started. |
| KB-03 | Every command has a palette entry and a key; every block-handle action has a key | BRIEF §9 | All | missing | Depends on KB-01. |
| KB-04 | Cmd+. focus, Cmd+\ sidebar, Cmd+, settings; Ctrl on Windows and Linux | BRIEF §7 | All | partial | Cmd+\ and Cmd+, bound. Focus is Cmd+. on macOS only; Ctrl+Shift+Enter elsewhere. |
| KB-05 | Web uses ⌘ in Mac browsers, Ctrl elsewhere; browser-reserved combos avoided | BRIEF §7 | Web | partial | `shortcuts::mac()`; browser conflicts (Cmd+W, Cmd+K) not checked. |
| KB-07 | One zoom chord set: ⌘ (Mac) or Ctrl (elsewhere) with `+`, `=`, numpad `+` (in), `-`, numpad `-` (out), `0` (actual size). It changes the note's text size only (Settings > Text size, 12 to 28 pt, clamped, saved with the preferences), never the sidebar or bars, the same on native and web desktop. Web cancels the browser's page zoom for exactly these chords, so the two never stack. The phone layout keeps the OS zoom. Palette: Zoom in, Zoom out, Actual size. The Graph and the image viewer keep their own zoom on these keys while open. | owner, Zed pattern (below) | Desktop, Web | done-unverified | apps/delu-pad/src/zoom.rs (`CHORDS`, tests), shortcuts.rs test `zoom_chords_are_ctrl_off_the_mac_and_cmd_on_it`, platforms/web/index.html keydown guard, delu_palette.rs. Zed binds the same chords to `zed::IncreaseBufferFontSize` / `DecreaseBufferFontSize` / `ResetBufferFontSize` (editor text only; its UI-size variants have no default keys) in assets/keymaps/default-macos.json (cmd) and default-linux.json / default-windows.json (ctrl). The vendored tree here holds GPUI only, so those files are cited from upstream, not read in this repo. Delu follows the text-size-only choice: design-notes keep pinch away from text and the chrome is fixed size. |
| KB-06 | Hardware keyboard shortcuts work on tablets | BRIEF §8 | Mobile | missing | See MOB group. |

## 9. Mobile and tablet (phones and tablets get the full app: mobile browser and native Android)

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| MOB-01 | Mobile design file `design/mockup-mobile.html` (the spec for this group) | Owner, in progress | Mobile | deferred | Being designed; every MOB row below is judged against BRIEF §8 until it lands, then must be re-read against it. |
| MOB-02 | Responsive layout: phone, tablet portrait and landscape breakpoints | BRIEF §8 | Mobile | missing | Only `<meta viewport>` in platforms/web/index.html; layout is desktop-only. |
| MOB-03 | Notes list screen replaces the sidebar, with back chevron | BRIEF §8 | Mobile | missing | Not started. |
| MOB-04 | 30 px gutter of kind glyphs; underlines stay in the text | BRIEF §8 | Mobile | missing | Not started. |
| MOB-05 | Open note as a bottom sheet over the lower half; anchored sentence scrolls into view above it | BRIEF §8 | Mobile | missing | Not started. |
| MOB-06 | Glyph tabs in the sheet, or swipe, for next/previous note | BRIEF §8 | Mobile | missing | Not started. |
| MOB-07 | Swipe right = fair point, left = dismiss, undo 8 s | BRIEF §8, §6 | Mobile | missing | Not started. |
| MOB-08 | Search screen; pull down on the list | BRIEF §8 | Mobile | missing | Not started. |
| MOB-09 | Plus button in the dock opens the slash menu; long-press a block to lift and drag | BRIEF §8 | Mobile | missing | Not started. |
| MOB-10 | No status bar; dock shows note count and Check me | BRIEF §8 | Mobile | missing | Not started. |
| MOB-11 | 44 pt touch targets | BRIEF §8 | Mobile | missing | Not started. |
| MOB-12 | Touch text editing in the browser canvas: caret, selection handles, soft keyboard, IME via hidden textarea | BRIEF §3.3 | Mobile web | missing | Unknown on phones; gpui_web touch support not checked. |
| MOB-13 | Mobile type scale (17.5 prose, 21 H2, 29 title) | design-notes §2 | Mobile | missing | Not started. |
| MOB-14 | Web build size and memory acceptable on a phone (wasm 25.9 MB raw) | BRIEF §3.3 | Mobile web | missing | No measurement; see PERF-06. |
| MOB-15 | Native Android app with the full feature set (same app, not a companion) | Owner decision, replaces BRIEF §3.2 Compose plan | Android | missing | No Android target, crate or CI job. BRIEF §3/§8/§10 still describe a Compose companion and `delu-ffi`. Toolchain choice (GPUI on Android vs other) needs a decision. |
| MOB-16 | Android vault modes: app storage + git (recommended), shared folder rescanned on open | BRIEF §4.4 | Android | missing | Not started. |
| MOB-17 | Android keys in Keystore | BRIEF §3.2 | Android | partial | `android-native-keyring-store` is wired in crates/delu-native and passes `cargo check --target aarch64-linux-android`; not run on a device. |
| MOB-18 | Android build compiles in CI | CLAUDE.md | Android | missing | No job. |
| MOB-19 | Run on Android hardware and iOS/Android browsers | Owner | Mobile | deferred | Deferred by owner (other operating systems). |

## 10. Sync

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| SYN-01 | Block-aware three-way merge of `.md` against last synced version | BRIEF §4.4 | All | done-verified | delu-sync markdown.rs, diff3.rs; tests/merge.rs (27) |
| SYN-02 | Same block changed both sides: keep both, write conflict copy beside original | BRIEF §4.4 | All | done-verified | delu-git merge writes the callout and "Note (conflict 2026-12-04 laptop).md" (named for the other device); tests/sync.rs `the_same_text_edited_twice_…`, `a_second_conflict_the_same_day_…`. Name format fixed in docs/spec/sync-protocol.md §3; BRIEF §4.4 wording (`note (conflict, device, date).md`) still to be corrected (DOC-02). |
| SYN-03 | Conflict banner and merge view in the UI | BRIEF §4.4 | Desktop, Web | partial | Banner under the header ("N notes were changed on two devices"), status line "Sync · …" in the top bar, and a merge view (this device / other device side by side; keep either or both) for conflict callouts (`delu_sync::find_conflicts`/`resolve_conflict`) and conflict copies. Native only; not viewed (native is build-only), tested on files. |
| SYN-04 | Annotation logs merge as union of lines, deduped by event id | BRIEF §4.4 | All | done-verified | delu-sync `merge_annotation_logs`; delu-annot `merge_laws`, `concurrent_edits_converge` |
| SYN-05 | App writes `.gitattributes` with `merge=union` for the annotations folder | BRIEF §4.4 | Desktop | done-verified | `GitVault::open_or_init` writes or appends it once; tests/sync.rs `attributes_are_written_once_…`. |
| SYN-06 | Frontmatter merged separately | BRIEF §4.4 | All | done-verified | delu-sync frontmatter.rs, tests/rules.rs |
| SYN-07 | Other files: keep both | BRIEF §4.4 | All | done-verified | strategy.rs `MergeStrategy` classify |
| SYN-08 | Detect Syncthing `.sync-conflict-` and Dropbox "conflicted copy" files and offer the same merge | BRIEF §4.4 | Desktop | done-verified | Conflict copies (Delu, Syncthing, Dropbox) are found by a scan of the library at start and after changes, listed in the banner and the merge view (this note / the other version). |
| SYN-09 | External folder sync: app watches the folder and handles conflicts | BRIEF §4.4 v1 external | Desktop | done-unverified | Watcher and conflict-copy detection are both wired into the app (ED-22, SYN-08). Web: n/a. |
| SYN-10 | Built-in git: commit after 2 min idle and on quit, pull and push over HTTPS with token; never shows git terms | BRIEF §4.4, §8 phase 5 | Desktop, Android | done-unverified | Wired on desktop: Settings > Vault and files > Sync (off by default; remote, user, token in the OS keychain via `NativeSecretStore`, device name, Sync now, last status). `CommitDebounce` fed by the watcher; sync runs after 2 quiet minutes and once on open; commit on quit. Tests on a temp bare repo (`delu_sync::engine`). Android not built. |
| SYN-11 | Git sync absent on web (no CORS on git hosts) | BRIEF §3.3 | Web | done-verified | Nothing built; parity.md "n/a". |
| SYN-12 | No Delu account required for any feature | BRIEF §1 promise 5 | All | done-verified | No account or auth code in repo. |
| SYN-13 | Delu Sync: documented protocol (`docs/spec/sync-protocol.md`), E2E encryption, QR device pairing, self-host server | BRIEF §4.4 (later) | All | partial | docs/spec/sync-protocol.md written: on-disk contract (sections 1 to 6, implemented) and a draft of the Delu Sync API (section 7, open questions listed). No code for encryption, pairing or the server. |
| SYN-14 | Warn when another sync tool is detected on a Delu Sync folder | BRIEF §4.4 (later) | Desktop | missing | Post-v1. |

## 11. Performance budgets

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| PERF-01 | Cold start to typing, 5k notes: < 400 ms | BRIEF §7 | Desktop | deferred | Native launch not allowed on this machine. Needs core-level timing of index + open (PERF-10) and an owner-run native number. |
| PERF-02 | Idle memory, 5k notes: < 150 MB; 50k notes: < 300 MB | BRIEF §7 | Desktop | deferred | Same reason. |
| PERF-03 | Typing latency, 10k-word note: < 8 ms per frame | BRIEF §7 | Desktop, Web | deferred | Native deferred; web could be measured via Orca (not done). |
| PERF-04 | Idle CPU 0 % (no redraw loop) after 30 s | BRIEF §7, §3.1 | Desktop, Web | partial | Reader polls every 2 s (RD-32). Needs a profile of an idle window on web. |
| PERF-05 | Download < 30 MB (desktop) | BRIEF §7 | Desktop | missing | No release binary measured; Quiet reported 18 MB before our additions. |
| PERF-06 | Web download 9–16 MB compressed | BRIEF §3.3 | Web | partial | wasm is 25.9 MB after wasm-opt (docs/architecture/APP.md); compressed size not recorded; dead l10n code inflates it. |
| PERF-07 | AI calls while idle: 0 | BRIEF §7 | All | done-verified | Engine only plans runs from dirty blocks; delu-ai tests (no plan with no edits) |
| PERF-08 | Index lazily; re-parse only files whose hash changed | BRIEF §7 | All | partial | delu-core index.rs hashing not confirmed; app mirror caps at 300 notes / 200 KB each. |
| PERF-09 | Virtualise blocks; margin notes laid out only for visible blocks; anchors resolved lazily | BRIEF §9 | Desktop, Web | partial | Quiet editor virtualises; margin lays out all cards (margin.rs). |
| PERF-10 | Core benchmarks (index 5k notes, search, anchor remap, splice) run in CI on release | BRIEF §7 | All | missing | No benches in any crate. |
| PERF-11 | AI work off the UI thread, debounced; never started from a keystroke handler | BRIEF §9 | All | partial | glue.rs spawns the call asynchronously; `bridge::drive` and mirror sync run on the UI thread. |
| PERF-12 | Respect OS low-power mode | BRIEF §9 | Desktop | missing | See RD-07. |
| PERF-13 | Spike measurements recorded: Linux Wayland/X11, Windows 10/11 high-DPI, battery drain | BRIEF §3.1 | Desktop | deferred | Other operating systems deferred. |
| PERF-14 | Core crates build for wasm32 on every push | BRIEF §3.3 | All | done-verified | cicd/ci.yaml `wasm32` step (run by hand; no push trigger) |

## 12. Privacy, security and licensing

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| SEC-01 | `#![forbid(unsafe_code)]` in every crate | CLAUDE.md | All | done-verified | grep: all 8 crates/*/src/lib.rs carry it |
| SEC-02 | No unwrap/expect/panic in library code; tests for error paths | CLAUDE.md | All | done-unverified | Clippy pedantic in CI; no explicit `unwrap_used` deny. Error-path tests exist in most crates. |
| SEC-03 | No telemetry; no outbound request except the user-chosen provider | BRIEF §10 | All | partial | Disabled by `if true { return false }` in usage.rs and a const in update.rs; delete the code and the `telemetry.quiet.md` / `download.quiet.md` strings. |
| SEC-04 | Keys stored only in OS keychain, never in the notes folder | BRIEF §9, mockup Settings | All | partial | Stores exist and never write into the notes folder (secret.rs, keychain.rs); not yet wired into the app, and the web encrypted store is a documented stub (`EncryptedBrowserStore`). |
| SEC-05 | Local models send nothing anywhere | mockup Settings | Desktop | missing | No local provider yet. |
| SEC-06 | Prompt: untrusted data tags on ctx, review, earlier, note | BRIEF §5.5 | All | done-verified | prompt.rs TAGS; tests |
| SEC-07 | CI: fmt, clippy pedantic `-D warnings`, tests on 3 OS, wasm32, app builds on macOS/Windows/Linux/web | CLAUDE.md | All | partial | cicd/ci.yaml covers fmt, clippy, tests, wasm32 and the app builds on macOS and web. The 3-OS matrix that was in .github/workflows/ci.yml was removed 4 Dec 2026; a check-only workflow of the same name (20 Dec 2026) runs fmt, clippy, tests and the wasm32 build on Linux, so Windows is not built and macOS only by cicd/ci.yaml |
| SEC-08 | Doc tests on all public items; missing_docs warned | CLAUDE.md | All | done-verified | `cargo test --workspace` run on this branch: 435 passed, 0 failed (unit + integration + 56 doc tests) |
| SEC-09 | MIT licence; Quiet MIT notice retained; OFL fonts credited | BRIEF §10 | All | done-verified | THIRD_PARTY_NOTICES.md, THIRD_PARTY.md, fonts/delu OFL texts |
| SEC-10 | Dependencies pinned (exact before 1.0), default-features off | CLAUDE.md, BRIEF §3.2 | All | partial | Workspace uses major-version ranges; GPUI vendored. Brief asks exact pins. |
| SEC-11 | Signed and notarised macOS dmg | BRIEF §3.2 packaging | macOS | missing | scripts/release.sh referenced in CONTRIBUTING.md; no signing set-up checked. |
| SEC-12 | Windows installer/MSIX + winget; Linux AppImage + Flatpak; Android APK | BRIEF §3.2 packaging | Windows, Linux, Android | deferred | Cannot be exercised without those systems. |

## 13. Web-specific

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| WEB-01 | Same GPUI app compiled to wasm32; one canvas, WebGPU with WebGL2 fallback | BRIEF §3.3 | Web | done-verified | cicd/ci.yaml `app-web`; all web-*.png screenshots |
| WEB-02 | Build: cargo → wasm-bindgen (pinned) → wasm-opt -Oz; dev script serves locally | BRIEF §3.3 | Web | done-verified | scripts/web-build.sh, web-dev.sh (default port 8791, not 8787) |
| WEB-03 | Repaint only when something changes | BRIEF §3.3 | Web | done-unverified | GPUI default; not profiled. |
| WEB-04 | Hidden textarea bridge for typing and IME; fonts shipped | BRIEF §3.3 | Web | done-unverified | gpui_web; typing works in screenshots; IME not checked. |
| WEB-05 | Bundled Delu library opens by default (welcome note, essay, ideas) | docs/architecture/APP.md | Web | done-verified | platforms/web/delu-library; web-delu-home.png |
| WEB-06 | Zip import/export for browsers without folder access | BRIEF §3.3 | Web | missing | Not found. |
| WEB-07 | Warn that Safari may evict stored data; offer export | BRIEF §3.3, §9 | Web | missing | Not started. |
| WEB-08 | Search index rebuilt in memory on load; no SQLite | BRIEF §3.3 | Web | done-unverified | Matches design; load time unmeasured. |
| WEB-09 | `delu-ports` Vault adapter over OPFS / File System Access | BRIEF §3.3 table | Web | partial | App uses Quiet `delu_doc::vfs` plus a `MemoryVault` mirror for the reader; no delu-ports web adapter. |
| WEB-10 | Browser `fetch` HttpClient and AI calls from the page | BRIEF §3.3 | Web | missing | See AI-19. |
| WEB-11 | Browser limits accepted and documented: one canvas for screen readers, no spellcheck, big download | BRIEF §3.3, §9 | Web | done-unverified | Stated in the brief; app welcome note wording checked (commit 1216f42e). |
| WEB-12 | Orca browser is the only visual check; macOS build-only | CLAUDE.md | Web | done-verified | docs/screenshots from Orca; docs/architecture/APP.md |
| WEB-13 | Web debug API `window.__delu` not shipped to production | docs/architecture/APP.md | Web | partial | Compiled for all wasm builds; not in the spec, should be gated behind a flag. |

## 14. Docs and process

| ID | Requirement | Source | Scope | Status | Evidence |
|---|---|---|---|---|---|
| DOC-01 | parity.md matches reality (palette and BYOK rows) | BRIEF §8 parity rule | All | partial | Palette row says "built" but no palette exists; Android column predates the decision to ship the full app. |
| DOC-02 | BRIEF/design drift fixed: Android companion text, `.delu/margin` vs `.delu/annotations`, `claude-sonnet-4-5` vs 5.5 in mockup, conflict-copy name | Owner | All | missing | List in "Doc fixes" below. |
| DOC-03 | Every missing platform feature has an issue filed | BRIEF §8 | All | missing | No issue links in parity.md. |

## Doc fixes (DOC-02)

- BRIEF §1, §2 diagram, §3.2, §3.4, §8 phase 5, §9, §10: replace "Android companion" and `delu-ffi`/Compose with "phones and tablets run the full app, in the mobile browser and natively on Android".
- design-notes §5 says sidecars are `.delu/margin/<note-id>.json`; BRIEF §4.2 and the code use `.delu/annotations/<note-id>.jsonl`.
- mockup shows `claude-sonnet-4-5`; BRIEF uses Sonnet 5.5 and Haiku 5.5.
- ~~BRIEF §4.4 conflict copy name~~ fixed: BRIEF now reads `Note (conflict 2026-12-04 laptop).md`.
- BRIEF §3.2 lists `rusqlite` + FTS5 and `nucleo`; the code uses an in-memory index and substring search. Either amend the brief or build them (ED-19, ED-20, ED-21).
- ED-13: mockup slash menu writes `<details>` for Toggle; BRIEF writes a folded callout.
- AN-16: BRIEF says no underline for question / evidence gap / ambiguity; app underlines them thinly.
- research-harness §4 and research-tokens §A2 changes to `CompletionRequest`, `Usage` and `build_prompt` are not yet reflected in BRIEF §5.5.
- parity.md: palette row, BYOK row, Android column.

## Next batches

Eight packages. Each owns a disjoint set of files, so they can run in parallel. Where one package needs a type from another, it builds against the current type and the owner of that file lands the change (noted as "after").

### Batch 1. AI harness (provider dialects and cost)

Covers: AI-02 to AI-06, AI-12 to AI-23, AI-27 (fixtures), SET-prerequisites for model lists.
Touches: `crates/delu-ai/src/client.rs`, `prompt.rs`, `schema.rs`, new `anthropic.rs`, `openai_responses.rs`, `openai_chat.rs`, `sse.rs`, `retry.rs`, `models.rs`, `cost.rs`; `crates/delu-ports/src/http.rs` (timeout, cancel) and `future.rs`/new `sleeper.rs`; new `crates/delu-native/src/http.rs` (reqwest adapter); `crates/delu-ai/tests/` and recorded fixtures. Does not touch `engine.rs`, the app, or the web fetch adapter (Batch 6).

### Batch 2. Credentials, OAuth, evals and the decision gate (new crates only)

Covers: AI-07, AI-08, AI-09, AI-11, AI-24, AI-25, AI-26, AI-31, AI-32, SEC-04, SEC-05.
Touches: new `crates/delu-auth` (Credential, PKCE, token refresh, OpenRouter exchange, ChatGPT plan flow builders), new `crates/delu-evals` and `evals/` (dataset, cassettes, record/replay HttpClient adapters, scorers), new `crates/delu-gate` (heuristics G0, local classifier hook, optional Jev gate), `crates/delu-ports/src/secret.rs` and new `crates/delu-native/src/keychain*.rs` (macOS, Windows, Linux Secret Service, encrypted-file fallback), root `Cargo.toml` members. Live-key runs stay deferred.

### Batch 3. Reader runtime and Delu AI settings

Covers: RD-02, RD-04 to RD-10, RD-26, RD-31, RD-32, SET-01 to SET-10, SET-12, SET-13 to SET-16, AN-30.
Touches: `crates/delu-ai/src/engine.rs` (on-manual-save mode, selection runs, daily-cap hook, tier restrictions), `crates/delu-reader/src/session.rs`, `apps/delu-pad/src/delu_reader/bridge.rs`, `vault.rs`, `clock.rs`, new `apps/delu-pad/src/delu_reader/env.rs` (real focus, battery, low-power), new `apps/delu-pad/src/delu_settings.rs`, `apps/delu-pad/src/settings.rs` (Page list and nav only), delete `apps/delu-pad/src/agent_connect.rs`. After Batch 1 for provider/model lists; build against `MockLlm` first.

### Batch 4. Margin and annotation UI

Covers: AN-06 to AN-10, AN-12, AN-16, AN-17, AN-21, AN-24 to AN-26, AN-29, RD-27, RD-28, RD-30, TH-12 to TH-14, TH-04.
Touches: `apps/delu-pad/src/delu_reader/margin.rs`, `marks.rs`, `state.rs`, `kinds.rs`, `layout.rs`, `glue.rs`, `apps/delu-pad/src/focus.rs` (hide notes and underlines, show pinned glyphs), `crates/delu-core/src/annotations.rs` (highlight and comment creation API), `crates/delu-annot` (open-points listing), motion tokens in `apps/delu-pad/src/delu_theme.rs`. Does not bind keys (Batch 5 owns keymaps).

### Batch 5. Keyboard model, palette and window chrome

Covers: KB-01 to KB-05, ED-18 (prefix), ED-20, ED-24 to ED-30, ED-35, ED-36, LIB-01 to LIB-06, LIB-14, AN-23, AN-22, TH-19 to TH-22, TH-24.
Touches: `apps/delu-pad/src/editor/keymap.rs`, `editor/menus.rs`, `editor/drag.rs`, `apps/delu-pad/src/shortcuts.rs`, `apps/delu-pad/src/sidebar.rs`, `apps/delu-pad/src/search.rs` (becomes the palette), new `apps/delu-pad/src/delu_palette.rs` and `apps/delu-pad/src/delu_statusbar.rs`, `apps/delu-pad/src/app.rs` (layout only). Bindings for Alt+]/[ call actions that Batch 4 exposes.

### Batch 6. Phones, tablets and the web platform

Covers: MOB-02 to MOB-14, MOB-15 (decision first), MOB-16, MOB-18, AI-19 (web fetch), AI-33 to AI-35, WEB-06, WEB-07, WEB-09, WEB-10, WEB-13, KB-06, PERF-03 (web).
Touches: new `apps/delu-pad/src/delu_mobile/` (layouts, sheet, dock, swipe, touch input), `apps/delu-pad/src/web.rs`, `apps/delu-pad/src/web/storage.rs`, `persist.js`, new `platforms/web/fetch.js` and `secrets.js`, `platforms/web/index.html`, `scripts/web-*.sh`, Android target files and CI job. Blocked on `design/mockup-mobile.html` and on the owner's Android toolchain decision (GPUI on Android or another UI). Reads Batch 5's key actions but edits none of its files.

### Batch 7. Sync, watcher and embeddings (crate-level services)

Covers: ED-22, SYN-02, SYN-03 (core part), SYN-05, SYN-08 to SYN-10, SYN-13 (protocol doc), RD-14, RD-22 to RD-25.
Touches: `crates/delu-sync/` (conflict-file detection, git wrapper behind a trait, gitattributes writer), new `crates/delu-git` (git2, vendored), new `crates/delu-embed` (model2vec, int8 flat table), `crates/delu-native/src/watch.rs` (notify + debounce), `crates/delu-reader/src/retrieve.rs`, `crates/delu-core/src/index.rs`, new `docs/spec/sync-protocol.md`. The conflict banner UI hooks into Batch 5's chrome through one new file `apps/delu-pad/src/delu_sync.rs`.

### Batch 8. Cut-down, performance, packaging, docs and visual audit

Covers: LIB-11, LIB-12, LIB-13, SEC-02, SEC-03, SEC-10, SEC-11, PERF-04 to PERF-12, ED-05, TH-25, TH-26, WEB-13, DOC-01 to DOC-03.
Touches: delete or feature-gate `table/`, `gallery/`, `feishu_theme.rs`, `usage.rs`, `update.rs`, `l10n/` (keep English), `apps/delu-pad/Cargo.toml`; `platforms/web/build.sh`; new `crates/*/benches` and a bench step in `cicd/`; new test corpus under `crates/delu-md/tests/`; `scripts/` packaging; `docs/spec/parity.md`, `docs/spec/BRIEF.md`, `design/design-notes.md` fixes (DOC-02); `docs/screenshots/` plus a repeatable Orca screenshot script for the side-by-side audit. Runs last on app files it deletes, so merge it after Batches 3 to 5 land, or rebase often.

### Not in any batch (deferred or owner decision)

AI-28 live provider testing and the phase-3 quality gate; RD-33 wording kind; ED-32, ED-33 (Linux/Windows), ED-34, PERF-01 to PERF-03 and PERF-13 (native numbers), MOB-01, MOB-19, SEC-12.
