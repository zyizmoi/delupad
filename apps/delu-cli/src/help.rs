//! `delu help` and `delu help COMMAND`: the overview, and each command
//! with its options and an example, so an agent need not read the whole
//! guide (`delu guide`) to call one.

use crate::fail::{R, fail};

pub const HELP: &str = "delu — A writing app with an AI that questions your drafts but never writes a word.
  The Delu Pad library from the command line: read, search, edit and script it.

  delu ls [FOLDER] [-r] [--kind doc|md|board|table|folder] [--sort path|place|modified|created|title]
  delu find WORDS… [--in FOLDER] [--limit N]
  delu outline DOC                      headings with refs and sizes
  delu read DOC[#REF] [--section] [--as md|text|xml|json] [--max-chars N]
  delu blocks DOC[#REF] [--kind K] [--grep TEXT] [--done|--undone]
  delu links DOC                        mentions out of and into DOC
  delu path DOC|FOLDER [--relative]     where it is on disk (Delu Pad's 复制路径)
  delu check                            broken links, unreadable files, unused assets

  delu new TITLE [--in FOLDER | --child-of DOC] [--md TEXT|-] [--kind doc|md|board|table] [--open]
  delu mkdir NAME [--in FOLDER]
  delu insert DOC [--after|--before|--into|--end-of REF | --start | --end] --md TEXT|-
  delu replace DOC#REF [--section] --md TEXT|-
  delu delete DOC#REF [--section]
  delu move DOC#REF --after|--before|--into REF [--section]
  delu set DOC#REF [--text TEXT] [--done|--undone] [--kind K] [--seq-auto|--no-seq-auto] [--align A] [--bg C] [--color C] [--highlight C]
  delu replace-text DOC FIND WITH [--regex]   查找和替换 › 全部替换
  delu tidy-spacing DOC                 整理本文空格
  delu rename ITEM TITLE | delu rm ITEM…   ITEM: a document, or a folder (FOLDER/)
  delu mv ITEM… FOLDER | delu mv ITEM --before|--after ITEM | --start | --end [--in FOLDER]
  delu duplicate ITEM [TITLE]           a copy beside it (\"TITLE 副本\")
  delu pin|unpin ITEM…                  the sidebar's 置顶 list
  delu info ITEM                        文档信息: where, times, 字数, size
  delu props DOC [--icon E] [--cover FILE] [--width W] [--reading on|off] [--refs on|off] …
  delu convert DOC --to md|doc [--force]   转换为 Markdown / Delu Pad 文档
  delu export DOC --to FILE.md|FILE.svg [--all] [--force]   下载为

  delu table DOC[#REF] [--view V] [--where 'F OP V']…   a 数据库's rows, filtered
  delu table add|update|delete|import …  rows;  table field|view|new|rename|remove … its shape
  delu board DOC[#REF]                  a 画板's elements; board add|rm|set|align|group|… 
  delu history DOC [VERSION]            saved versions, or what changed since one
  delu history save|label|delete|copy DOC …   版本历史's buttons
  delu restore DOC VERSION              put a document back as it was
  delu trash [purge NAME…|empty] | delu untrash NAME…   the trash
  delu import PATH… [--in FOLDER]       files, a folder of notes, 思源笔记
  delu settings [--trash-days N] [--history-limit N]   a top-level folder's settings
  delu assets [clean [NAME…]]           pictures and files no document uses

  delu folders [add PATH | remove NAME | rename NAME NEW | order NAME…]   the sidebar's top-level folders
  delu open DOC[#REF] | --folder F | --trash   show it in Delu Pad, at that block

  delu run [FILE|-] [-e CODE]           a JavaScript script, as one transaction
  delu call OP [JSON]                   any operation by name (what run's lib calls)
  delu batch [JSON|-]                   several operations as one commit
  delu mcp                              serve these as MCP tools on stdio
  delu guide                            the full guide for agents (script API included)
  delu guide import [--in FOLDER] [--lang zh|en]   the 开始指南 as a new folder
  delu help COMMAND                     one command in detail

Writes take --dry-run (show the diff, write nothing) and --expect-rev REV.
Paths start with a top-level folder: the first part is one of the folders Delu Pad
has open on this computer (`delu ls` lists them), e.g. Delu Notes/工作/周报.
DOC is such a path (extension optional), a path or title only one document
has, or an id. REF is what outline/blocks print (#3~k7f2: position and
fingerprint), a position (#2.1) or a heading's text. New things go to the
--in folder, else the first folder. Global: --library DIR (that folder on its
own, paths starting in it), --json (or --format json): output and errors as
JSON. Exit codes: 0 done; 2 usage, bad_args; 3 not_found, ambiguous, stale_ref;
4 stale_rev, conflict; 1 the rest (io, confirm, exists, bad_kind…).

delu ships inside Delu Pad. On macOS, Settings › 连接
Agent › 安装命令行工具 links it into ~/.local/bin (or link
/Applications/Delu Pad.app/Contents/MacOS/delu there yourself); Homebrew's
cask and the Windows installer put it on the PATH; on Linux it is bin/delu
in the .tar.gz, and the AppImage runs it when called as delu. The agent
skill ships in the source tree (apps/delu-pad/skills/delu-pad).";

/// (names, usage and notes).
const COMMANDS: &[(&[&str], &str)] = &[
    (&["ls"], "delu ls [FOLDER] [-r] [--kind doc|md|board|table|folder] [--sort path|place|modified|created|title]

Lists a folder; with none, the top-level folders: those Delu Pad has open, where each
is on disk and whether it opens (two of one name: use its key, which --json
shows, as the first part of a path). -r goes into subfolders. Each line:
path, [kind], last modified. --sort place: the sidebar's order (as dragged);
modified and created: newest first; the default is by path.

  delu ls 工作 -r --kind doc"),
    (&["find", "search"], "delu find WORDS… [--in FOLDER] [--limit N]

Documents holding every word (any case) in their title or text, best first,
each with up to 5 matching blocks and their refs. Default limit 20.

  delu find 季度 预算 --in 工作"),
    (&["outline"], "delu outline DOC

The document's rev, size and headings, each with its ref, level, seq_auto
(whether it numbers itself) and section size; a document without headings
lists its top-level blocks instead. Read this before reading or editing a
long document.

  delu outline 周报"),
    (&["read", "cat"], "delu read DOC[#REF] [--section|--no-heading] [--as md|text|xml|json] [--max-chars N]

The document (or the block REF; --section: the heading and its section;
--no-heading: the section without its heading) as
Markdown, plain text, DocxXML or JSON blocks. Prints at most 40000
characters unless --max-chars says otherwise (0: everything).

  delu read 周报#'本周进展' --section"),
    (&["blocks"], "delu blocks DOC[#REF] [--kind K] [--grep TEXT] [--done|--undone]

Blocks with ref, kind and text, filtered: --kind text|h1…h9|heading|bullet|
ordered|todo|code|quote|callout|table|image|board|datatable…, --grep (any
case), --done / --undone for todos. With #REF, only that block and its children.
A heading also carries level and seq_auto (whether it numbers itself).

  delu blocks 发布计划 --kind todo --undone"),
    (&["links"], "delu links DOC

@mentions of other documents in DOC (broken ones marked) and the documents
that mention DOC."),
    (&["path"], "delu path DOC|FOLDER [--relative]

Where a document or folder is on disk: the file itself (.xml, .md, a 画板's
.excalidraw, a 数据库's .sqlite; a folder with a 正文: that document's file), or the
folder. --relative: its path from its top-level folder. What Delu Pad's
复制路径 and 复制相对路径 copy, and every command takes either back as DOC.

  delu path 周报
  delu read '/Users/me/Documents/Delu Notes/工作/周报.xml'"),
    (&["check"], "delu check

The whole library: files that do not parse, mentions of documents that are
gone, empty documents, pictures and files no document uses."),
    (&["new"], "delu new TITLE [--in FOLDER | --child-of DOC] [--md TEXT|-] [--kind doc|md|board|table] [--fields A,B,… | --csv TEXT|-] [--open]

--open shows it in Delu Pad once written, as 新建 there does (`delu open`).
--child-of: 新建子文档, a page under DOC (a Delu Pad document), which becomes a
folder holding it, with DOC as the folder's 正文.

A new document (DocxXML; --kind md or --markdown for a .md file), its body
from Markdown; an empty board; or a 数据库 with the columns --fields names,
or from CSV text whose first row names them (types guessed from the values).

  delu new 会议纪要 --in 会议 --md '# 议题\\n- [ ] 预算'
  delu new 书单 --kind table --fields 书名,作者,状态
  delu new 架构图 --kind board"),
    (&["mkdir"], "delu mkdir NAME [--in FOLDER]"),
    (&["insert", "add"], "delu insert DOC [--after|--before|--into|--end-of REF | --start | --end] --md TEXT|-

New blocks from Markdown; at the end by default. DOC#REF alone means
--after REF. --into puts them inside REF (a list item, quote, callout,
column) after its last child; --end-of at the end of heading REF's section.
A document that is one empty line is replaced. [[path or title]] mentions
another document: in its own top-level folder first, then in the others (several
there: ambiguous; write [[id]]).

  delu insert 周报 --after '#3~k7f2' --md '- [ ] 补测试'
  delu insert 方案 --end-of 风险 --md '- 许可证需要审核，见 [[法务/清单]]'"),
    (&["replace"], "delu replace DOC#REF [--section] --md TEXT|-

The block (--section: the heading and its section) replaced by the Markdown."),
    (&["delete"], "delu delete DOC#REF [--section]"),
    (&["move"], "delu move DOC#REF --after|--before|--into|--end-of REF | --start | --end [--section]

  delu move 方案#'风险' --section --after '#2~m4qa'"),
    (&["set"], "delu set DOC#REF [--text TEXT] [--done|--undone] [--kind text|h1…h9|bullet|ordered|todo|quote|code]
      [--seq-auto|--no-seq-auto] [--align left|center|right] [--bg COLOR] [--color COLOR] [--highlight COLOR]

Changes one block in place: its text (inline Markdown), a todo's state, its
kind, or that a heading numbers itself (--seq-auto, as typing \"1. \" on it
does in the app; --no-seq-auto turns it off; only headings take it); and as
the block menu's 对齐 and 颜色 do, its alignment, its fill (--bg: light-gray …
light-purple, medium-gray, gray, red, orange, yellow, green, blue, purple),
its text's color (--color: gray red orange yellow green blue purple) and
highlight (--highlight, the --bg colors). none clears one. A Markdown page
keeps no numbering, colors or alignment (bad_kind).

  delu set 发布计划#'#7~p2ka' --done
  delu set 周报#'本周进展' --seq-auto
  delu set 周报#风险 --bg light-red --color red"),
    (&["replace-text", "substitute"], "delu replace-text DOC FIND WITH [--regex]

查找和替换 › 全部替换: every hit of FIND in the title and text (any case, as the
find box), replaced, as one change; inline objects are left alone. --regex:
FIND is a regular expression and WITH may use $1, ${name}.

  delu replace-text 周报 v1.2 v1.3
  delu replace-text 周报 '(\\d+)月' '$1 月' --regex"),
    (&["tidy-spacing", "spacing"], "delu tidy-spacing DOC

整理本文空格: a space between Chinese and Latin letters or digits, everywhere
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

  delu mv 工作/周报 工作/旧 工作/草稿/ 归档
  delu mv 工作/周报 --before 工作/月报"),
    (&["rm"], "delu rm ITEM…

To the trash (a folder with what it holds), kept there as long as `delu
settings` says (30 days unless changed); `delu untrash` brings it back."),
    (&["table"], "delu table DOC[#REF] [--table T] [--view V] [--where 'FIELD OP VALUE']… [--any]
      [--sort FIELD[:desc]]… [--group FIELD]… [--fields A,B] [--limit N] [--offset N]
      [--stats [sum,average…]] [--as json|csv|md]
delu table add DOC[#REF] --set Field=Value … | --rows JSON|-
delu table update DOC[#REF] ROW --set Field=Value … | --rows JSON|-
delu table update DOC --where COND… --set Field=Value …
delu table delete DOC[#REF] ROW… | --where COND…
delu table duplicate DOC[#REF] ROW… | --where COND…     each copy right below its row
delu table move DOC[#REF] ROW… --before ROW | --after ROW | --to N|start|end
delu table import DOC (--csv FILE|- | --rows JSON|-) [--create-fields]
delu table field add DOC NAME --type T [--options A,B] [--formula EXPR] [--link TABLE [--two-way] [--single]]
      [--lookup LINKFIELD.FIELD [--rollup R]] [--format F] [--after FIELD]
delu table field change DOC NAME [--name NEW] [--type T] [--options A,B] [--add-option X] [--remove-option X]
      [--rename-option OLD=NEW] [--formula EXPR] [--link TABLE] [--lookup L.F] [--format F]
delu table field rename DOC NAME NEW  |  delu table field delete DOC NAME…
delu table field duplicate DOC NAME   复制字段: \"NAME 副本\" after it, its cells copied
delu table view DOC                   the views and their settings
delu table view add DOC NAME [--kind grid|kanban|calendar|gantt|form]
delu table view set DOC NAME [--where COND]… [--any] [--sort F[:desc]]… [--group F]… [--hide A,B]
      [--show A,B] [--order A,B…] [--stack F] [--date F] [--end F] [--stats F=sum,…] [--clear filter|sort|group|stats|hidden]
delu table view rename DOC NAME NEW  |  delu table view delete DOC NAME
delu table new DOC NAME [--fields A,B | --csv FILE|-]   another table in the file
delu table rename DOC NAME NEW  |  delu table remove DOC NAME [--force]

A 数据库 file, or the 数据库 block REF in a document; --table picks one of
its tables (the first by default). Rows have ids that last (r12).

Reading: every row in the table's order, or with --view a view's 筛选, 排序,
分组 and hidden fields; --where / --sort / --group add to the view (their
sorts and groups come first). OP: = != ~ (contains) !~ > >= < <= empty
notempty before after, or 等于 不等于 包含 不包含 为空 不为空 早于 晚于; only those
the field's type takes (the error lists them). Conditions hold together;
--any: any of the given ones. A date compares with a day (2026-11-26) or one
relative to today: today, yesterday, tomorrow, this_week, last_week,
next_week, this_month, last_month, next_month, past_7, next_7, past_30,
next_30 (今天, 本周, 过去 7 天内 …). Grouped output comes in sections (JSON:
groups with field, value, count, rows). --stats gives each column's 统计
(numbers sum/average/min/max, dates earliest/latest, checkboxes
checked/unchecked, the rest filled/unique, or the view's own), or the ones
named. --as csv|md prints the shown rows and fields as CSV or a Markdown
table. The output lists the file's tables and views, and each field's type,
options, formula, link or lookup.

Writing: values are text as the app shows them, written as if pasted:
numbers, dates, checkboxes (true/false), select options (new ones are
added), several joined with commas; a link (关联) takes the other table's
rows by their first field's text, or by id (r12). Computed fields
(formula, lookup, auto_number, created/modified time) cannot be written.
--rows takes [{\"Field\": value}]; for update each needs \"_id\". import
adds rows by column name: a column no field has is an error unless
--create-fields (its type guessed from the values).

Fields: types by key or the app's name (single_select or 单选, link or 关联…):
text single_select multi_select person date attachment number checkbox url
formula lookup auto_number phone email location barcode progress currency
rating link created_time modified_time. A formula is checked before it is
saved (bad_formula, with where). A type change converts the cells and says
how many could not be. --format: plain, thousands, percent, a digit
(decimals), currency=$, stars=N, prefix=X, time, a date format (dash, cn…).
The first field cannot be deleted; the last view and the last table cannot
be removed; a table other tables link to needs --force (those links turn to
text). The subcommand words come first: a document called view, new, field…
is named by its file name (view.sqlite) or path.

  delu table 书单 --view 在读 --where '评分 >= 9' --sort 评分:desc
  delu table 书单 --where '读完 = this_month' --stats --as md
  delu table update 书单 --where '状态 = 想读' --set 状态=在读
  delu table field add 书单 作家 --type link --link 作者 --two-way
  delu table view set 书单 看板 --group 状态 --hide 备注"),
    (&["board"], "delu board DOC[#REF] [--full]
delu board add DOC[#REF] --elements JSON|- [--replace]
delu board rm DOC[#REF] ID…
delu board set DOC ID… [--x N] [--y N] [--stroke #hex] [--fill #hex|none] [--opacity 0-100] [--link URL|none]
delu board duplicate|front|back|forward|backward|group|ungroup|lock|unlock DOC ID…
delu board align DOC left|right|top|bottom|center|middle ID…
delu board distribute DOC x|y ID…  |  delu board flip DOC x|y ID…

A 画板 file, or the board block REF in a document. `board` lists elements
(id, type, position, size, text or label, arrow ends) and their bounds;
--full adds the scene as Excalidraw JSON. `board add` takes Excalidraw
element skeletons, as convertToExcalidrawElements does: type (rectangle,
ellipse, diamond, text, arrow, line, frame), x, y, optional width, height,
label: {text}, text (for text), strokeColor, backgroundColor, id (to point
arrows at), start/end: {id} for arrows. New elements go on top; --replace
clears the board first. The rest are the selection's menu: set moves
elements (their labels with them) and colors them; duplicate (the copy
offset, as ⌘D), the layer order, 组合 (an element in a group brings its
group, as a click does), 对齐 (2 or more), 分布 (3 or more), 翻转, 锁定.

  delu board add 架构图 --elements '[{\"type\":\"rectangle\",\"id\":\"a\",\"x\":0,\"y\":0,\"label\":{\"text\":\"App\"}},{\"type\":\"rectangle\",\"id\":\"b\",\"x\":300,\"y\":0,\"label\":{\"text\":\"CLI\"}},{\"type\":\"arrow\",\"x\":100,\"y\":35,\"start\":{\"id\":\"a\"},\"end\":{\"id\":\"b\"}}]'"),
    (&["history"], "delu history DOC [VERSION]
delu history save DOC [--label NAME]
delu history label DOC VERSION [NAME]
delu history delete DOC VERSION…
delu history copy DOC VERSION [TITLE]

The versions kept of DOC, newest first (each save keeps the text it
replaced). With VERSION (its name, or 1 for the newest, 2 …): what changed
from it to now. The rest are 版本历史's buttons: save (保存当前版本, named
or not), label (重命名; no NAME clears it), delete, copy (另存为副本: a new
document from that version, \"<title>（<name or time>）\" by default)."),
    (&["restore"], "delu restore DOC VERSION

DOC put back as it was at VERSION. What it has now is kept as a version
first, so a restore can itself be undone."),
    (&["trash"], "delu trash [--in FOLDER]
delu trash purge NAME… --force  |  delu trash empty --force

What is in the trash (kept 30 days unless `delu settings` says otherwise),
with ids for `delu untrash`. Each top-level folder has its own; untrash puts
a document back where it was. purge (彻底删除) and empty (清空回收站) delete
for good: they need --force (else error confirm), or --dry-run to see what
would go."),
    (&["untrash"], "delu untrash NAME…

Brings the documents and folders called NAME (or with that id) back from the trash, to where they were."),
    (&["import"], "delu import PATH… [--in FOLDER]

Copies into the library, the originals left alone: a file — Markdown (.md,
.txt; pictures beside it are copied in), DocxXML (.xml), CSV/TSV (as a
数据库), .excalidraw (as a 画板); a folder of notes (Obsidian, Typora, any
Markdown) as a folder, its sub-folders, front matter and file times kept,
![[embeds]] found as Obsidian finds them, hidden folders and node_modules
skipped; or 思源笔记 (a workspace, its data folder, a notebook, a .sy.zip),
several notebooks inside one folder, with a report of what changed form
(siyuan in the JSON: degraded, block_refs, broken_refs, databases …)."),
    (&["settings"], "delu settings [--in FOLDER] [--trash-days N] [--history-limit N]

设置 › 文档库 for each top-level folder (or the one --in names): how many days
the trash keeps things (1–30), how many versions each document keeps (1–30).
Also shows where 快速笔记 go (the app's preference; set it in the app)."),
    (&["assets"], "delu assets | delu assets clean [NAME…]

清理未使用的图片和附件: the files in .assets no document uses, with sizes;
clean moves them (or the ones named) out, as the app does."),
    (&["info"], "delu info ITEM

文档信息: path, id, kind, top-level folder, created and modified, pinned, the
file on disk; for a document 字数 and 字符数 (as the app counts), bytes, versions
kept and rev; for a folder how many documents and folders it holds."),
    (&["props"], "delu props DOC [--icon EMOJI|none] [--cover FILE|none] [--cover-x N] [--cover-y N]
      [--width standard|wide|full] [--reading on|off] [--refs on|off] [--outline on|off]
      [--info-row off|created,modified]

A document's own settings, shown, or set: 文档图标, 封面 (a picture copied
in; -1…1 places it), 页宽, 阅读模式, 显示引用列表, the pinned 目录, the
文档信息 row under the title. Icon and cover are a Delu Pad document's.

  delu props 周报 --icon 📝 --width wide"),
    (&["convert"], "delu convert DOC --to md|doc [--force]

转换为 Markdown / 转换为 Delu Pad 文档: the file changes format (its text before is
kept as a version). What the other format cannot hold (colors, columns,
icon and cover…; front matter the other way) is listed in error confirm;
--force goes ahead."),
    (&["export"], "delu export DOC --to FILE.md [--all] [--force]
delu export BOARD --to FILE.svg|FILE.excalidraw

下载为 → Markdown: 仅文本, or with --all 所有内容 (pictures, files and each
画板's SVG and .excalidraw in FILE.assets/ beside it). A 画板 exports as SVG or
Excalidraw. An existing file needs --force. PDF and printing need the app; a
数据库 exports with `delu table DOC --as csv`."),
    (&["batch"], "delu batch [JSON|-]

A JSON list of operations, [{\"op\": NAME, \"args\": {…}}, …] (the names
`delu call` takes), from the argument or stdin, run in order as one
commit: if one fails, nothing is written. The output has each one's result
under results, and what was written under changes.

  echo '[{\"op\":\"mkdir\",\"args\":{\"name\":\"归档\"}},{\"op\":\"mv\",\"args\":{\"doc\":\"周报\",\"folder\":\"归档\"}}]' | delu batch"),
    (&["run"], "delu run [FILE|-] [-e CODE] [--timeout SECS] [--dry-run]

A JavaScript script against `lib` (see `delu guide`, \"Script API\"). The
whole script is one transaction: if it throws or times out (60 s), nothing
is written. Top-level await and return work; a returned value is printed.

  delu run -e 'return lib.find(\"预算\").results.map(r => r.path)'"),
    (&["call"], "delu call OP [JSON|-]

Any operation by its name with JSON arguments, as `lib.call` in a script.
Operations: ls find load outline read blocks links check history trash_list
info props settings assets (reading; props and settings also write);
insert replace remove move set create mkdir rename mv trash pin unpin
duplicate restore untrash import convert replace_text tidy_spacing
trash_purge version_save version_label version_delete version_copy
assets_clean table table_add table_update table_delete table_duplicate
table_move table_import table_field_add table_field_change
table_field_duplicate table_field_delete table_views table_view_add
table_view_set table_view_rename table_view_delete table_new table_rename
table_remove board board_add board_remove board_set board_act; export
(shell only). Arguments are the commands' options by name, the
document as \"doc\" and a block as \"at\". `load` is what lib.doc does:
a document's path, title and rev loaded into the script (not shown in the
app; that is `delu open`).

  delu call blocks '{\"doc\": \"周报\", \"kind\": \"todo\", \"done\": false}'"),
    (&["mcp"], "delu mcp [--library DIR]

An MCP server on stdin/stdout with two tools: `delu` (a command line) and
`delu_run` (a script). For agents that speak MCP but have no shell. E.g. in
an MCP client's settings: {\"command\": \"delu\", \"args\": [\"mcp\"]}

Agents are confined to the library: an allowlist of commands (list, read,
search, create and edit notes) and options. Not available: export, import,
folders, open, run FILE, call, batch, settings, --library, --cover FILE,
--csv FILE, --to FILE, emptying the trash. Paths must be inside the library
(no .., ~, symbolic links, or absolute paths elsewhere). `delu_run` only
previews its changes unless called with apply: true. --library DIR on
`delu mcp` itself picks the library the server works on."),
    (&["folders"], "delu folders [ls] | delu folders add PATH [--force] | delu folders remove NAME|PATH|KEY
delu folders rename NAME|PATH|KEY NEW | delu folders order NAME|KEY…

The top-level folders Delu Pad's sidebar lists on this computer (主页), as
添加文件夹 / 从侧栏移除 in the app keep them: each line is name, path on disk,
key, and `default` for the one new things go to. `add` opens a folder where it
is (nothing is copied; a hidden .delu/library folder is made in it); it must exist,
not be open already, not be inside one that is open, not hold one, and not be
a disk's top, the home folder or a system folder. A code project or a folder
with a great many files asks first, as the app does: --force adds it anyway.
`remove` takes it off the sidebar; its files stay as they are. `rename`
renames the folder on disk (重命名); `order` puts the ones named first, in
that order, as a drag in the sidebar. A running
Delu Pad shows the change within a few seconds. --dry-run checks, writes nothing.

  delu folders add ~/Documents/Notes
  delu folders remove Notes"),
    (&["open"], "delu open DOC[#REF] [--dry-run] | delu open --folder FOLDER | delu open --trash

Shows the document in Delu Pad, scrolled to the block REF names and with that
block selected (REF as `delu read` takes it: #3~k7f2, #2.1 or a heading's
text), a folder's page (a top-level folder's name opens its own), or the
trash (after `delu rm`, say). `delu new … --open` opens what it made. Delu Pad
is launched if it isn't running. It goes through a delu:// link, which only
navigates: it prints the link; --dry-run prints it without opening it. The
link goes to the installed Delu Pad (a development preview does not take them). With
--library DIR, that folder must be open in Delu Pad (`delu folders add`).

  delu open 工作/周报#风险
  delu open --folder 工作/项目"),
    (&["duplicate", "cp"], "delu duplicate ITEM [TITLE]

创建副本: a copy of the document (a 画板, a 数据库, a folder's 正文 too) or
the folder (FOLDER/, with all it holds) beside it, titled TITLE or \"<title> 副本\" as the app names it. Links inside the
copy still point where they pointed.

  delu duplicate 工作/周报 \"周报 模板\""),
    (&["pin", "unpin"], "delu pin ITEM… | delu unpin ITEM…

添加到「置顶」/ 从「置顶」移除: the document or folder shows in the sidebar's 置顶
list (`ls --json` says `pinned`). The file itself is not touched.

  delu pin 工作/周报"),
    (&["guide", "skill"], "delu guide
delu guide import [--in FOLDER] [--lang zh|en]

The full guide for agents: addressing, every command, the script API,
examples. It matches this delu; the agent skill (apps/delu-pad/skills/delu-pad) carries the same guide as its reference.

`guide import` is Settings › About › Import the latest guide (设置 › 关于 ›
导入最新的开始指南): the Getting started guide (开始指南) that comes with this
version, as a new folder at the top of a top-level folder: \"Delu Guide\",
or \"Delu 指南\" in Chinese, numbered when the name is taken. Nothing there
is overwritten; pictures the library already has under another file of the
same name go to .assets/guides-2/ (and so on). --in picks the top-level folder
(default: the one Delu Pad first put the guide in, else the first); --lang
the guide's language (default: Delu Pad's, Chinese for 简体中文, else English).

  delu guide import --in \"Delu Notes\" --lang en"),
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
