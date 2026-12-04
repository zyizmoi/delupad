# Obsidian

> 2026-12-02. Sources: the lead's read-only code audit (based on caf4d00e), compat-line probes, and the synthetic vault corpus test (`compat_obsidian`, see "Corpus test"). Rows marked "probe" are not yet pinned as tests and must not be cited externally.

## Summary

- **What we can truthfully say now**: open an Obsidian vault directly and edit in place. Files that were not changed are not written. Blocks that were not changed keep their exact bytes. Wikilinks, image embeds, callouts, footnotes, math and front matter are still there after saving. Renaming updates `[[…]]`.
- **What we cannot yet say**: "Obsidian compatible". In a block that was edited, several common syntaxes are escaped or rewritten (the "⚠ changes meaning" rows below). When the merge check fails, the whole file is rewritten in standard form. Properties, tags, note embeds, Canvas and Bases are not supported.

## Risk order (fix order)

1. **Edited blocks lose syntax** (this rewrites user content). Fix principle: syntax we do not recognise is kept as written, never escaped or rewritten. Fixed on 2026-12-02: an edited block keeps only the escapes needed to read it back (`least_escaped`, judged by Delu Pad's own reader, and escapes the author already wrote are kept), block-marker escapes at line start, unknown code fence labels as written, `~x~` as literal text in files, and bare URLs unchanged. Fixed the same day: nested callouts, `*`/`+`/`1)`/`[X]`, tab indentation, `~~~`/`js` as the file wrote them, to-dos and `[/]` in the same list, and `#######`. Left: lazy continuation lines, and list items with indented child paragraphs.
2. **Whole-file fallback** (`write_file_with`): when the spliced result does not read back the same, the whole file is rewritten in standard form. Changed on 2026-12-02: first try full escaping. If the standard form itself cannot be read back, keep the lines that were not touched (2 of the random 3000 files fell back, both of this kind). Left: when the standard form reads back but the splice does not, the whole file is still rewritten. This did not appear in the random test. To do: fall back block by block.
3. ~~Pasted images go into the hidden `.assets/`~~: fixed on 2026-12-02 (#513). When a Markdown file in a library Obsidian vault is saved, the in-vault images and attachments it uses are copied to `attachmentFolderPath`. A pasted image is named `Pasted image <time>`, and links are written according to `useMarkdownLinks` and `newLinkFormat`. Left: a file created by "Import Markdown" still links to `.assets/` on its first write, and moves only when the image block is next edited.
4. ~~New files default to `.xml`~~: fixed on 2026-12-02. In an Obsidian vault, and in a folder where `.md` is the majority, ⌘N and quick note create `.md` by default (except when the setting pins quick new to "Document"). A new library writes a `.gitignore` into `.delu/library/` (once only) that excludes machine-local files. `.delu/library/` itself still shows up in synced drives.
5. Note and PDF embeds do not render (a note embed shows as a link to the note, a PDF as raw text), and block-ID links do not jump (owner decision: no new features). Updating `![[…]]` on rename is fixed.
6. No properties UI, `aliases` and `tags` are not recognised, and there is no tag index.
7. `.canvas` and `.base` are ignored. `==highlight==` and `%%comment%%` show as raw text.

## How to use

| Way | Entry | Notes |
|---|---|---|
| Open the vault directly | Add a top-level folder (`top_folders.rs`) | Edits `.md` in place. The vault gains `.delu/library/` (with its own `.gitignore`). Inserted images go into `.assets/` first. On save they are copied to Obsidian's attachment folder, and the file links to that copy |
| Copy import | Import from other apps → Obsidian (`src/import_sources.rs`, `ImportKind::Folder`) | Copies into the Delu Pad library. The original vault is untouched |

Files visible in the library: `.md` / `.markdown` / `.mdown`, images, PDF and other allow-listed types (`shown::LIBRARY_FILES`). `.canvas` and `.base` are not shown (missing, see below).

## Syntax matrix

For the meaning of the columns see the [README](README.md#notation). "Untouched" means the file has this syntax but the user only edited other blocks. Under the probe, every such case is "unchanged", so the tables do not repeat it. They list only the display and "When this block is edited".

### File level

| Feature | Status | Display | When this block is edited | Code | Test |
|---|---|---|---|---|---|
| YAML front matter | Kept | Not shown, cannot be edited (the properties panel belongs to the sync line, see properties-api.md in shared notes) | Unchanged (always written back as is) | `markdown::front_matter`, `store.rs serialize_with_copies` | `front_matter_needs_a_closing_line`, `saving_keeps_untouched_lines` |
| `created` / `updated` etc. in front matter | Read-only | Used as the document's created/modified time | n/a | `markdown::front_matter_times` | `front_matter_says_when_a_page_was_made_and_changed` |
| `tags:` / `aliases:` | Missing | Not used for tags, not used to resolve `[[alias]]` | n/a | n/a | n/a |
| CRLF, BOM | Round trip | n/a | Unchanged | `preserve`, `serialize_with_copies` | `saving_keeps_untouched_lines` (CRLF) |
| Whole-file fallback | Partly fixed | n/a | When the splice does not read back, first switch to strict blank lines, then to full escaping. Rewrite the whole file only if the standard form itself reads back. Otherwise keep the untouched lines | `markdown::write_file_with` | `markdown::tests::untouched_lines_outlive_what_the_writer_cannot_say` |
| No newline at end of file | Round trip | n/a | Unchanged (editing the last block does not add a newline) | `preserve` | `compat_obsidian` |
| Format of new notes | Yes | ⌘N and quick note create `.md` in Obsidian vaults and in folders where `.md` is the majority. When quick new is pinned to "Document", the setting wins. The "New" menu is unchanged | n/a | `markdown::markdown_by_default`, `folders.rs` `quick_markdown`, `settings::quick_new_markdown_in` | `markdown::tests::new_documents_are_markdown_where_markdown_lives` |
| What Delu Pad writes into the vault | n/a | `.delu/library/` (per-device metadata, `history/` up to 200 MiB, `trash/`, `local/`). The first image insert creates `.assets/`. Deletes go to `.delu/library/trash/` instead of Obsidian's `.trash/`. Changing the title changes the file name | n/a | workspaces.md:126 | To do (Store level) |
| Inline base64 images | Equivalent rewrite | Extracted to `.assets/b64-*` | On the next save that block is rewritten as a file reference | `data_images::absorb` | n/a |
| `.obsidian/` | Not touched | Skipped by the scan | n/a | `markdown::INTERNAL_FOLDERS`, the scan skips dot-prefixed names | To do (Store level) |
| `.canvas` / `.base` | Missing | Not shown. `[[Board.canvas]]` reads as a link, `![[Tasks.base]]` shows as raw text | Unchanged | n/a | `compat_obsidian` |

### Links and embeds

| Feature | Status | Display | When this block is edited | Code | Test |
|---|---|---|---|---|---|
| `[[Note]]` | Round trip | Link, opens on click. Resolution rules match Obsidian (shortest path, across roots) | Unchanged | `markdown::wiki_parts`, `resolve_wiki` | `wiki_links_read_as_links_and_write_back`, `wiki_links_resolve_like_obsidian` |
| `[[Note\|alias]]` | Round trip | Shows the alias | Unchanged | Same as above | Same as above, `wiki_parts_split_page_heading_and_alias` |
| `[[Note#Heading]]`, `[[#Heading]]` | Round trip | Link, jumps to the heading | Unchanged | `heading_anchors`, `find_heading` | `heading_anchors_and_links` |
| `[[Note#^blockID]]` | Round trip (no jump) | Link showing the raw text `Note#^abc`. Click only opens the note | Unchanged | `wiki_parts` | `compat_obsidian` |
| `[[alias]]` (front matter `aliases`) | Missing | Does not resolve | n/a | `resolve_wiki` | n/a |
| Update `[[…]]` and `![[…]]` after rename/move | Round trip | On rename, files that reference it are rewritten. When the Obsidian vault has `alwaysUpdateLinks: false`, they are not rewritten (same as Obsidian) | n/a | `store.rs` move section, `markdown::retarget_wiki`, `retarget_embeds` | `store::tests::moves_rewrite_wiki_links`, `store::tests::moves_rewrite_wiki_embeds_unless_the_vault_says_not_to` |
| `[[N\|alias]]` in a table | Round trip | Link | Unchanged | `pipe_table` | `compat_obsidian` |
| `[x](<My Note.md>)` | Round trip | Link | Equivalent rewrite to `My%20Note.md` | `link_at` | `compat_obsidian` |
| `![[pic.png]]`, `![[pic.png\|300]]` | Round trip | Image (with width). Found through `attachmentFolderPath` and through the hidden folder | Unchanged. **Changing image width in Delu Pad**: for an Obsidian vault in the library it is written as `![[name\|width]]`. For a local file outside the library it is written as `![](path)` or `<img width>` (equivalent rewrite) | `markdown::wiki_images` | `wiki_embeds_become_pictures_when_the_file_is_there`, `wiki_embeds_round_trip_in_place`, `wiki_embeds_reach_pictures_in_a_hidden_attachment_folder`, `obsidian_picture_queries_and_widths`, `store::tests::wiki_embeds_show_as_pictures_and_stay_written`, `transfer::tests::imported_vault_embeds_become_library_pictures` |
| Where pasted/inserted images and attachments go | Round trip | Copied to `attachmentFolderPath` on save (`/` or unset = vault root, `./` = same folder, `./x` = x under the same folder, anything else = a folder in the vault). A pasted image is named `Pasted image YYYYMMDDHHMMSS`. An image with an original name keeps it. On a name clash, add ` 1`. When `useMarkdownLinks` is false, write `![[…]]`, otherwise `![](…)`. Paths follow `newLinkFormat` (default shortest) | The copy is not moved again. The original in `.assets/` is handled by the unused-asset cleanup | `markdown::Attach`, `Writer::attached`, `store.rs` `write_doc_against` | `markdown::tests::attachments_follow_the_vaults_settings`, `store::tests::pictures_in_an_obsidian_vault_go_where_the_vault_keeps_attachments`, `store::tests::wiki_embeds_show_as_pictures_and_stay_written` |
| `![[Note]]`, `![[Note#Heading]]`, `![[Note#^id]]` note embeds | Kept | Shown as a link to the note and heading, drawn like a wikilink (the `delu-wiki:!` link, `paste::EMBED_LINK`); **not expanded** (owner decision: no embed rendering) | Unchanged. Updated on rename | `markdown::wiki_embeds`, `paste::is_note_embed` | `store::tests::moves_rewrite_wiki_embeds_unless_the_vault_says_not_to`, `markdown::tests::note_embeds_read_as_links_and_write_back` |
| `![[doc.pdf#page=3]]` | Kept | Raw text | Unchanged | n/a | `compat_obsidian` |

### Blocks

| Feature | Status | Display | When this block is edited | Code | Test |
|---|---|---|---|---|---|
| Callout `> [!note] Title` | Round trip | Callout block with type, icon and color. Unknown types are kept | Unchanged (the title is the first paragraph, bold on the whole line. If you remove the bold from the title, it becomes body text) | `paste::md_callout`, `markdown::callout_title` | `callouts_in_a_markdown_file_round_trip`, `markdown::tests::edited_blocks_keep_how_the_file_wrote_them` |
| Fold `[!tip]-` / `[!tip]+` | Round trip | The fold sign is kept in `md-type` | Same as above | Same | Same |
| Nested callout `> > [!tip]` | Kept | The outer one is a callout. The inner one shows as the text `> [!tip] …` | Unchanged | `Writer::callout_body` | `markdown::tests::edited_blocks_keep_how_the_file_wrote_them` |
| Task `- [ ]` / `- [x]` / `- [X]` | Round trip | Checkbox | Unchanged | `paste::todo_prefix`, `as_written` | `random_edits_keep_files_readable`, `markdown::tests::edited_blocks_keep_how_the_file_wrote_them` |
| Custom task states `[/]` `[-]` `[>]` `[?]` | Kept | Plain list item, the text carries `[/]` | Unchanged (counted as the same list as normal to-dos, no blank line inserted) | `todo_prefix`, `least_escaped`, `Writer::pieces` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words`, `markdown::tests::edited_blocks_keep_how_the_file_wrote_them` |
| Nested lists (tab indent, Obsidian default), `*` `+` list markers | Round trip | n/a | Unchanged | `as_written` | `markdown::tests::edited_blocks_keep_how_the_file_wrote_them` |
| `1)` ordered list | Round trip | n/a | Unchanged | `as_written` | `markdown::tests::edited_blocks_keep_how_the_file_wrote_them` |
| Two lists split by a blank line (`1)` then `1.`, `*` then `+`) | Round trip | The second one restarts at 1 | Unchanged (not merged, numbering not continued) | `paste::md_blocks`, `preserve` | `compat_obsidian` |
| Indented child paragraph under a list item | Round trip | Child paragraph | Unchanged | `paste::md_blocks` (outdent by the minimum indent) | `compat_obsidian` |
| Quote `>` (multi-paragraph, consecutive lines) | Round trip | n/a | Unchanged (no empty `>` line inserted between lines) | `as_written` | `compat_obsidian` |
| Quote lazy continuation `> a⏎lazy` | Round trip | Both lines are inside the quote (same as CommonMark) | Equivalent rewrite: the continuation line gets `> ` added | `paste::md_blocks` | `compat_obsidian` |
| Code block (backticks, tildes) | Round trip | Highlighted | Unchanged: `~~~` and the language as written (`js`) are kept | `lang::from_token`, `as_written` | `markdown::tests::edited_blocks_keep_how_the_file_wrote_them` |
| **Unknown-language code blocks**: `dataview`, `dataviewjs`, `query`, `tasks`, plugin code blocks | Kept | Plain-text code block, label as written | Unchanged (a fence label in a file is accepted only as an exact alias. If it is not recognised, it is left as written) | `paste::md_blocks` (`lang::from_token`), `Writer::block` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| mermaid | Round trip | Rendered diagram (pele-rs) | Unchanged | `pre lang="mermaid"` | `mermaid_fences_round_trip` |
| Math block `$$…$$` | Round trip | Centered formula | Unchanged: a one-line formula is also written back as a `$$` block | `paste::display_math`, `Writer::block` | `display_math_round_trips`, `edited_blocks_keep_how_the_file_wrote_them`, `compat_obsidian` |
| Table | Round trip | Alignment kept, column widths stored in `.delu/library` | Unchanged (the alignment row is kept as written) | `pipe_table`, `as_written` | `exports_tables`, `compat_obsidian` |
| Divider `***` / `---` | Round trip | n/a | Unchanged | `divider` | `compat_obsidian` |
| Setext heading `Title⏎===` | Missing | **Shown as a paragraph plus `=====`** | Unchanged | `md_blocks` | `compat_obsidian` |
| `## Heading ##` | Round trip | n/a | Equivalent rewrite: the trailing `##` is removed | n/a | Probe |
| `####### seven` | Kept | Plain paragraph (a heading in a file has at most six levels) | Unchanged | `paste::md_blocks` | `markdown::tests::edited_blocks_keep_how_the_file_wrote_them` |
| Indented code block (4 spaces) | Missing | Shown as a paragraph with leading spaces | Unchanged | n/a | `compat_obsidian` |
| Footnote `[^1]` + `[^1]: …` | Round trip | The reference is superscript, the definition is a plain paragraph | Unchanged | `paste::footnote_ref` / `footnote_def` | `footnotes_are_written_back_as_they_are` |
| Inline footnote `^[…]` | Kept | Raw text | Unchanged | `least_escaped` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| Comment block `%%⏎…⏎%%` | Kept | **Shown as visible text** | Unchanged | n/a | `compat_obsidian` |
| HTML block `<div>`, `<details>`, `<!-- -->` | Kept | Each line shows as one raw-text paragraph | Unchanged | `least_escaped` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| Block ID on its own line `^list-id` | Kept | Raw-text paragraph | Unchanged | n/a | `compat_obsidian` |

### Inline

| Feature | Status | Display | When this block is edited | Code | Test |
|---|---|---|---|---|---|
| `**bold**` `*italic*` `~~strike~~` `***bold italic***` | Round trip | n/a | Equivalent rewrite: `_i_` → `*i*`, `__b__` → `**b**`. List markers `*` `+` → `-` | `paste::md_inline`, `markdown::inline` | `exports_common_blocks` |
| `<u>underline</u>` | Round trip | Underline | Unchanged | Same as above | `underline_round_trips` |
| Inline math `$…$` | Round trip | Formula | Unchanged | `has_math` | `inline_equations_are_not_escaped` |
| Single tilde `~x~` | Kept | Raw text (no longer read as underline in files. Still underline when pasting Feishu Markdown) | Unchanged | `paste::FileRules` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| Characters that need escaping `my_var`, `2*3` | Round trip | n/a | Unchanged. Only what would read back differently is escaped (`2*3*4` → `2*3\*4`) | `least_escaped` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| Highlight `==…==` | Kept | **Raw text, not highlighted** | Unchanged | n/a | `compat_obsidian` |
| Tag `#tag`, `#a/b` | Kept | **Raw text, no tag feature** | Unchanged | n/a | `compat_obsidian` |
| Tag with underscore `#my_tag` | Kept | Raw text | Unchanged | `least_escaped` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| Block ID `paragraph ^abc123` | Kept | Raw text | Unchanged | n/a | `compat_obsidian` |
| Inline comment `%%…%%` | Kept | Shown as visible text | Unchanged | n/a | `compat_obsidian` |
| Dataview inline fields `Key:: value`, `` `= expression` `` | Kept | Raw text / inline code | Unchanged | n/a | `compat_obsidian` |
| Inline HTML `<mark>` `<sup>` `<sub>` `<span style>` | Kept | Raw tag text | Unchanged. An escape the author wrote, such as `\<b>`, is also kept | `least_escaped` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| Autolink `<https://…>` | Kept | Raw text | Unchanged | `least_escaped` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| Bare URL `https://…`, `www.…` | Round trip | Link | Unchanged | `paste::md_inline`, `markdown::inline` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| Reference link `[a][r]` | Kept | Raw text | Unchanged | `least_escaped` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| Backslash escapes `\*`, line-start `1\.`, `\#` | Round trip | Shown without the backslash | Unchanged: text at line start that looks like a block marker (`# ` `> ` `- ` `+ ` `1. ` `1) ` `---`) is escaped on write, and escapes already in the file are kept | `markdown::hold_start`, `least_escaped` | `markdown::tests::words_that_open_like_a_block_stay_words` |
| Hard break: two trailing spaces / `\` | Partial | Two lines read as two paragraphs (same as Obsidian's default display) | Trailing `\`: unchanged. Two trailing spaces: removed (Obsidian's default display is the same) | `least_escaped` | `markdown::tests::edited_blocks_keep_what_the_reader_takes_as_words` |
| `:smile:` | Kept | Raw text (Obsidian does not render it either) | Unchanged | n/a | `compat_obsidian` |

## Corpus test

`crates/delu-doc/tests/compat_obsidian.rs`, corpus `crates/delu-doc/tests/fixtures/compat/obsidian/vault/` (synthetic content, including `.obsidian/`, an attachment folder, CRLF and BOM files, `.canvas`, `.base`). The tests open a temporary copy through `Store`:
- `opening_and_saving_unchanged_pages_changes_no_byte`: open and save every page without editing. Every byte in the vault is unchanged. Only `.delu/library/` is added.
- `an_edit_to_every_block_changes_only_what_the_matrix_lists`: type at the end of every block on every page. The result matches `expected/` byte for byte. Apart from the typed text, `expected/` differs from the originals in only two equivalent rewrites: the lazy continuation gets `> `, and `[x](<My Note.md>)` becomes `My%20Note.md`. After regenerating with `FDL_BLESS=1`, review it line by line.

Rows in the tables that cite `compat_obsidian` are covered by these two tests.

Known limit: after a block between a "list" and a "4-space-indented paragraph" is deleted, the two sit next to each other, and the indented paragraph is read as a child paragraph of the list item. The existing lines stay unchanged. This appeared 3 times in the random test of 3000 files.

## Root cause of the "When this block is edited" problems

Only blocks that were changed are regenerated in Delu Pad's standard form (`Writer::block` → `inline` → `escape`). Syntax that Delu Pad does not model is parsed as plain text. On regeneration, the `[`, `<`, `\` in it are escaped, or the line-start marker is not escaped. The fix has two layers (see the work plan):
1. **Keep inline source text**: when parsing, record the source of each run of plain text. On write-back, if the text did not change, output the source as is. Only text runs the user really edited are escaped. This layer closes all the "not recognised, so escaped" cases at once: HTML, `^[…]`, `[/]`, `[a][r]`, `<url>`, `\` line breaks and so on.
2. **Model common syntax**: highlight, tags, nested callouts, custom task states, unknown-language code blocks, note embeds, `%%` comments, Setext headings and so on each become "round trip" one by one.

## Feedback

(The 2026-12-02 lead Obsidian audit is merged into this page. To archive: GitHub issues, and feedback on X in `Delu Pad Maintenance/`. Known related: #463 Obsidian single newline, #464 absolute-path images, #469 Windows separators, #471 @ mentions, #513 attachment location.)

## Format tracking

| Date | Change | Impact |
|---|---|---|
| n/a | Obsidian Bases (`.base`, database views defined in YAML) | Not shown. `![[x.base]]` is kept as raw text. Relation to data tables to be evaluated. #498 "Import Obsidian bases" |
| n/a | JSON Canvas (`.canvas`, open format) | Not shown. Evaluate mapping to a whiteboard (Excalidraw) read-only preview or import |
