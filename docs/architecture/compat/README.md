# Compatibility with other note tools

> First draft (2026-12-02, compatibility track). The Obsidian audit is merged in. Rows marked "probe" are not cited externally until they become tests.

We claim compatibility only as far as this page says. Every row needs a code location and a test name. A row marked "probe" is the result of a one-off probe that is not yet a test. It does not count until it becomes a test.

## Notation

| Mark | Meaning |
|---|---|
| **Round trip** | Can be shown and edited, and is saved back in a form the other tool understands |
| **Preserved** | Not understood or not rendered, but kept in the file byte for byte (the UI shows it as raw text or a code block) |
| **Import conversion** | Converted to Delu Pad blocks in a one-time import. The source file is untouched and nothing is written back in the other tool's format |
| **Missing** | Not handled: may display wrongly, or may be lost |

The "When this block is edited" column answers one question: **if the user edits a block that contains this syntax (for example types one character on that line), what happens when it is saved?**
- **Unchanged**: the syntax stays as it was.
- **Equivalent rewrite**: the spelling changes, but the display and meaning in the other tool stay the same (for example `_x_` → `*x*`).
- **⚠ Meaning changed**: after saving, the meaning changes in the other tool or the syntax breaks. This class is the first priority to fix.

## Global guarantees (in-place editing of Markdown files)

These hold for every Markdown source (`crates/delu-doc/src/markdown.rs` `write_file_with` / `preserve`, FORMAT.md "Markdown files"):

1. **An unchanged file is not written.** Open it, browse it, close it: the file bytes stay the same.
2. **Unchanged blocks are kept byte for byte.** If one block is edited, the other blocks and the blank lines between them are written back as they were (blocks are matched by longest common subsequence). Tests: `markdown::tests::saving_keeps_untouched_lines`, `random_edits_keep_files_readable`. Probe: for 70 Obsidian syntaxes, "edit a neighbor" leaves everything unchanged.
3. **Front matter is kept as is.** BOM and CRLF are kept (`serialize_with_copies`, `store.rs`).
4. **Only edited blocks are regenerated**, in Delu Pad's standard form, with only the escapes needed to read them back. Forms that Delu Pad reads as plain text (`- [/]`, `<mark>`, `#my_tag`, `^[…]`) are written back as they are. Escapes written by the author in the file are kept. Text at the start of a line that looks like a block marker is escaped (`markdown::least_escaped`, `hold_start`). The remaining rewrites are listed in the "When this block is edited" column of each page.
5. In the top-level folder, Delu Pad adds only `.delu/library/` (metadata, version history) and `.assets/` on the first image insert. It does not read or write `.obsidian/`, `.git/`, `.trash/` (the scan skips every name that starts with a dot).

Known global exceptions (to be fixed, see each page):
- **Whole-file fallback**: when the preserved result reads back differently from the document, and the standard form does read back, the whole file is rewritten in the standard form. Guarantee 2 no longer holds then. If the standard form does not read back either, the untouched lines are kept. To be changed to a per-block fallback.
- A file with no trailing newline gets one after any block is edited (equivalent rewrite).

## Tools

| Tool | Method | Status | Page |
|---|---|---|---|
| Obsidian | Open the vault directly and edit in place, or import a copy | Unchanged content is safe. Editing a block that has certain syntax has ⚠ meaning changes (escapes, nested callouts, custom task states, unknown code block languages) | [obsidian.md](obsidian.md) |
| Notion | Import an export package, export for Notion | **No dedicated support**: an export package can only be imported as a plain Markdown folder. ID suffixes, the subpage hierarchy and database CSVs are not handled | [notion.md](notion.md) |
| SiYuan | Workspace / notebook / `.sy.zip` import (one way) | Import is complete. Block references, embeds and databases are downgraded | [siyuan.md](siyuan.md) |
| Typora, iA Writer, plain Markdown | Open a folder or import a copy | Follows the global guarantees above. Inline HTML tags are escaped when edited | Merged into the general Markdown part of obsidian.md |
| Logseq | Import a copy (plain Markdown folder) | Not specifically tested: outline `- ` nesting, `key:: value` properties and `((uuid))` block references are all treated as plain text | Second tier, to be written |
| Feishu / Lark | DocxXML native format, paste | DocxXML is Delu Pad's own format, see FORMAT.md. For paste, see the `paste.rs` `feishu_*` tests | Second tier, to be written |
| Bear, Apple Notes, Evernote (.enex), Craft | — | Missing | Second tier, not scheduled |

## Maintenance rules

- When you add or fix an item, change its row here and add the test name in the same change. Write test names as full paths (`module::tests::name`).
- When an Obsidian or Notion issue or user report arrives, add a row to the "Feedback" section of the matching page (source, date, which row it belongs to).
- When the other tool's format changes (for example Obsidian Bases `.base`, Canvas `.canvas`, Notion export format changes), record the version and the impact in the "Format tracking" section of the matching page.
