//! `delu help` and `delu help COMMAND`: the overview, and each command
//! with its options and an example, so an agent need not read the whole
//! guide (`delu guide`) to call one.

use crate::fail::{R, fail};

pub const HELP: &str = "delu — A writing app where Delu reads your drafts and asks questions, but never writes a word.
  The Delupad library from the command line: read, search, edit and script it.

  delu ls [FOLDER] [-r] [--kind doc|md|folder] [--sort path|place|modified|created|title]
  delu find WORDS… [--in FOLDER] [--limit N]
  delu outline DOC                      headings with refs and sizes
  delu read DOC[#REF] [--section] [--as md|text|xml|json] [--max-chars N]
  delu blocks DOC[#REF] [--kind K] [--grep TEXT] [--done|--undone]
  delu links DOC                        mentions out of and into DOC
  delu path DOC|FOLDER [--relative]     where it is on disk (what Copy path copies in Delupad)
  delu check                            broken links, unreadable files, unused assets

  delu new TITLE [--in FOLDER | --child-of DOC] [--md TEXT|-] [--kind md|doc] [--open]
  delu mkdir NAME [--in FOLDER]
  delu insert DOC [--after|--before|--into|--end-of REF | --start | --end] --md TEXT|-
  delu replace DOC#REF [--section] --md TEXT|-
  delu delete DOC#REF [--section]
  delu move DOC#REF --after|--before|--into REF [--section]
  delu set DOC#REF [--text TEXT] [--done|--undone] [--kind K] [--seq-auto|--no-seq-auto] [--align A] [--bg C] [--color C] [--highlight C]
  delu replace-text DOC FIND WITH [--regex]   Find and replace › Replace all
  delu tidy-spacing DOC                 Tidy spacing
  delu rename ITEM TITLE | delu rm ITEM…   ITEM: a document, or a folder (FOLDER/)
  delu mv ITEM… FOLDER | delu mv ITEM --before|--after ITEM | --start | --end [--in FOLDER]
  delu duplicate ITEM [TITLE]           a copy beside it (\"TITLE copy\")
  delu pin|unpin ITEM…                  the sidebar's Pinned list
  delu info ITEM                        Info: where, times, word count, size
  delu props DOC [--icon E] [--width W] [--reading on|off] …
  delu convert DOC --to md|doc [--force]   Convert to Markdown / Convert to Delupad note
  delu export DOC --to FILE.md [--all] [--force]   Download as

  delu history DOC [VERSION]            saved versions, or what changed since one
  delu history save|label|delete|copy DOC …   Version history's buttons
  delu restore DOC VERSION              put a document back as it was
  delu trash [purge NAME…|empty] | delu untrash NAME…   the trash
  delu import PATH… [--in FOLDER]       files, a folder of notes
  delu settings [--trash-days N] [--history-limit N]   a top-level folder's settings
  delu assets [clean [NAME…]]           pictures and files no document uses

  delu folders [add PATH | remove NAME | rename NAME NEW | order NAME…]   the sidebar's top-level folders
  delu open DOC[#REF] | --folder F | --trash   show it in Delupad, at that block

  delu run [FILE|-] [-e CODE]           a JavaScript script, as one transaction
  delu call OP [JSON]                   any operation by name (what run's lib calls)
  delu batch [JSON|-]                   several operations as one commit
  delu mcp                              serve these as MCP tools on stdio
  delu guide                            the full guide for agents (script API included)
  delu guide import [--in FOLDER]       the welcome notes as a new folder
  delu help COMMAND                     one command in detail

Writes take --dry-run (show the diff, write nothing) and --expect-rev REV.
Paths start with a top-level folder: the first part is one of the folders Delupad
has open on this computer (`delu ls` lists them), e.g. notes/Work/Weekly.
DOC is such a path (extension optional), a path or title only one document
has, or an id. REF is what outline/blocks print (#3~k7f2: position and
fingerprint), a position (#2.1) or a heading's text. New things go to the
--in folder, else the first folder. Global: --library DIR (that folder on its
own, paths starting in it), --json (or --format json): output and errors as
JSON. Exit codes: 0 done; 2 usage, bad_args; 3 not_found, ambiguous, stale_ref;
4 stale_rev, conflict; 1 the rest (io, confirm, exists, bad_kind…).

delu ships inside Delupad. On macOS, open Settings › General › Command line and
press Copy install command, then paste it in Terminal: it links the tool as
/usr/local/bin/delu and asks for your password. On Linux it is bin/delu in the
.tar.gz, and the AppImage runs it when called through a link named delu
(or as delu-pad.AppImage --cli). There is no Windows build yet. The agent
skill is in the source tree (apps/delu-pad/skills/delu-pad).";

/// (names, usage and notes).
const COMMANDS: &[(&[&str], &str)] = &[
    (&["ls"], "delu ls [FOLDER] [-r] [--kind doc|md|folder] [--sort path|place|modified|created|title]

Lists a folder; with none, the top-level folders: those Delupad has open, where each
is on disk and whether it opens (two of one name: use its key, which --json
shows, as the first part of a path). -r goes into subfolders. Each line:
path, [kind], last modified. --sort place: the sidebar's order (as dragged);
modified and created: newest first; the default is by path.

  delu ls Work -r --kind doc"),
    (&["find", "search"], "delu find WORDS… [--in FOLDER] [--limit N]

Documents holding every word (any case) in their title or text, best first,
each with up to 5 matching blocks and their refs. Default limit 20.

  delu find quarterly budget --in Work"),
    (&["outline"], "delu outline DOC

The document's rev, size and headings, each with its ref, level, seq_auto
(whether it numbers itself) and section size; a document without headings
lists its top-level blocks instead. Read this before reading or editing a
long document.

  delu outline Weekly"),
    (&["read", "cat"], "delu read DOC[#REF] [--section|--no-heading] [--as md|text|xml|json] [--max-chars N]

The document (or the block REF; --section: the heading and its section;
--no-heading: the section without its heading) as
Markdown, plain text, DocxXML or JSON blocks. Prints at most 40000
characters unless --max-chars says otherwise (0: everything).

  delu read Weekly#'Progress' --section"),
    (&["blocks"], "delu blocks DOC[#REF] [--kind K] [--grep TEXT] [--done|--undone]

Blocks with ref, kind and text, filtered: --kind text|h1…h9|heading|bullet|
ordered|todo|code|quote|callout|table|image…, --grep (any
case), --done / --undone for todos. With #REF, only that block and its children.
A heading also carries level and seq_auto (whether it numbers itself).

  delu blocks Launch --kind todo --undone"),
    (&["links"], "delu links DOC

@mentions of other documents in DOC (broken ones marked) and the documents
that mention DOC."),
    (&["path"], "delu path DOC|FOLDER [--relative]

Where a document or folder is on disk: the file itself (.md; .xml for an older
Delupad page; a folder with its own document: that document's file), or the folder. --relative: its path from its top-level folder. What Delupad's
Copy path and Copy relative path copy, and every command takes either back as DOC.

  delu path Weekly
  delu read '/Users/me/Documents/Delupad/notes/Work/Weekly.md'"),
    (&["check"], "delu check

The whole library: files that do not parse, mentions of documents that are
gone, empty documents, pictures and files no document uses."),
    (&["new"], "delu new TITLE [--in FOLDER | --child-of DOC] [--md TEXT|-] [--kind md|doc] [--open]

--open shows it in Delupad once written, as New there does (`delu open`).
--child-of: New subpage, a page under DOC, which becomes a folder holding it,
with DOC as the folder's own document. Only an older Delupad page (.xml) takes
subpages; a Markdown note does not.

A new note is a Markdown file (.md), its body from Markdown. --kind doc makes
an older Delupad page (.xml) instead, which the app still opens but no longer
makes; a subpage of one is one too.

  delu new Minutes --in Meetings --md '# Agenda\\n- [ ] Budget'"),
    (&["mkdir"], "delu mkdir NAME [--in FOLDER]"),
    (&["insert", "add"], "delu insert DOC [--after|--before|--into|--end-of REF | --start | --end] --md TEXT|-

New blocks from Markdown; at the end by default. DOC#REF alone means
--after REF. --into puts them inside REF (a list item, quote, callout,
column) after its last child; --end-of at the end of heading REF's section.
A document that is one empty line is replaced. [[path or title]] mentions
another document: in its own top-level folder first, then in the others (several
there: ambiguous; write [[id]]).

  delu insert Weekly --after '#3~k7f2' --md '- [ ] Add tests'
  delu insert Plan --end-of Risks --md '- Licences need review, see [[Legal/Checklist]]'"),
    (&["replace"], "delu replace DOC#REF [--section] --md TEXT|-

The block (--section: the heading and its section) replaced by the Markdown."),
    (&["delete"], "delu delete DOC#REF [--section]"),
    (&["move"], "delu move DOC#REF --after|--before|--into|--end-of REF | --start | --end [--section]

  delu move Plan#'Risks' --section --after '#2~m4qa'"),
    (&["set"], "delu set DOC#REF [--text TEXT] [--done|--undone] [--kind text|h1…h9|bullet|ordered|todo|quote|code]
      [--seq-auto|--no-seq-auto] [--align left|center|right] [--bg COLOR] [--color COLOR] [--highlight COLOR]

Changes one block in place: its text (inline Markdown), a todo's state, its
kind, or that a heading numbers itself (--seq-auto, as typing \"1. \" on it
does in the app; --no-seq-auto turns it off; only headings take it); and as
the block menu's Align and Color do, its alignment, its fill (--bg: light-gray …
light-purple, medium-gray, gray, red, orange, yellow, green, blue, purple),
its text's color (--color: gray red orange yellow green blue purple) and
highlight (--highlight, the --bg colors). none clears one. A Markdown page
keeps no numbering, colors or alignment (bad_kind).

  delu set Launch#'#7~p2ka' --done
  delu set Weekly#'Progress' --seq-auto
  delu set Weekly#Risks --bg light-red --color red"),
    (&["replace-text", "substitute"], "delu replace-text DOC FIND WITH [--regex]

Find and replace › Replace all: every hit of FIND in the title and text (any case, as the
find box), replaced, as one change; inline objects are left alone. --regex:
FIND is a regular expression and WITH may use $1, ${name}.

  delu replace-text Weekly v1.2 v1.3
  delu replace-text Weekly 'week (\\d+)' 'W$1' --regex"),
    (&["tidy-spacing", "spacing"], "delu tidy-spacing DOC

Tidy spacing: a space between Chinese and Latin letters or digits, everywhere
in the document (title, tables, folded text; not code), as the app's menu does."),
    (&["rename"], "delu rename ITEM TITLE

A document or a folder (FOLDER/: a trailing slash says it is the folder). The
file follows the title. Mentions in other documents keep working. A top-level
folder is renamed with `delu folders rename`."),
    (&["mv"], "delu mv ITEM… FOLDER
delu mv ITEM --before ITEM | --after ITEM | --start | --end [--in FOLDER]

Into FOLDER (a full path; a top-level folder's name alone: its top), as a
drag in the sidebar: documents and folders (FOLDER/), several at once in one
commit. Into another top-level folder the files go over and mentions of them
keep working. With a place, ITEM goes among its siblings in the sidebar's
order (`ls --sort place`): before or after one, first, last; --in moves it
there first.

  delu mv Work/Weekly Work/Old Work/Drafts/ Archive
  delu mv Work/Weekly --before Work/Monthly"),
    (&["rm"], "delu rm ITEM…

To the trash (a folder with what it holds), kept there as long as `delu
settings` says (30 days unless changed); `delu untrash` brings it back."),
    (&["history"], "delu history DOC [VERSION]
delu history save DOC [--label NAME]
delu history label DOC VERSION [NAME]
delu history delete DOC VERSION…
delu history copy DOC VERSION [TITLE]

The versions kept of DOC, newest first (each save keeps the text it
replaced). With VERSION (its name, or 1 for the newest, 2 …): what changed
from it to now. The rest are Version history's buttons: save (Save version, named
or not), label (Rename; no NAME clears it), delete, copy (Save as copy: a new
document from that version, \"<title>（<name or time>）\" by default)."),
    (&["restore"], "delu restore DOC VERSION

DOC put back as it was at VERSION. What it has now is kept as a version
first, so a restore can itself be undone."),
    (&["trash"], "delu trash [--in FOLDER]
delu trash purge NAME… --force  |  delu trash empty --force

What is in the trash (kept 30 days unless `delu settings` says otherwise),
with ids for `delu untrash`. Each top-level folder has its own; untrash puts
a document back where it was. purge (Delete forever) and empty (Empty trash) delete
for good: they need --force (else error confirm), or --dry-run to see what
would go."),
    (&["untrash"], "delu untrash NAME…

Brings the documents and folders called NAME (or with that id) back from the trash, to where they were."),
    (&["import"], "delu import PATH… [--in FOLDER]

Copies into the library, the originals left alone: a file — Markdown (.md,
.txt: text kept as written; pictures beside it are copied in), DocxXML (.xml); a folder of notes (Obsidian, Typora, any
Markdown) as a folder, its sub-folders, front matter and file times kept,
![[embeds]] found as Obsidian finds them, hidden folders and node_modules
skipped."),
    (&["settings"], "delu settings [--in FOLDER] [--trash-days N] [--history-limit N]

Settings › Library for each top-level folder (or the one --in names): how many days
the trash keeps things (1–30), how many versions each document keeps (1–30).
Also shows where quick notes go (the app's preference; set it in the app)."),
    (&["assets"], "delu assets | delu assets clean [NAME…]

Clean up unused pictures and files: the files in .assets no document uses, with sizes;
clean moves them (or the ones named) out, as the app does."),
    (&["info"], "delu info ITEM

Info: path, id, kind, top-level folder, created and modified, pinned, the
file on disk; for a document word and character counts (as the app counts), bytes, versions
kept and rev; for a folder how many documents and folders it holds."),
    (&["props"], "delu props DOC [--icon EMOJI|none]
      [--width standard|wide|full] [--reading on|off] [--outline on|off]
      [--info-row off|created,modified]

A document's own settings, shown, or set: document icon, page width, reading mode, the pinned outline, the
info row under the title. Only an older Delupad page (.xml) keeps an icon.

  delu props Weekly --icon 📝 --width wide"),
    (&["convert"], "delu convert DOC --to md|doc [--force]

Convert to Markdown / Convert to Delupad note: the file changes format (its text before is
kept as a version). What the other format cannot hold (colors, columns,
icon and cover…; front matter the other way) is listed in error confirm;
--force goes ahead."),
    (&["export"], "delu export DOC --to FILE.md [--all] [--force]

Download as › Markdown: text only, or with --all everything (pictures and files in FILE.assets/ beside it). An existing file needs --force. PDF and printing need the app."),
    (&["batch"], "delu batch [JSON|-]

A JSON list of operations, [{\"op\": NAME, \"args\": {…}}, …] (the names
`delu call` takes), from the argument or stdin, run in order as one
commit: if one fails, nothing is written. The output has each one's result
under results, and what was written under changes.

  echo '[{\"op\":\"mkdir\",\"args\":{\"name\":\"Archive\"}},{\"op\":\"mv\",\"args\":{\"doc\":\"Weekly\",\"folder\":\"Archive\"}}]' | delu batch"),
    (&["run"], "delu run [FILE|-] [-e CODE] [--timeout SECS] [--dry-run]

A JavaScript script against `lib` (see `delu guide`, \"Script API\"). The
whole script is one transaction: if it throws or times out (60 s), nothing
is written. Top-level await and return work; a returned value is printed.

  delu run -e 'return lib.find(\"budget\").results.map(r => r.path)'"),
    (&["call"], "delu call OP [JSON|-]

Any operation by its name with JSON arguments, as `lib.call` in a script.
Operations: ls find load outline read blocks links check history trash_list
info props settings assets (reading; props and settings also write);
insert replace remove move set create mkdir rename mv trash pin unpin
duplicate restore untrash import convert replace_text tidy_spacing
trash_purge version_save version_label version_delete version_copy
assets_clean; export
(shell only). Arguments are the commands' options by name, the
document as \"doc\" and a block as \"at\". `load` is what lib.doc does:
a document's path, title and rev loaded into the script (not shown in the
app; that is `delu open`).

  delu call blocks '{\"doc\": \"Weekly\", \"kind\": \"todo\", \"done\": false}'"),
    (&["mcp"], "delu mcp [--library DIR] [--allow-changes]

An MCP server on stdin/stdout with two tools: `delu` (a command line) and
`delu_run` (a script). For agents that speak MCP but have no shell. E.g. in
an MCP client's settings: {\"command\": \"delu\", \"args\": [\"mcp\"]}

The server is read-only as started: calls only preview changes, and
`apply: true` is refused. Only the person can permit writes, by restarting
the server with --allow-changes; even then each call previews unless it
passes apply: true. The tools carry MCP annotations for the mode they were
started in (readOnlyHint, destructiveHint, idempotentHint, openWorldHint).

Agents are confined to the library: an allowlist of commands (list, read,
search, create and edit notes) and options. Not available: export, import,
folders, open, run FILE, call, batch, settings, --library, --cover FILE,
--csv FILE, --to FILE, emptying the trash (refused even with
--allow-changes). Paths must be inside the library
(no .., ~, symbolic links, or absolute paths elsewhere). --library DIR on
`delu mcp` itself picks the library the server works on."),
    (&["folders"], "delu folders [ls] | delu folders add PATH [--force] | delu folders remove NAME|PATH|KEY
delu folders rename NAME|PATH|KEY NEW | delu folders order NAME|KEY…

The top-level folders Delupad's sidebar lists on this computer (Home), as
Add folder / Remove from sidebar in the app keep them: each line is name, path on disk,
key, and `default` for the one new things go to. `add` opens a folder where it
is (nothing is copied; a hidden .delu/library folder is made in it); it must exist,
not be open already, not be inside one that is open, not hold one, and not be
a disk's top, the home folder or a system folder. A code project or a folder
with a great many files asks first, as the app does: --force adds it anyway.
`remove` takes it off the sidebar; its files stay as they are. `rename`
renames the folder on disk (Rename); `order` puts the ones named first, in
that order, as a drag in the sidebar. A running
Delupad shows the change within a few seconds. --dry-run checks, writes nothing.

  delu folders add ~/Documents/Delupad/notes
  delu folders remove notes"),
    (&["open"], "delu open DOC[#REF] [--dry-run] | delu open --folder FOLDER | delu open --trash

Shows the document in Delupad, scrolled to the block REF names and with that
block selected (REF as `delu read` takes it: #3~k7f2, #2.1 or a heading's
text), a folder's page (a top-level folder's name opens its own), or the
trash (after `delu rm`, say). `delu new … --open` opens what it made. Delupad
is launched if it isn't running. It goes through a delu:// link, which only
navigates: it prints the link; --dry-run prints it without opening it. The
link goes to the installed Delupad (a development preview does not take them). With
--library DIR, that folder must be open in Delupad (`delu folders add`).

  delu open Work/Weekly#Risks
  delu open --folder Work/Projects"),
    (&["duplicate", "cp"], "delu duplicate ITEM [TITLE]

Duplicate: a copy of the document (a folder's own document too) or
the folder (FOLDER/, with all it holds) beside it, titled TITLE or \"<title> copy\" as the app names it. Links inside the
copy still point where they pointed.

  delu duplicate Work/Weekly \"Weekly template\""),
    (&["pin", "unpin"], "delu pin ITEM… | delu unpin ITEM…

Pin / Unpin: the document or folder shows in the sidebar's Pinned
list (`ls --json` says `pinned`). The file itself is not touched.

  delu pin Work/Weekly"),
    (&["guide", "skill"], "delu guide
delu guide import [--in FOLDER]

The full guide for agents: addressing, every command, the script API,
examples. It matches this delu; the agent skill (apps/delu-pad/skills/delu-pad) carries the same guide as its reference.

`guide import` is Settings › About › Import the welcome notes: the short Markdown welcome
notes that come with this version, as a new folder at the top of a top-level folder:
\"Delupad Welcome\", numbered when the name is taken. Nothing there is overwritten.
--in picks the top-level folder (default: the one Delupad first put the notes in,
else the first).

  delu guide import --in \"notes\""),
];

pub fn of(cmd: Option<&str>) -> R<String> {
    let Some(c) = cmd else {
        return Ok(format!("{HELP}\n"));
    };
    COMMANDS
        .iter()
        .find(|(names, _)| names.contains(&c))
        .map(|(_, t)| format!("{t}\n"))
        .ok_or_else(|| fail("usage", format!("no command {c:?}")).hint("`delu help` lists them"))
}
