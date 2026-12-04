---
name: delu-pad
description: Read, search, edit and organize the user's Delu Pad notes library (documents and Markdown notes) with the `delu` command line tool. Use it whenever a task touches the user's notes or knowledge base — "my notes", "my library", "Delu Pad", notes, note library, knowledge base, weekly report, meeting minutes, todos — to find or summarize something in them, write a new note, update or reorganize existing ones, collect todos. Edit the library through `delu`, not by writing its files directly.
---

# Delu Pad: the user's notes library

Delu Pad keeps notes as plain files in the folders the user opened in it:
`.xml` documents and `.md` notes. The
user edits them in the app; you work on the same files with `delu`, which
keeps them valid, rewrites links when a document moves, keeps every replaced
text as a version, and refuses to overwrite a change made since you read.

## First: is `delu` there?

Run `delu version`. If it is not found, it ships inside the Delu Pad app:

- **macOS**: ask the user to click Settings › Agent › Install command line tool in
  Delu Pad (it links `delu` into `~/.local/bin`), or do it yourself:
  `mkdir -p ~/.local/bin && ln -sf /Applications/Delu Pad.app/Contents/MacOS/delu ~/.local/bin/delu`
  (the app may be in `~/Applications` instead). If `~/.local/bin` is not on
  the PATH, add `export PATH="$HOME/.local/bin:$PATH"` to `~/.zshrc` (or the
  user's shell profile) and call `~/.local/bin/delu` until a new shell.
- **Windows**: the installer puts `delu.exe` on the user's PATH (open a new
  terminal); otherwise it is in the install folder beside `delu-pad.exe`,
  `%LOCALAPPDATA%\Programs\delu.md\` by default.
- **Linux**: `bin/delu` in the `.tar.gz` package; the AppImage runs it when
  called through a link named `delu` (`ln -sf /path/to/delu-pad-*.AppImage ~/.local/bin/delu`).
- No Delu Pad, or an app without `delu` in it: ask the user to download
  the latest Delu Pad from https://delu.md and open it once.

Then `delu ls` lists the folders the app has open: you are set.

## Commands

```
delu ls [FOLDER] [-r] [--kind doc|md]   what is there (no folder: the top folders)
delu find WORDS… [--in FOLDER]        documents holding every word, with matching blocks and refs
delu outline DOC                      headings with refs and sizes: read this before a long document
delu read DOC#REF --section           one section (refs look like #3~k7f2); the whole: delu read DOC
delu blocks DOC --kind todo --undone  blocks by kind, text, state
delu new TITLE [--in FOLDER] --md '…' a new document from Markdown (--kind md)
delu insert DOC --end-of HEADING --md '…'   add to a section (or --after REF, --start, --end)
delu replace DOC#REF --section --md '…'     rewrite a block or a heading's section
delu set DOC#REF --text '…' | --done  change one block
delu run script.js                    a JavaScript script against `lib`: many steps, one transaction
delu folders add PATH                 put a folder in the app's sidebar (where it is); folders remove NAME
delu open DOC#REF                     show the user a document in the app, at that block
```

Paths start at a top folder's name (`Delu Pad/Work/Weekly`, extension optional);
a title only one document has works too. New content is Markdown;
`[[path or title]]` links another document. Reads print the document's
**rev**: pass it back with `--expect-rev REV` when you write. Every write
takes `--dry-run`. Use `delu run` instead of many commands when the steps
do not need your judgement in between.

For everything else (the script API, conditions and date ranges,
history, imports) read `references/guide.md` next to this file, or run
`delu guide`; `delu help COMMAND` shows one command.

## Working in someone's library

These are the user's own notes; they may have the app open while you work.

- Read before you write: `outline`, then only the sections you need.
- Prefer adding over rewriting. Do not delete, move, rename, restore or
  rewrite whole sections of existing documents unless the user asked for it.
- For a change across several documents, or a large one, run it with
  `--dry-run` first and show the user the diff when it is not clearly what they asked.
- Put new documents where the user said; if they did not say, where related
  documents are, and tell them where.
- After writing, tell the user what changed: the paths, and what was added or changed.
- If you got it wrong, undo it: `delu history DOC`, then `delu restore DOC 1`.
- On `stale_ref`, `stale_rev` or `conflict` the document changed since you read
  it (the user may be typing in it): read it again and redo the edit; never force it.
- Never write the library's files directly, and leave its `.delu/library/` folder alone.
