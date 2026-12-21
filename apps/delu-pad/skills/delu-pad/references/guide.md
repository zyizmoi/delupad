# delu: the Delupad library for agents

`delu` reads, searches and edits a Delupad library: a folder of notes
(`.md` Markdown; older `.xml` DocxXML pages are still read and edited). `delu guide` prints this guide as the installed `delu` knows
it; `delu help COMMAND` shows one command in detail.

The library is plain files, and you may read them directly. Edit through
`delu` instead: it keeps the structure valid, rewrites links when a document
moves, keeps the replaced text as a version, and refuses to overwrite a
change made since you read. A person may have the same document open in the
app; a clean editor there takes in what you wrote.

## Two ways in

- **Commands** for one step: `delu outline Weekly`, `delu insert Weekly --after '#3~k7f2' --md '...'`.
- **`delu run`** for anything with a loop, a filter or several steps: a short
  JavaScript script against `lib`. Intermediate results stay in the script;
  only what you print or return comes back. The whole script is one
  transaction: if it throws, nothing is written.

Prefer one `run` over many commands when the next step does not need your
judgement on the previous result.

## Addressing

- A document is its path (`Work/Weekly.md`; the extension may be left off) or its title.
- A block is a **ref** as `outline`, `blocks` and `find` print it: `#3~k7f2`,
  its 1-based position (`#3.2` is the second child of `#3`) and a
  fingerprint of its text. A ref checks itself: if the document changed and
  the block moved, it is still found; if the block itself changed or is
  gone, the command fails with `stale_ref` instead of touching another block.
  So you can use refs from an earlier read; on `stale_ref`, read again.
- On the command line the block may also be the next argument: `delu delete Weekly Risks --section`.
- A bare position (`#3`) or a heading's text (`'Progress'`) also works, unchecked;
  a text that several headings contain fails with `ambiguous_ref`, listing their refs.
- `--section` (or `{section: true}`) extends a heading to its section: the
  heading and everything after it up to the next heading at its level or above.
  `--no-heading` (`{section: true, heading: false}`) is the section without its heading.
- `--end-of HEADING` (`{endOf: ref}`) places new or moved blocks at the end of
  that heading's section, e.g. a new item at the end of a section's list.
- Each read prints the document's **rev**. `--expect-rev REV` on a write fails
  with `stale_rev` if the document changed at all since.
- Inside one `delu run`, every block also has an **id** (`b17`) that stays put
  however the script edits the document. Block objects carry both.

## Commands

```
delu ls [FOLDER] [-r] [--kind doc|md|folder] [--sort path|place|modified|created|title]   place: the sidebar's order
delu find WORDS… [--in FOLDER] [--limit N]    documents holding every word, best first, with matching blocks
delu outline DOC                              headings with refs and section sizes; rev
delu read DOC[#REF] [--section|--no-heading] [--as md|text|xml|json] [--max-chars N]   the body (the title is the document's name); 40000 chars by default, 0: all
delu blocks DOC[#REF] [--kind K] [--grep TEXT] [--done|--undone]
delu links DOC                                @mentions out of DOC and into it
delu path DOC|FOLDER [--relative]             the file or folder on disk (what Delupad's Copy path copies); every command takes it back as DOC
delu check                                    unreadable files, broken links, empty pages, unused assets

delu new TITLE [--in FOLDER | --child-of DOC] [--md TEXT|-] [--kind md|doc]   a Markdown note; --kind doc: an older .xml page, the only kind with subpages (--child-of)
delu mkdir NAME [--in FOLDER]
delu insert DOC [--after|--before|--into|--end-of REF | --start | --end] --md TEXT|-
delu replace DOC#REF [--section] --md TEXT|-
delu delete DOC#REF [--section]
delu move DOC#REF --after|--before|--into|--end-of REF | --start | --end [--section]
delu set DOC#REF [--text TEXT] [--done|--undone] [--kind text|h1..h9|bullet|ordered|todo|quote|code] [--seq-auto|--no-seq-auto]
              [--align left|center|right] [--bg COLOR] [--color COLOR] [--highlight COLOR]   none clears
delu replace-text DOC FIND WITH [--regex]   every hit, any case, one change ($1 with --regex)
delu tidy-spacing DOC       a space between Chinese and Latin letters or digits
ITEM below is a document, or a folder written with a trailing slash (Work/Projects/):
delu rename ITEM TITLE
delu mv ITEM… FOLDER        (into another top folder too; its name alone: its top)
delu mv ITEM --before ITEM | --after ITEM | --start | --end [--in FOLDER]   the sidebar's order
delu rm ITEM…               to the trash (kept 30 days unless `delu settings` says otherwise)
delu duplicate ITEM [TITLE] a copy beside it ("<title> copy")
delu pin|unpin ITEM…        the sidebar's Pinned list
delu info ITEM              where, created/modified, words, characters, size, versions
delu props DOC [--icon EMOJI|none] [--width standard|wide|full]
              [--reading on|off] [--outline on|off] [--info-row off|created,modified]
delu convert DOC --to md|doc [--force]      Markdown or an older .xml page; error confirm lists what would be lost
delu export DOC --to FILE.md [--all] [--force]   --all: pictures and files in FILE.assets/

delu folders                the folders the app's sidebar lists (name, path, key, default)
delu folders add PATH [--force]     open a folder there, where it is (nothing copied)
delu folders remove NAME|PATH|KEY   off the sidebar; its files stay
delu folders rename NAME NEW | delu folders order NAME…   rename on disk; put first, in this order
delu open DOC[#REF]         show it in the app, scrolled to that block and selected (launches the app)
delu open --folder FOLDER | --trash   a folder's page, or the trash;  delu new … --open: open what it made

delu history DOC [VERSION]  versions kept (1 = newest), or what changed since one
delu restore DOC VERSION    put DOC back as it was (undoable: the current text is kept first)
delu history save DOC [--label NAME] | history label DOC VERSION [NAME] | history delete DOC VERSION… | history copy DOC VERSION [TITLE]
delu trash                  what is in the trash
delu trash purge NAME… --force | delu trash empty --force   delete for good
delu untrash NAME…          bring documents and folders back
delu import PATH… [--in FOLDER]   .md/.txt (kept as written), .xml; a folder of notes
                             (Obsidian, Typora…) with its folders
delu settings [--trash-days N] [--history-limit N]   days the trash keeps things, versions kept
delu assets | delu assets clean [NAME…]   pictures and files no document uses
delu guide import [--in FOLDER]   Delupad's welcome notes as a new folder

delu run [FILE|-] [-e CODE] [--timeout SECS]
delu call OP [JSON]         any operation by name, as run's lib calls it
delu batch [JSON|-]         [{"op": NAME, "args": {…}}, …] as one commit: one fails, none is written
```

For programs: `--json` (or `--format json`) prints one JSON object; an error
goes to stderr as `{"error": {"code", "message", "hint"}}`. Exit codes: 0
done; 2 usage, bad_args; 3 not_found, ambiguous, stale_ref; 4 stale_rev,
conflict; 1 the rest (io, confirm: add --force, exists, bad_kind…). Fields
are only ever added.

Every write takes `--dry-run` (print what would change, write nothing) and
`--expect-rev REV`. New content is Markdown: headings, lists, `- [ ]` todos,
quotes, code fences, tables, links, **bold** and so on; `--md -` reads stdin.
**Links to other documents** (@mentions, which follow a document when it
moves and show as backlinks) are written `[[path or title]]`, e.g.
`see [[Projects/Plan]]`; a Markdown link to a library file (`[Plan](Projects/Plan.md)`)
becomes one too. `[[…]]` looks in the document's own top folder first (a
new document's: the one it lands in), then in the others; a name only one
other document has is that one, and several are `ambiguous` (the error lists
them by path and id: write the id, `[[id]]`, or the full path).
Reading as Markdown writes mentions back as `[[path]]`, or as `[[id]]` when
the path would find another document from here, so copied sections keep
their links.
**Where the library is.** Every folder the user has open in Delupad on
this computer: its top folders. Paths start with one of them: the
first part is the top folder's name (any case), e.g. `Delupad/Work/Weekly`;
`delu ls` lists the top folders, where each is on disk, and why one is
unavailable. Every path the CLI prints is such a path. A path or title only
one document has works without the top folder; one that several have is
`ambiguous`, listing them by path: pass the full path, or the id from
`ls --json`. Two top folders of one name: the error lists them with their
keys; a key works as the first part instead of the name. New documents,
folders and imports go into the `--in` folder, else the first top folder,
and the output's path says where. Each top folder keeps its own trash and
versions; `mv` into another one moves the files over, mentions still
working. Global options: `--library DIR` (that folder on its own,
paths starting in it, not the app's list) and `--json` (every field, for
parsing).

Kinds of blocks: text, h1…h9, bullet, ordered, todo, code, quote, callout,
divider, image, table, grid, column, file, countdown,
subpages, raw:TAG (kept verbatim).

**Heading auto-numbering.** A heading can number itself (`seq="auto"`; typing
`1. ` on it in the app turns this on). Blocks and outline JSON say so as
`seq_auto: true|false`; `delu set DOC#REF --seq-auto` turns it on and
`--no-seq-auto` turns it off. A heading made by `insert` (`# …`) or
`set --kind h1..h9` starts with it off: set the flag in a second call. A
Markdown page cannot keep heading numbering.

## The app

`delu folders add` / `remove` change the sidebar's list as Add folder / Remove from sidebar
do; a running app follows within a couple of seconds. A folder that is a code
project or holds a great many files fails with `confirm` (the app asks first):
ask the user, then pass `--force`. A disk's top, the home folder or a system
folder is refused (`too_broad`).

`delu open` hands the app a `delu://` link, which only navigates: use it
to show the user what you wrote (`delu open Weekly#Risks` after an insert there).
It changes nothing in the library. `--dry-run` prints the link without
opening it.

## Script API

Write the script to a file and run `delu run script.js`; short ones go in
`delu run -e '…'`, and `delu run -` reads it from stdin.
Top-level `await` and `return` work; a returned value is printed. `help()` and
`help("name")` print this section from inside a script.
Over MCP the server is read-only as started (`delu mcp` without `--allow-changes`): both tools only preview a write — a `delu` write command runs as `--dry-run` and prints what would change, a `delu_run` script previews its changes — and `apply: true` is refused with a sentence naming `--allow-changes`. Only the person can permit writes, by starting the server with `--allow-changes`; even then a call previews until it passes `apply: true`. The tools carry MCP annotations for their mode (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`). It cannot empty the trash in either mode; `lib.call` runs only operations inside the library (no `export`, `import`).

- `lib.ls(folder?, {recursive, kind})` → `[{path, id, title, kind, modified}]` (no folder: the top folders, `{path, top, dir, key, available, documents?, error?, default?}`)
- `lib.find(words, {folder, limit})` → `{total, results: [{path, title, rev, hits: [{ref, kind, text}]}]}`
- `lib.doc(path, {rev})` → `Doc` (throws `not_found` / `ambiguous` / `stale_rev`)
- `lib.create(title, {folder, md, kind})` → `Doc`, written when the script ends
- `lib.mkdir(name, {folder})`
- `lib.check()` → `{documents, issues: [{path, code, message}]}`
- `lib.trash()` → `[{id, title, folder, deleted}]`; `lib.untrash(name)`; `lib.purge(name | "all", {force})`
- `lib.rename(path, title)`, `lib.move(path, folder, {before, after, to})`, `lib.remove(path)`, `lib.pin(path, on = true)`, `lib.duplicate(path, title?)` — documents and folders (`"Work/Projects/"`) alike, applied when the script ends
- `lib.info(path)` → `{path, id, kind, folder, created, modified, words?, chars?, size?, versions?, documents?, disk}`
- `lib.settings({folder, trashDays, historyLimit})` → `{folders: [{folder, trash_days, history_limit}], quick_note_folder}`; `lib.unusedAssets()` → `[{path, size}]`
- `lib.call(op, args)` → any operation, as `delu call`; `load` is the one `lib.doc` uses (a document's path, title, rev… loaded into the script). It used to be called `open`, a name that still works for one more version, with a warning; `delu open` is something else: it shows a document in the app
- `doc.path`, `doc.title`, `doc.kind`, `doc.rev`, `doc.block_count`
- `doc.outline()` → `{headings: [{ref, level, seq_auto, text, chars}], top?, chars, …}`
- `doc.blocks({kind, grep, done, within})` → `[{ref, id, kind, text, depth, level?, seq_auto?, done?, children?}]`
- `doc.block(ref)`, `doc.section(ref)` → block objects
- `doc.markdown(ref?, {section, heading})`, `doc.text(ref?, {section, heading})` → string (whole, uncut; `heading: false` leaves the section's heading out)
- `doc.insert(md, where)` → `[{ref, id}]`; where: `"start"`, `"end"` (default), `{after: ref}`, `{before: ref}`, `{into: ref}` (as last child), `{endOf: heading}` (end of its section)
- `doc.append(md)`, `doc.prepend(md)`
- `doc.replace(ref, md, {section})`, `doc.remove(ref, {section})`, `doc.move(ref, where, {section})`
- `doc.setText(ref, text)` (inline Markdown), `doc.setDone(ref, done = true)`, `doc.setKind(ref, kind)`
- `doc.rename(title)`, `doc.moveTo(folder, {before, after, to: "start"|"end"})`, `doc.trash()`, `doc.duplicate(title?)`, `doc.pin(on = true)` — applied when the script ends
- `doc.style(ref, {align, bg, color, highlight})`; `doc.replaceText(find, with, {regex})` → count; `doc.tidySpacing()` → spaces added
- `doc.info()`; `doc.props({icon, width, reading, outline, infoRow})` → the settings (no argument: just read); `doc.convert("md"|"doc", {force})`
- `doc.links()` → `{out: [{to, broken, text}], back: [{from, title, text}]}` (out: as edited in this script; back: as on disk)
- `doc.history(version?)` → `{versions}` or `{diff}`; `doc.restore(version)`; `doc.saveVersion(label?)`, `doc.labelVersion(v, label)`, `doc.deleteVersions(vs)`, `doc.copyVersion(v, title?)`
- `console.log(...)` / `print(...)`: objects print as JSON

Wherever a ref is taken, a block object or its id works too; wherever a row
is taken, a row object works too. Errors thrown by `lib` carry `code` and
`hint`; catch them to recover inside the script.

The script runs in a sandbox: no files, network or processes, only `lib`
(so no `import`; run `delu import` from the shell). It stops after 60 s
(`--timeout`). A document made with `lib.create` can be read and
edited in the same script; it is written when the script ends (so it cannot
be mentioned with `[[…]]` until the next run). Renames, moves and trashing also take effect when the script
ends, so later reads in the same script see the old paths.

### Examples

Collect the open todos of every meeting note into one page:

```js
const notes = lib.ls("Meetings", { recursive: true }).filter(e => e.kind === "doc" || e.kind === "md");
let md = "";
for (const e of notes) {
  const open = lib.doc(e.path).blocks({ kind: "todo", done: false });
  if (open.length) md += `## ${e.title}\n` + open.map(t => `- [ ] ${t.text}`).join("\n") + "\n\n";
}
return lib.create("Todo summary", { md }).path;
```

Split a long document into one page per second-level section (the heading
becomes the title, so it is left out of the body); link them from the
original in a second run, once they exist:

```js
const doc = lib.doc("Plan");
lib.mkdir("Plan split");
for (const h of doc.outline().headings.filter(h => h.level === 2)) {
  lib.create(h.text, { folder: "Plan split", md: doc.markdown(h.ref, { section: true, heading: false }) });
}
```

```sh
delu insert Plan --end --md $'## Split documents\n- [[Plan split/Background]]\n- [[Plan split/Goals]]'
```

Check off every todo that mentions a shipped feature, then show what is left:

```js
const doc = lib.doc("Launch");
for (const t of doc.blocks({ kind: "todo", done: false, grep: "export" })) doc.setDone(t);
return doc.blocks({ kind: "todo", done: false }).map(t => t.text);
```

## Working well

- Look before you edit: `outline` for structure, `read DOC#REF --section` for a part.
- Long documents: `outline` first, then read only the sections you need.
- Use `--dry-run` on a large change and read the diff before writing it.
- Made a mistake? `delu history DOC` and `delu restore DOC 1` undo your last save.
- Consecutive list items read as one list. To add a separate list after
  another (at the end of a document, say), start it with a heading or a line of text.
- In a script, print a small result (counts, paths, refs), not whole documents.
- Exit status: 0 ok, 2 usage, 3 not found / stale or bad ref, 4 stale rev or changed on disk, 1 other.
  Errors print `error[code]: message` and a `hint:` line with what to do next.
- If the app saved the document while you worked, your write fails with
  `stale_rev`, `stale_ref` or `conflict`; read again and redo it.
