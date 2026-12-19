# Note envelope: BOM, front matter, EOL

> Status: implementation spec, written by the reviewer model per the owner's rule
> ("when a fix loop keeps happening, the reviewer writes the proper implementation
> spec first, and dev implements it"). This document is the **design**; it changes no
> code. Every current-behaviour claim below cites `file:line` against commit
> `5d20ba19` on branch `zyizmoi/note-envelope-spec`.
>
> Provenance (not committed to this tree): `delu_recheck_report.md` and
> `delu_review_report.md` in
> `~/Documents/repos/delu-pad/internal-worktrees/agent-adb812bc2b1ecc814/target/`.
> Related: `docs/architecture/FORMAT.md:9-11` (the `title:` / `delu-title:` key policy),
> `docs/spec/BRIEF.md:252` ("Saving is a splice"), `CONSTITUTION.md` Article 1
> (minimal dependencies), Article 5 (the AI never writes note text), Article 6
> (new dependencies reviewed, untrusted input stays inert).

## Note identity (annotation logs)

The reader's durable note identity is the frontmatter `delu-id:` key,
written by `Store::set_note_id` (`delu-doc`) when a note is first
annotated and read back by `delu_md::identity_note_id`, which also reads
a beta.2 library's legacy ULID-shaped `id:` (any other `id:` value is the
person's own key: never adopted, never removed or changed, whatever its
shape, block-scalar and list values included). Identity is never derived
from a path: a blank note transits `Untitled.md`, and every note that
started there must still get its own id. Repair (`delu_core::plan_repairs`,
planned off the window thread over the whole library, applied through the
store) removes only `delu-id:` lines it provably wrote; annotation logs
left by pre-fix builds under timestamp-0 path-hash names are adopted or
split by quoted text, append-only. A log whose note was seen deleted or
trashed while the app ran is never adopted by a quote (only the restored
note, same whole text, or the same file gets it back); otherwise quote
adoption at the same path needs every open card's judgeable quote in the
new text and one of them at least 40 characters and unique in the
library. A template note deleted while the app was closed is the accepted
leftover. Frontmatter that does not parse (an unclosed fence) is left
alone by both the splice and the core mirror (`frontmatter_broken`): the
id then lives only in session memory until the fence is fixed. A splice
also leaves alone symlinks, read-only files, and files whose `delu-id:`
appears twice.

## 0. Why a spec

Four dev → review rounds each fixed one case and broke or missed another:

| # | Round | Symptom | Root cause |
|---|---|---|---|
| 1 | `3d19689e` / `616103d0` | relink rewrote front matter after a BOM | `delu_md::links` used a body start that was not BOM-aware |
| 2 | `5c6d62e5` | merge lost the BOM and doubled the fence | `split` segments started at byte 0 and `po.bom` was prepended again (`delu-sync/src/markdown.rs:123`, `:189`) |
| 3 | `e4476a6f` | doubled the BOM when a note had no front matter | `frontmatter_set` no-FM branch prepended the block at byte 0 (`delu-md/src/frontmatter.rs:328-336`) |
| 4 | re-check | merging a mixed-EOL note (LF front matter, CRLF body) with divergent key edits changes the **unedited** opening fence from LF to CRLF | see below |

The two named fixes are verified correct (`delu_recheck_report.md` §Fix 1/§Fix 2), but the
re-check found a real pre-existing bug and several test gaps:

- **FINDING A (mixed EOL).** `crates/delu-sync/src/markdown.rs:89-92` picks the EOL from
  the **whole note** (`let crlf = |s| s.contains("\r\n")`, then
  `if crlf(ours) {"\r\n"} else {"\n"}`). `crates/delu-sync/src/frontmatter.rs:203`
  rebuilds the head as `Some(format!("---{eol}{body}---"))`. Key lines keep their own
  EOL (`frontmatter.rs:30-57` `entries`, `:132-137` `with_eol`). So when the body is CRLF
  but the front matter is LF, a divergent key edit rebuilds the opening fence as `---\r\n`
  while the key lines stay LF. Concretely
  (`delu_recheck_report.md` §FINDING A):
  ```
  base   = "\u{feff}---\ntitle: T\nstatus: draft\n---\n\r\nOne. Two.\r\n"
  want   = "\u{feff}---\ntitle: TO\nstatus: done\n---\n\r\nOne. Two.\r\n"
  got    = "\u{feff}---\r\ntitle: TO\nstatus: done\n---\n\r\nOne. Two.\r\n"  <-- opening fence LF -> CRLF
  ```
  Propagates through `crates/delu-git/src/merge.rs:164`. The inverse (CRLF front
  matter, LF body) is fine; neither commit touched these lines.
- **FINDING B (vacuous `Fm::None`).** `crates/delu-doc/tests/bom_matrix.rs:111`
  `Fm::None => {}` and `:113` gate the body on `Fm::Normal | Fm::Empty`, so all four
  `compose` variants for a `Fm::None` case are identical. `merge_markdown` returns at
  `crates/delu-sync/src/markdown.rs:83` (`ours == theirs`) **without calling `split`**.
  All 24 `Fm::None` cases (and 8 `Fm::Only`/`Edit::Body` cases) never reach the code
  under test; the BOM-no-FM fix at `markdown.rs:124` is untested by the matrix.
- **FINDING C (vacuous idempotence).** `bom_matrix.rs:251`
  `merge_markdown(&merged.text, &merged.text, &merged.text)` is again the `:83` early
  return; it cannot detect "one BOM per later merge" compounding.
- **FINDING D (no byte-identity for `set`).** `bom_matrix.rs:260-271` checks only BOM
  count/position and fence count for `frontmatter_set`; `removed` is compared to
  `set.replace(...)`, both derived from `set`, never `set` to an expected composition.
- **FINDING E (missing paths).** Mid-file BOM, UTF-16 BOM, mixed EOL,
  `frontmatter_get`, `frontmatter_key`, `frontmatter_get_list`, `frontmatter_end` as a
  direct assertion, and the relation writers are not covered
  (`delu_recheck_report.md` §FINDING E).

The 96-case matrix (`bom_matrix.rs:54-74`) is real for the 64 cases whose edits change
bytes (`:241` full-byte `assert_eq!(merged.text, want)`), but its headline coverage is
misleading. The fix loop continues because there is **no single written model** of a
note's bytes and several consumers re-derive offsets and line endings independently.
This spec supplies that model.

---

## 1. One model of a note's bytes

### 1.1 Grammar

A Markdown note's bytes are exactly:

```
[BOM?][front matter block?][body]
```

- `BOM` is 0 or 3 bytes (§2).
- `front matter block` is a leading `---` … `---` / `...` YAML header (0 or more bytes).
- `body` is everything after it, possibly empty. It is **not** required to be uniform
  text: it may be empty, may be only line breaks, may hold mixed line endings, and may
  contain a U+FEFF as ordinary text.
- The whole note is **valid UTF-8 `&str`** (`delu-md/src/lib.rs:1-15`,
  `delu-git/src/merge.rs:68-70`). Non-UTF-8 bytes are out of model (§2).

The three regions **partition** the bytes with no gap and no overlap. Serialising a
note is re-emitting these three regions in order; an edit replaces byte ranges inside
one region and copies every other byte verbatim.

### 1.2 Named offsets and newtypes

Every offset is an **absolute byte offset into the full note string, BOM included**.
There are no BOM-relative offsets and no char offsets. (The current code is already
absolute — `delu_review_report.md` §N1 "Caller audit CONFIRMED" — but the invariant is
undocumented, which is why it keeps being broken.)

Introduce these types in `delu-md` (re-exported from `delu-md/src/lib.rs:25-30`):

```rust
/// Absolute byte offset into the full note string (BOM included).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteOffset(pub usize);

/// Absolute half-open byte range into the full note string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSpan {
    pub start: ByteOffset,
    pub end: ByteOffset,
}

/// The front-matter fence markers only (see `FrontMatter.range`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontMatterRange(pub NoteSpan);

/// Absolute offset of the first body byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyStart(pub ByteOffset);

/// Absolute offset just after the closing fence's line ending.
/// Used only by delu-doc's `front_matter` split (§4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrontMatterEnd(pub ByteOffset);

/// One line ending. Exactly these two are modelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Eol { Lf, Crlf }
impl Eol {
    pub fn as_str(self) -> &'static str { match self { Eol::Lf => "\n", Eol::Crlf => "\r\n" } }
    pub fn len(self) -> usize { if matches!(self, Eol::Lf) { 1 } else { 2 } }
    /// The EOL of the line ending at byte `at` (the bytes just before `at`).
    pub fn before(bytes: &str, at: usize) -> Option<Self> { /* \r\n before at -> Crlf, \n -> Lf */ }
}
```

### 1.3 The one layout type

`delu_md::locate` today is `pub(crate) fn locate(src: &str) -> Option<Layout>`
(`delu-md/src/frontmatter.rs:62-91`, `Layout` at `:27-37`). It becomes the **single,
public, total** parser:

```rust
/// The single parser. Total: a note always has a BOM decision and a body.
/// Never returns Option; `front_matter` is optional, the layout is not.
#[must_use]
pub fn locate(bytes: &str) -> NoteLayout<'_>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLayout<'a> {
    /// The full note bytes.
    pub bytes: &'a str,
    /// 3 iff `bytes` starts with EF BB BF, else 0.
    pub bom_len: usize,
    pub front_matter: Option<FrontMatter>,
    pub body_start: BodyStart,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontMatter {
    /// Absolute range of the fence markers: first byte of the opening `---`
    /// through the last byte of the closing `---`/`...` marker, with that
    /// closing line's own EOL **excluded**. Equals today's
    /// `Frontmatter.range` (`frontmatter.rs:42`: `self.start..self.close_end`).
    pub range: FrontMatterRange,
    /// EOL after the opening `---` (today `Layout.eol`, `frontmatter.rs:69-73`).
    pub open_eol: Eol,
    /// EOL that ends the closing-fence line and starts the body.
    /// `None` when the closing fence is the last line of the file.
    pub close_eol: Option<Eol>,
    // Deliberately NOT stored: each key line's own EOL. It is read from
    // `bytes[range]` on demand and never normalised (§3).
}
```

Methods on `NoteLayout` (the only accessors; consumers must not re-derive):

- `bom(&self) -> &'a str` = `&bytes[..bom_len]`.
- `body(&self) -> &'a str` = `&bytes[body_start.0.0..]`.
- `front_matter_text(&self) -> Option<&'a str>` = `front_matter.map(|f| &bytes[f.range.0])`.
- `front_matter_end(&self) -> FrontMatterEnd`:
  `Some(fm)` → `fm.range.0.end.0 + fm.close_eol.map_or(0, Eol::len)`;
  `None` → `bom_len`.
- `neighbour_eol(&self, at: ByteOffset) -> Eol`: the EOL of the line ending at `at`
  if one exists, else the EOL of the line starting at `at`, else `open_eol` (front
  matter) / `Eol::Lf` (body / empty note). Used when an operation writes a **new**
  line (§3).

### 1.4 Invariants

1. `bom_len ∈ {0, 3}`, and `bom_len == 3` **iff**
   `bytes.as_bytes().starts_with(&[0xEF, 0xBB, 0xBF])`. No other place checks for a
   BOM (`frontmatter.rs:63`, `relations.rs:107`, `markdown.rs:116`,
   `sync/markdown.rs:116-120`, `store.rs:3666`).
2. A `U+FEFF` (bytes `EF BB BF`) at any offset `>= bom_len` is **ordinary text** — part
   of front-matter raw or of the body — and is never stripped, counted or moved. Only
   a `starts_with` at byte 0 makes a BOM.
3. `front_matter` is `Some` iff the bytes at `bom_len` begin with a line whose content
   (trailing spaces/tabs/`\r` trimmed) is `---`, and a later line closes with `---` or
   `...` (current `locate`, `frontmatter.rs:62-91`). **The front matter starts exactly
   at `bom_len`** — byte 0 with no BOM, byte 3 with a BOM. No blank line may sit
   between the BOM and the opening fence. `front_matter.range.start == ByteOffset(bom_len)`.
4. `front_matter.range.end` is absolute and excludes the closing fence's own EOL
   (`frontmatter.rs:34-35`, `:42`). All of `bom`, `range`, `open_eol`, `close_eol`,
   `body_start`, `front_matter_end` are consistent with `bytes.len()`.
5. `body_start`:
   - `Some(fm)` → `fm.range.0.end` (byte 0 of the closing fence's EOL). The closing
     fence's line ending is therefore the **first body byte(s)**, kept verbatim inside a
     body segment. This equals `delu-sync/src/markdown.rs:124` (`f.range.end`) and
     `delu-md/src/blocks.rs:448` (`l.close_end`).
   - `None` → `ByteOffset(bom_len)`. This equals `delu-sync/src/markdown.rs:124`
     (`map_or(bom.len(), ...)`), the BOM-no-FM fix (`5c6d62e5`).
6. Partition: `bom() ++ front_matter_text().unwrap_or("") ++ body() == bytes`
   (byte-exact concatenation). The closing-fence EOL, when present, is the prefix of
   `body()`.
7. **Empty note** `""`: `bom_len=0`, `front_matter=None`, `body_start=0`, `body=""`.
   **BOM-only note** `"\u{feff}"`: `bom_len=3`, `front_matter=None`, `body_start=3`,
   `body=""`. Both are valid and must round-trip (cf. `features.rs:216`).
8. **Only-front-matter note** (`"---\na: 1\n---"`): `body_start == bytes.len()`,
   `close_eol=None`; `front_matter_end == bytes.len()`. Today's
   `frontmatter_end` returns `close_end` when no EOL follows
   (`frontmatter.rs:416-427`), and `write_file_with` keeps `front` alone when the body
   is empty (`delu-doc/src/markdown.rs:2035-2037`).
9. `open_eol`, `close_eol`, every key line's EOL, and every body line's EOL are
   **independent**. There is no single "note EOL". A note may be LF front matter +
   CRLF body, CRLF front matter + LF body, or have mixed body lines (§3).
10. All offsets are **absolute UTF-8 byte offsets**, never BOM-relative and never
    character counts. Today's `relations.rs:39-42` (`shifted(by: usize)`) converts
    BOM-relative edits to absolute; under this model that conversion disappears
    because every edit is built against `layout.bytes` from the start.

### 1.5 One parser, every consumer takes the layout

`Document::parse` (`delu-md/src/blocks.rs:445-454`) calls `locate` **once** and passes
`&NoteLayout` to the block builder; `Document` keeps `Option<FrontMatterRange>` instead of
recomputing. No other function may call `locate` to re-derive offsets for the same
bytes. The following re-derivations are deleted in the migration (§5):

| Current re-derivation | File:line | Replacement |
|---|---|---|
| `frontmatter::body_start` | `delu-md/src/frontmatter.rs:94-96` | `layout.body_start` |
| `frontmatter::locate` → `Layout` (pub(crate)) | `delu-md/src/frontmatter.rs:27-37`, `:62-91` | `pub locate -> NoteLayout` |
| `frontmatter_end` re-parses | `delu-md/src/frontmatter.rs:416-427` | `layout.front_matter_end()` |
| `Document::parse` re-parses | `delu-md/src/blocks.rs:447-448` | takes `&NoteLayout` |
| `links()` / `tags()` re-parse `body_start` | `delu-md/src/links.rs:142`, `:214` | take `&NoteLayout` |
| `frontmatter_get_list` re-parses | `delu-md/src/frontmatter/list.rs:35` | take `&NoteLayout` |
| `relations::strip_bom` + `shifted` | `delu-md/src/frontmatter/relations.rs:106-111`, `:39-42` | build edits against `layout.bytes` directly |
| `sync::split` re-parses `parse`, rebuilds `Fm` from `f.range` | `delu-sync/src/markdown.rs:121-130` | take `&NoteLayout` |
| `doc::front_matter` re-parses via `frontmatter_end` | `delu-doc/src/markdown.rs:1092-1100` | take `&NoteLayout` |
| `parse_file`, `preserve`, `write_file_with` BOM-strip + re-split | `delu-doc/src/markdown.rs:1812-1813`, `:2055`, `:1996` | take `&NoteLayout` |

---

## 2. What counts as the BOM

- **The BOM is the UTF-8 BOM, bytes `EF BB BF`, at absolute byte 0 only**, and at most
  once. This is the whole of `delu-md`'s model (`bom_matrix.rs:9`: `BOM = "\u{feff}"`;
  `frontmatter.rs:63`: `starts_with('\u{feff}')`).
- **A `U+FEFF` anywhere else is ordinary text.** It is a valid UTF-8 character; it is
  not a BOM. It must survive merge, set, remove, relink, parse and save at the same
  absolute offset. The re-check probes confirmed the current code already treats a
  mid-file U+FEFF as text (`delu_recheck_report.md` §FINDING E); this spec makes that a
  required invariant, not an accident.
- **UTF-16 BOM files: REFUSE.** Decision (justification):
  1. The entire pipeline is UTF-8 `&str`: `pulldown-cmark` (`blocks.rs:5`), the
     wasm32 core build (`AGENTS.md` core-crate rule), `String::from_utf8`
     (`delu-git/src/merge.rs:68-70`), and every offset in §1 is a UTF-8 byte offset.
     A UTF-16 file has different byte offsets (code units), so decoding it would
     invalidate every absolute offset and every "byte-identical" guarantee.
  2. Decoding + re-encoding is a whole-file rewrite with no byte identity, and adds an
     encoding dependency — contrary to `CONSTITUTION.md` Article 1 ("Minimal
     dependencies … state its binary and wasm delta") and Article 6 ("New dependency
     reviewed"). BRIEF §3.2 pins a small dependency set; UTF-16 is not in it.
  3. Current behaviour already refuses: `FF FE` / `FE FF` are invalid UTF-8, so
     `text()` returns `None` (`delu-git/src/merge.rs:68-70`), `texts` is `None`
     (`:143-146`), and the git merge falls through to a conflict copy. Obsidian, VS Code
     and every tool the app interoperates with write UTF-8 `.md`.
  - **Contract:** at every read boundary (`delu-git/src/merge.rs:68-70`, and the vault
    read in `delu-doc`), a non-UTF-8 file is **left untouched** and reported, never
    decoded, never partially merged, never written. For git three-way merge the
    existing conflict-copy path (`:144-146`, `:169-176`) is the refusal. Where the app
    surfaces the refusal is decided in §8.1 and designed in
    [docs/design/non-utf8-warning.md](../design/non-utf8-warning.md).
  - Decode-and-re-encode is **out of scope** (§7).

---

## 3. EOL policy

`Eol` is `Lf` (`\n`, 1 byte) or `Crlf` (`\r\n`, 2 bytes). A note has **no single EOL**.
The front matter's opening-fence line, every key line, the closing-fence line, and every
body line each have their own EOL, recorded separately from the body's EOLs.

### 3.1 Current whole-note heuristics (all to be removed)

| Heuristic | File:line | Why it is wrong |
|---|---|---|
| `detect_eol`: "dominant EOL by first `\n`" | `delu-md/src/frontmatter.rs:49-54` | one EOL for the whole note; ignores mixed notes |
| `line_ending`: same, in delu-doc | `delu-doc/src/markdown.rs:1861-1865` | used by `front_with_title` (`store.rs:3613`) to build a whole block |
| `is_crlf` → `detect_eol` | `delu-md/src/blocks.rs:741-743` | `normalize_eol` (`:438-441`) rewrites an inserted block to one EOL |
| `crlf(ours)` whole-note choice | `delu-sync/src/markdown.rs:89-92` | FINDING A: chooses CRLF for the front matter because the body is CRLF |
| `format!("---{eol}{body}---")` | `delu-sync/src/frontmatter.rs:203` | rebuilds the opening fence with the wrong EOL |
| `layout.eol` for a new key line | `delu-md/src/frontmatter.rs:341` | appends a key with the **opening fence's** EOL, not its neighbour's |
| `preserve`: `body.replace("\r\n","\n")` then `out.replace('\n',"\r\n")` | `delu-doc/src/markdown.rs:2056-2057`, `:2243-2245` | if the body contains *any* CRLF, **every** unedited LF line is normalised to CRLF on save |
| `format!("{front}\n{body}")` | `delu-doc/src/markdown.rs:2041` | hardcodes `\n` when `front` has no trailing EOL, ignoring CRLF |
| `not_front_matter` `strip_prefix("---\n")` | `delu-doc/src/markdown.rs:204` | only recognises LF leading dividers |
| `with_eol(text, eol)` | `delu-sync/src/frontmatter.rs:132-137` | appends the passed `eol` to a line that lacks one; correct only if `eol` is that line's own EOL |

### 3.2 The policy

1. **Preserve each region's own line endings.** The opening fence, every key line, the
   closing fence, and every body line keep their exact EOL bytes. An operation copies
   unedited line ranges verbatim from `layout.bytes`; it never rewrites an EOL that was
   not part of the edit.
2. **Never normalise a line that wasn't edited.** In particular, remove the
   `preserve` LF↔CRLF round-trip (`markdown.rs:2056-2057`, `:2243-2245`) and the
   `normalize_eol` whole-note call (`blocks.rs:438-441`). Keeping the author's mixed
   EOLs is a correctness requirement, not a formatting preference.
3. **A newly written line uses the EOL of its neighbours**: `layout.neighbour_eol(at)`
   — the EOL of the line ending at the insertion point, else the EOL of the line
   starting there, else the region's EOL (`open_eol` for front matter, the first body
   line's EOL for the body, `Eol::Lf` for an empty note). A brand-new note or a
   brand-new front-matter block (nothing to neighbour) uses one EOL for the lines it
   creates (`Eol::Lf` by default; the platform's conventional EOL may be chosen once,
   at creation time only).
4. **The closing-fence EOL is body data.** Because `body_start = range.end` (§1.4.5),
   the EOL that ends the closing-fence line is the first body byte(s) and is preserved
   verbatim by body-segment copies. `frontmatter::merge` must not emit it;
   `write_file_with` must not inject a hardcoded `\n` (`:2038-2042`).

### 3.3 Per-operation EOL rules (concrete)

- **merge** (`delu-sync/src/markdown.rs:82-103`, `:186-256`;
  `delu-sync/src/frontmatter.rs:150-204`): delete the `:89-92` `crlf` heuristic.
  `merge_same_eol` takes `&NoteLayout` for each of base/ours/theirs and never a single
  `eol: &str`. When `frontmatter::merge` rebuilds a changed head, it uses
  `ours_layout.front_matter.open_eol` for the opening fence, copies each chosen key
  line **verbatim** from its source (`entries`, `frontmatter.rs:30-57`), and uses
  `neighbour_eol` only for a key line it must synthesise (a set-union list line,
  `frontmatter.rs:115-127`). Conflict callouts (`:196`, `:229`) and the blank line after
  them (`:239`) use `neighbour_eol` of the insertion point. The result's body is the
  verbatim segment stream (`:217-254`); no `.replace('\n', "\r\n")` post-pass (`:100`).
- **set** (`delu-md/src/frontmatter.rs:326-370`): no-FM branch keeps the BOM at byte 0
  and the body verbatim (`&src[bom_len..]`, `:336`); the newly created fences use
  `neighbour_eol(bom_len)` (the first body line's EOL), not `detect_eol(src)`
  (`:329`). Existing-FM branch splices absolute offsets (`:340-342`, `:361-368`); a
  newly appended key (`:338-343`) uses `neighbour_eol(layout.front_matter.range.end)`
  instead of `layout.eol` (`:341`).
- **remove** (`delu-md/src/frontmatter.rs:437-448`): delete exactly the key's line
  including its own EOL bytes; copy everything else verbatim (`:445-446`).
- **relink rewrite** (`delu-doc/src/relink.rs:617-646`): splices only wikilink name
  ranges; no EOL byte is ever touched. `LineEdits` (`:404-410`) requires the line count
  to be unchanged, which the rewrite must keep.
- **save / serialize** (`delu-doc/src/markdown.rs:1969-2048`): `preserve` keeps each
  original line's bytes verbatim and applies `neighbour_eol` only to lines it writes
  fresh; `write_file_with` joins `front + body` using the front's own trailing EOL
  (`:2038-2042`); `not_front_matter` (`:202-208`) checks both EOLs. The BOM is
  reattached from `layout` at `store.rs:3666-3671`.

### 3.4 Mixed-EOL worked example (FINDING A, required result)

LF front matter + CRLF body, divergent key edits:
```
base = BOM "---\n title: T\n status: draft\n ---\n \r\n One. Two.\r\n"
want = BOM "---\n title: TO\n status: done\n ---\n \r\n One. Two.\r\n"
```
`open_eol = Lf`, `close_eol = Some(Lf)`, body lines are `Crlf`. The rebuilt head must
open with `---\n` (not `---\r\n`), the two key lines stay LF, the closing fence's `\n`
stays verbatim as the first body byte, and `\r\n` body lines stay CRLF. The CRLF-front-
matter/LF-body inverse must also stay byte-exact (it does today).

---

## 4. Every operation that touches the envelope

### 4.0 Shared contract

For every operation below:

- **Inputs**: a note's bytes (`&str`), the operation's arguments (key, value, base/ours/
  theirs, rebuild plan, …), and — for callers that have it — the `&NoteLayout` produced
  once by `locate`.
- **Outputs**: a new `String` (or a `FrontmatterEdit`/`Splice`, a `MergeOutcome`, an
  `Export`, or a `Document`) whose bytes are `bom ++ front_matter ++ body` with the
  edit applied.
- **Byte-identity guarantee outside the edit**: let `E` be the set of byte ranges the
  operation is allowed to change (the edited key's line, the wikilink name ranges, the
  merged block ranges, the newly created front-matter block, the conflict callout).
  Every byte of the output at an offset **not** covered by `E` equals the input byte at
  the same absolute offset (after shifting for any length change). Formally:
  `out[..E.start] == in[..E.start]` and
  `out[E.end + delta..] == in[E.end..]`, where `delta = out.len() - in.len()`.
  Additionally the BOM count/position, fence count, and every unedited line's EOL are
  unchanged (§1.4, §3). "No API returns replacement text for a note" is
  `CONSTITUTION.md` Article 5; these operations edit **only** the bytes the user or a
  merge explicitly changed, never AI-generated prose.

### 4.1 delu-sync `merge_markdown` and `split`

- `merge_markdown(base, ours, theirs) -> MergeOutcome` (`delu-sync/src/markdown.rs:82-103`).
  Early returns stay for identical/unchanged sides (`:83-88`), but every other case
  reaches `split`. The `:89-92` whole-note EOL branch is removed (§3.3); the
  LF-normalisation post-pass (`:93-101`) is removed — it cannot preserve mixed EOLs.
- `split(src) -> Parts` (`:115-146`): takes `&NoteLayout`. `bom = layout.bom()`
  (`:116-120`); `body_start = layout.body_start.0` (`:124`); `fm` is built from
  `layout.front_matter_text()` (`:125-130`); body segments are cut at
  `layout.body_start` plus `Document::blocks()` ends (`:131-144`) and concatenated
  verbatim. **The BOM is emitted exactly once** by `merge_same_eol` (`:190`), never
  inside a segment: with front matter `f.range.end` is absolute (BOM included), without
  front matter `body_start = bom_len` (the `5c6d62e5` fix).
- `frontmatter::merge` (`delu-sync/src/frontmatter.rs:150-204`) rebuilds a changed head
  only when `head_of(ours) != head_of(theirs)` etc. (`:158-163`); otherwise it keeps a
  side's head verbatim (`:157`, `:159`, `:162`). `entries` (`:30-57`) keeps each line's
  own EOL; `merge_list` (`:89-130`) and `with_eol` (`:132-137`) use `neighbour_eol` for
  synthesised lines only; `format!("---{eol}{body}---")` (`:203`) is replaced by
  `ours_layout.front_matter.open_eol` + verbatim key lines.
- **Guarantee**: `merge(base, ours, theirs).text` is byte-identical to `want` (an
  independent composition) for all cases; `merge(x,x,x) == x`; a second *divergent*
  merge of an already-merged note does not add a BOM or a fence; the unedited opening
  fence keeps its EOL (FINDING A).

### 4.2 delu-git merge

- `merge_trees` (`delu-git/src/merge.rs:92-218`) reads blobs with `text()`
  (`:68-70`, `String::from_utf8(...).ok()`), so a UTF-16/invalid-UTF-8 blob yields
  `None` and falls to a conflict copy (`:143-146`, `:169-176`). It calls
  `merge_markdown(&base_s, &ours_s, &theirs_s)` at `:164` and writes `out.text` as the
  merged blob (`:165-167`). No front-matter offsets are computed in this crate.
- **Contract**: for UTF-8 Markdown blobs, the merged bytes satisfy §4.1 and §4.0; the
  BOM is preserved (delu-git must not strip or add one). For non-UTF-8 blobs, refuse
  (§2) and keep both sides via the existing conflict copy. `text()` must stay
  `String::from_utf8(...).ok()` — never lossy-decode.
- **Also in scope**: `delu-doc/src/merge_file.rs:93-107` `write()` is a second,
  doc-level merge that **explicitly drops the BOM** (`ours.trim_start_matches('\u{feff}')`
  at `:97`, comment "a BOM is dropped" at `:92`). Under this model that is a bug:
  `write` must take `&NoteLayout`, keep `layout.bom()` at byte 0, and pass
  `layout.front_matter_text()` as `front`. This is a deliberate behaviour change to a
  legacy path (owner confirmation, §8.3).

### 4.3 delu-md frontmatter get / set / remove / key / get_list / frontmatter_end

All are pure `&str -> _` string functions (`delu-md/src/lib.rs:25-30`), all call
`locate` once and take `&NoteLayout`. Contracts:

| API | File:line | Input → output | Byte-identity guarantee |
|---|---|---|---|
| `frontmatter_get` | `:272-280` | `(src, key) -> Option<String>` (unquoted scalar; `None` for empty/block scalar/block list) | read-only: no bytes change |
| `frontmatter_set` | `:326-370` | `(src, key, value) -> String` | only the key's line (and its continuation lines) change; no-FM branch creates the block at `bom_len` and keeps the body verbatim (`:336`); a missing key is appended before the closing fence with `neighbour_eol` (§3.3); `set(get)` round-trips |
| `frontmatter_remove` | `:437-448` | `(src, key) -> String`; `src` unchanged when key absent / no FM | deletes exactly the key's line + its EOL bytes; everything else verbatim. When the removed key was the block's only content (nothing remains between the fences but blank lines), the whole block goes too, both fences and the EOL after the closing fence; the BOM stays at byte 0 and the body stays verbatim. `remove(set(x,k,v),k) == x` when `k` was absent, except for an `x` that already had an empty block: that block goes with the key (§8.6) |
| `frontmatter_key` | `:394-406` | `(src, key) -> KeyValue` (`Absent`/`Scalar`/`Other`) | read-only |
| `frontmatter_get_list` | `list.rs:34-50` | `(src, key) -> Option<Vec<String>>` (flow, block, single scalar) | read-only |
| `frontmatter_end` | `:416-427` | `(src) -> Option<usize>` | replaced by `layout.front_matter_end()` (`FrontMatterEnd`); kept as a thin wrapper only if §8.4 decides so, otherwise deleted |

Note on "keys": there is **no** public `frontmatter_keys()` enumerator in delu-md. The
only key enumeration is internal to `delu-sync/src/frontmatter.rs:166-171` (`keys`
collected from `entries`). `frontmatter_key` (singular) is the public API. A plural
`keys` API, if wanted, is out of scope (§7).

Other delu-md envelope readers that must take the layout: `links()`
(`links.rs:141-145`), `tags()` (`links.rs:213-217`, `frontmatter.rs:451-486`),
`text.rs:77` (`title` via `frontmatter_get`), and the splice helpers
`Document::replace_block` / `insert_block_after` / `insert_at_end` / `remove_block` /
`ensure_block_id` (`blocks.rs:578-735`) which use `is_crlf`/`normalize_eol`
(`:438-441`, `:741-743`).

### 4.4 delu-md relation writers

`delu-md/src/frontmatter/relations.rs` (re-exported at `lib.rs:27-29`):

- `FrontmatterEdit` / `Splice` (`:28-36`, `:605`) — one contiguous splice
  `{ range, removed, inserted }` against `layout.bytes`; `apply` (`:56-63`),
  `inverse`/`undo` (`:67-102`) must keep every other byte. `undo` must find the
  inserted text inside `layout.front_matter_text()` (`:90-91`).
- `frontmatter_link_add` (`:273-280`), `frontmatter_link_remove` (`:422-429`),
  `frontmatter_links` (`:198-215`), `add_relation` (`:612-614`),
  `remove_relation` (`:621-627`), `RelationKey` (`:563-575`).
- Today `frontmatter_links` calls `strip_bom` (`:199`, `:106-111`) and the writers
  call `.shifted(bom)` (`:39-42`) to convert BOM-relative offsets to absolute. Under
  §1 this is removed: every edit is built against `layout.bytes` with absolute
  offsets, so there is no BOM shift and no chance to drop or double the BOM.
- **Guarantee**: `edit.apply(src)` changes only `edit.range`; `edit.undo(after)` restores
  `src` byte-for-byte; BOM stays at byte 0; fences appear once. `add_relation` /
  `remove_relation` are the only write path that follows an AI relation Confirm
  (`CONSTITUTION.md` Article 5.4, `delu-graph/src/confirm.rs:151-154`, `:215-216`) —
  they take no model string and must never insert prose.

### 4.5 delu-doc relink rewrite

`delu-doc/src/relink.rs`:

- `wiki_targets(text)` (`:578-612`) gets wikilink byte ranges from `delu_md::links`
  (`:579`), which under §1.5 excludes front matter via `layout.body_start`. The BOM (if
  any) is ordinary leading text and its 3 bytes are included in absolute offsets.
- `retarget_text(text, to)` (`:617-646`) splices **only** the returned name ranges
  (`:633-640`); returns `None` when nothing changed (`:630-632`). It changes no EOL,
  no fence, no BOM, no other byte. `Relinks::then` / `apply` (`:296-309`, `:312`)
  operate on the parsed `Document`; the text rewrite is the byte-exact path used by
  `relink_one` (`:833-930`, `retarget_text` at `:896`).
- `LineEdits::between` (`:404-427`) requires the line count to be unchanged and records
  only the lines that differ; `covers`/`undo` (`:430-461`) keep the rest verbatim.
- **Guarantee**: for a note with a BOM and front matter, relink rewrites `[[Target]]`
  inside the body only (`bom_matrix.rs:328-334`); the front matter is never rewritten
  (the round-1 regression). `got == expected` where `expected` replaces only the body
  ranges. Mid-file U+FEFF is preserved.

### 4.6 delu-doc parse, serialize, save, title / front_with_title

- **parse** `parse_file` (`delu-doc/src/markdown.rs:1811-1834`): strips the BOM with
  `trim_start_matches('\u{feff}')` (`:1812`) and splits with `front_matter` (`:1813`).
  Under §1 it takes `&NoteLayout`: blocks are built from `layout.body()`, the title from
  `layout.front_matter_text()` via `full_title` (`:1842-1854`). The BOM is **not** part
  of the `Document`; it lives in the layout and is reattached on save.
- **front_matter** (`delu-doc/src/markdown.rs:1092-1100`): returns
  `(&text[..front_matter_end + blank], &text[front_matter_end + blank..])`, i.e. it
  folds leading blank body lines into the "front" string (`:1098-1099`). Under §1 it
  uses `layout.front_matter_end()`; the blank-line folding is a product behaviour that
  stays, but is now computed from a single named offset. `front_matter_times`
  (`:1109-1160`) reads that front string.
- **serialize** `write_file` / `write_file_with` (`delu-doc/src/markdown.rs:1954-2048`):
  takes `front` (verbatim front-matter string, BOM-free) and `opts.original` (the full
  disk bytes). `preserve` (`:2054-2247`) keeps unchanged lines verbatim per §3.3;
  `write_file_with` joins `front + body` with the front's own EOL (`:2038-2042`);
  `not_front_matter` (`:202-208`, called at `:194`, `:332`, `:2031`) checks both EOLs.
  `docxml::serialize` (`store.rs:3597`, `:3599`) is the DocxXML path — out of scope.
- **save** `Store::save` (`store.rs:5487-5489`), `save_editor` (`:5533`),
  `save_in` (`:5708`), `write_doc_against` (`:5747-5804`) → `serialize_with_copies`
  (`:3585-3672`) → `write_file_with` (`:3650-3665`) → BOM reattach
  (`format!("{bom}{}", out.text)`, `:3666-3671`) → `Store::write_file` (`:3887`).
  The BOM reattach condition is `disk.is_some_and(|d| d.starts_with('\u{feff}'))`
  (`:3666`); under §1 it reads `layout.bom_len == 3`. A Markdown file whose content did
  not change is left alone (`:5766-5780`, `:5804`).
- **title / front_with_title** `front_with_title` (`markdown.rs:1880-1951`, called at
  `store.rs:3607-3614` with `line_ending(disk)` at `:3613`) edits only `title:` /
  `delu-title:` keys via `frontmatter_remove` / `frontmatter_set` / `frontmatter_key`
  (`:1898`, `:1905`, `:1907`, `:1928`, `:1942`, `:1945`, `:1948`), keeping the author's
  key untouched per `FORMAT.md:9-11`. Under §1 it takes `&NoteLayout` and uses
  `neighbour_eol` rather than `line_ending(disk)` (a whole-note heuristic,
  `markdown.rs:1861-1865`). `full_title` (`:1842-1854`) is read-only.
  `DELU_TITLE` (`markdown.rs:1858`) and the `store.rs:5773-5776`, `:5807`
  `frontmatter_key` comparisons also take the layout.
- **Guarantee**: `store.save_editor(id, unedited_doc)` writes byte-identical bytes when
  nothing changed (`store.rs:5766-5780`); an edited note changes only the edited block,
  the BOM stays at byte 0, front matter stays verbatim except for `title:` /
  `delu-title:` keys Delu owns, and every unedited line keeps its EOL (§3.3).

### 4.7 App callers (every user of the front-matter range / body start / envelope API)

Search was over `apps/` and `crates/` on branch `zyizmoi/note-envelope-spec`. These are
callers of the public string APIs; **none of them pass raw byte offsets**
(`delu_review_report.md` §N1 "Caller audit CONFIRMED": "apps/delu-pad: frontmatter_get/set,
front_matter — no raw offsets"), so they are unaffected by the newtype migration as long
as the string signatures stay. They are listed so dev can verify no caller was missed.

**Verified in the migration (5 Dec 2026):** every signature below is unchanged, and
`delu-pad` and `delu-cli` pass `cargo clippy --all-targets -- -D warnings` with no edits.
The deleted `frontmatter_end` and `line_ending` had no callers outside the four core
crates once steps 2-4 landed.

**Direct layout / range / body-start consumers (migrate in §5 steps 2-4):**

| Caller | File:line | Uses |
|---|---|---|
| `delu-md` `locate` / `Layout` | `crates/delu-md/src/frontmatter.rs:27-37`, `:62-91` | the parser itself |
| `delu-md` `body_start` | `crates/delu-md/src/frontmatter.rs:94-96` | body offset (to delete) |
| `delu-md` `frontmatter_end` | `crates/delu-md/src/frontmatter.rs:416-427` | body offset (to delete) |
| `delu-md` `Document::parse` | `crates/delu-md/src/blocks.rs:445-454` | `locate`, `close_end` |
| `delu-md` `links` / `tags` | `crates/delu-md/src/links.rs:141-145`, `:213-217` | `body_start` |
| `delu-md` `frontmatter_get_list` | `crates/delu-md/src/frontmatter/list.rs:35-37` | `locate` |
| `delu-md` `strip_bom` / `shifted` / `undo` | `crates/delu-md/src/frontmatter/relations.rs:106-111`, `:39-42`, `:90-91` | BOM-relative offsets (to delete) |
| `delu-sync` `split` | `crates/delu-sync/src/markdown.rs:115-146` | `parse`, `f.range`, `bom` |
| `delu-sync` `frontmatter::merge` / `entries` | `crates/delu-sync/src/frontmatter.rs:30-57`, `:150-204` | head rebuild, per-line EOL |
| `delu-git` `merge_trees` / `text` | `crates/delu-git/src/merge.rs:68-70`, `:143-146`, `:164` | `merge_markdown`, UTF-8 refusal |
| `delu-doc` `front_matter` | `crates/delu-doc/src/markdown.rs:1092-1100` | `frontmatter_end` |
| `delu-doc` `parse_file` | `crates/delu-doc/src/markdown.rs:1811-1834` | BOM strip + `front_matter` |
| `delu-doc` `write_file_with` / `preserve` | `crates/delu-doc/src/markdown.rs:1995-1996`, `:2030-2042`, `:2054-2057`, `:2243-2245` | BOM strip + front + EOL |
| `delu-doc` `front_with_title` / `full_title` / `line_ending` | `crates/delu-doc/src/markdown.rs:1842-1854`, `:1861-1865`, `:1880-1951` | front keys, whole-note EOL |
| `delu-doc` `front_matter_times` | `crates/delu-doc/src/markdown.rs:1109-1160` | front string |
| `delu-doc` `merge_file::write` | `crates/delu-doc/src/merge_file.rs:93-107` | BOM drop + `front_matter` |
| `delu-doc` store `serialize_with_copies` / `serialize_doc` | `crates/delu-doc/src/store.rs:3579-3581`, `:3601-3616`, `:3650-3671` | front, `front_with_title`, BOM reattach |
| `delu-doc` store `write_doc_against` / `front_matter_of` | `crates/delu-doc/src/store.rs:5747-5804`, `:6022-6030` | front, BOM strip, `frontmatter_key` |
| `delu-doc` `folders` / `format_fuzz_tests` | `crates/delu-doc/src/folders.rs:370`, `crates/delu-doc/src/format_fuzz_tests.rs:734`, `:1045-1046` | `front_matter_of` / `front_matter` |

**Public-string-API callers (no offset change; verify signatures stay):**

| Crate | File:line | API |
|---|---|---|
| `delu-cli` | `apps/delu-cli/src/entries.rs:446` | `front_matter_of` |
| `delu-cli` | `apps/delu-cli/src/library.rs:541`, `:671` | `front_matter_times(front_matter_of)`, `front_matter(text).0` |
| `delu-pad` | `apps/delu-pad/src/delu_palette.rs:593` | `front_matter_of` |
| `delu-pad` | `apps/delu-pad/src/delu_shell.rs:2124` | `front_matter_of` |
| `delu-pad` | `apps/delu-pad/src/docinfo.rs:79` | `front_matter_of` |
| `delu-pad` | `apps/delu-pad/src/docmenu.rs:241` | `front_matter_of` |
| `delu-pad` | `apps/delu-pad/src/shared_store.rs:1162` | `front_matter_of` |
| `delu-pad` | `apps/delu-pad/src/transfer.rs:412`, `:542`, `:2622` | `front_matter(text).0`, `front_matter_times(front_matter_of)`, `front_matter_of` |
| `delu-pad` | `apps/delu-pad/src/app/render_tests.rs:2608` | `front_matter` |
| `delu-pad`/`delu_graph` | `apps/delu-pad/src/delu_graph/build.rs:279`, `:291`, `:738`, `:814` | `frontmatter_get` |
| `delu-pad`/`delu_graph` | `apps/delu-pad/src/delu_graph/core.rs:648` | `EdgeType::frontmatter_key` |
| `delu-pad`/`delu_reader` | `apps/delu-pad/src/delu_reader/bridge.rs:118-121`, `:186-189`, `:273-279`, `:328-329`, `:616-617` | `frontmatter_get` / `frontmatter_set` / `front_matter` |
| `delu-pad`/`delu_reader` | `apps/delu-pad/src/delu_reader/glue.rs:90-92` | `front_matter_of` + `write_file` |
| `delu-pad`/`delu_reader` | `apps/delu-pad/src/delu_reader/state.rs:213-215` | `frontmatter_get` |
| `delu-core` | `crates/delu-core/src/annotations.rs:162-164` | `frontmatter_set("id")` |
| `delu-core` | `crates/delu-core/src/index.rs:39`, `:57-58` | `frontmatter_get_list`, `frontmatter_get`, `title` |
| `delu-evals` | `crates/delu-evals/src/voice.rs:22`, `:331` | `frontmatter_get_list` |
| `delu-graph` | `crates/delu-graph/src/confirm.rs:145`, `:151-154`, `:215-216` | `frontmatter_links`, `add_relation`, `remove_relation` |
| `delu-graph` | `crates/delu-graph/src/extract.rs:387`, `:505` | `frontmatter_get`, `frontmatter_links` |
| `delu-graph` | `crates/delu-graph/src/model.rs:113` | `EdgeType::frontmatter_key` |
| `delu-voice` | `crates/delu-voice/src/file.rs:193` | EOL-insertion test (keep) |
| `delu-md` tests | `crates/delu-md/tests/features.rs:143-144`, `:158-159`, `:163-205`, `:209-238` | `frontmatter()` range, get/set, BOM |
| `delu-md` tests | `crates/delu-md/tests/roundtrip.rs:26-33` | `frontmatter()` range |
| `delu-doc` tests | `crates/delu-doc/tests/relink_wiki.rs:79-80`, `:498-500` | line endings, BOM + front matter |
| `delu-doc` tests | `crates/delu-doc/tests/bom_matrix.rs` (whole file) | the 96-case matrix (rewrite, §6) |
| `delu-sync` tests | `crates/delu-sync/tests/merge.rs:190`, `:220-303`, `:277-290` | mixed EOL, keys, BOM-no-FM |

---

## 5. Migration plan (each step keeps main green)

"Green" at each step means the scoped checks of `AGENTS.md` pass:
`cargo clippy -p <crate> --all-targets -- -D warnings` and `cargo test -p <crate>`
for every crate touched in that step. Run cargo only after
`. scripts/cargo-cache.sh`, `nice`-d, with `CARGO_BUILD_JOBS=3`; delete throwaway
probes before committing. Do not change code in this spec's task — this plan is for the
implementing dev worker.

1. **Add the model, additive.** In `crates/delu-md/src/frontmatter.rs` add
   `ByteOffset`, `NoteSpan`, `FrontMatterRange`, `BodyStart`, `FrontMatterEnd`, `Eol`,
   `FrontMatter`, `NoteLayout`, and `pub fn locate(bytes: &str) -> NoteLayout<'_>`
   (total). Keep the old `Layout`, `body_start`, `frontmatter_end`, `detect_eol`
   working so nothing breaks. Re-export the new types from `delu-md/src/lib.rs:25-30`.
   Add unit tests for §1.4 invariants. `cargo test -p delu-md` → green (additive).
2. **Migrate delu-md internals.** `Document::parse` (`blocks.rs:445-454`),
   `links`/`tags` (`links.rs:141-145`, `:213-217`), `frontmatter_get/set/key/remove`
   (`frontmatter.rs:272-448`), `frontmatter_get_list` (`list.rs:34-50`),
   `frontmatter_end` (`:416-427`), `text.rs:77`, and the relation writers
   (`relations.rs:28-627`) take `&NoteLayout`. Replace `strip_bom`+`shifted`
   (`:106-111`, `:39-42`) with absolute edits against `layout.bytes`. Replace
   `is_crlf`/`normalize_eol` (`blocks.rs:438-441`, `:741-743`) with `neighbour_eol`.
   **Delete** `frontmatter::body_start` (`:94-96`), `Layout` (`:27-37`), and
   `detect_eol` (`:49-54`). `cargo test -p delu-md` → green.
3. **Migrate delu-sync.** `split` (`markdown.rs:115-146`) and
   `frontmatter::merge` (`frontmatter.rs:150-204`) take `&NoteLayout`; delete the
   `Fm` reconstruction from `f.range` (`markdown.rs:125-130`), the `crlf` heuristic
   (`:89-92`), the LF-normalisation post-pass (`:93-101`), `with_eol`'s note-wide
   `eol` parameter (`:132-137`), and `format!("---{eol}{body}---")` (`:203`). Fix
   FINDING A using `ours_layout.front_matter.open_eol` + verbatim key lines.
   `cargo test -p delu-sync` → green (existing `merge.rs` tests still pass).
4. **Migrate delu-doc.** `front_matter` (`markdown.rs:1092-1100`), `parse_file`
   (`:1811-1834`), `preserve` (`:2054-2247`), `write_file_with` (`:1969-2048`),
   `front_with_title`/`full_title` (`:1842-1951`), `store::serialize_with_copies`
   (`store.rs:3585-3672`), `store::front_matter_of` (`:6022-6030`),
   `store::write_doc_against` (`:5747-5804`), `merge_file::write`
   (`merge_file.rs:93-107`) take `&NoteLayout`. Remove `line_ending`
   (`markdown.rs:1861-1865`) and the `preserve` LF↔CRLF round-trip
   (`:2056-2057`, `:2243-2245`). **Stop dropping the BOM** in `merge_file.rs:97`
   (owner confirmation §8.3). `cargo test -p delu-doc` → green.
5. **delu-git.** `merge_trees` (`merge.rs:164`) needs no offset change — it only calls
   `merge_markdown`. Keep `text()` (`:68-70`) as the UTF-16 refusal boundary. Add the
   refusal test (§6). `cargo test -p delu-git` → green.
6. **delu-git / app callers / remaining tests.** Confirm the public string signatures
   `frontmatter_get/set/remove/key/get_list`, `front_matter`, `front_matter_of`,
   `write_file` are unchanged so the §4.7 app callers need no edits. Update
   `crates/delu-doc/tests/bom_matrix.rs` and add the new test files (§6).
7. **Clean cutover (no shims).** Delete the old helpers: `frontmatter_end`
   (`frontmatter.rs:416-427`), `frontmatter::body_start`, `Layout`, `detect_eol`,
   `is_crlf`, `normalize_eol`, `line_ending`, `strip_bom`/`shifted`, `with_eol`'s
   `eol` arg, `Fm` in delu-sync if it becomes a thin alias, and
   `delu-sync/src/markdown.rs`'s `crlf`/`lf` closures. Remove the now-obsolete
   "a BOM is dropped" comment (`merge_file.rs:92`) and "dominant line ending" comments.
   No compatibility aliases, no re-exports of old names, no `#[deprecated]` shims
   (AGENTS.md "Default clean cutover").
8. **Final scoped verification.** `cargo clippy -p delu-md -p delu-sync -p delu-doc
   -p delu-git --all-targets -- -D warnings`, `cargo test -p delu-md -p delu-sync
   -p delu-doc -p delu-git`, and `cargo xtask core-wasm build` (core crates must still
   build for wasm32; the new types are plain data, no threads/time/fs/randomness).
   Whole-workspace runs are the owner's, on main.

---

## 6. Test plan

### 6.1 Generator (hand-rolled, no new dependency)

`proptest` is **not** a declared dependency of any `delu-*` crate: no
`crates/*/Cargo.toml` or `apps/*/Cargo.toml` lists it. The only declaration is the
vendored `gpui`'s optional dependency (`vendor/gpui/crates/gpui/Cargo.toml:104`, enabled
by a feature at `:27`), so `proptest 1.12.0` sits in `Cargo.lock:5658` only through
`gpui` (`Cargo.lock:2815`). Using it would
require adding a new `[dev-dependencies]` entry to four crates — a new dependency
review per `CONSTITUTION.md` Article 6 and a binary/wasm delta per Article 1. **Decision:
a small hand-rolled deterministic generator**, no new dependency. It is a ~40-line
`mod gen` duplicated in each test crate (intentionally: no shipped code, no feature
flag, no cross-crate test helper, minimal footprint).

`gen::note(seed: u64) -> Case` produces, from a deterministic seed, a `base` note plus
two **divergent** edits `ours`/`theirs` and the independent expected `want`. Dimensions
(all crossed):

- `bom ∈ {none, UTF-8}`; `mid_feef ∈ {false, true}` (a U+FEFF at a non-zero offset in
  the body); `utf16_bom ∈ {false, true}` (bytes `FF FE…`, invalid UTF-8 → refusal).
- `fm ∈ {None, Empty, Normal, Only}` (the four `bom_matrix.rs:12-17` variants).
- `eol ∈ {Lf, Crlf, MixedFmLfBodyCrlf, MixedFmCrlfBodyLf, MixedBodyLines}`.
  `MixedFmLfBodyCrlf` is the FINDING A scenario.
- `trailing_eol ∈ {false, true}`; `only_front_matter ∈ {false, true}`.
- `head_edit ∈ {none, ours, theirs, both}`, `body_edit ∈ {none, ours, theirs, both}`
  (at least one of them `both` for a divergent merge), with key edits on `title` /
  `status` and body edits on `One.` / `Two.` and a `[[Target]]` link for relink.

**Non-vacuity (must assert, not assume):**
- For every merge case assert `base != ours`, `ours != theirs`, `theirs != base`, and
  `want != ours`, `want != theirs`. This proves `merge_markdown` did not take the
  `:83-88` early return. This is exactly what `bom_matrix.rs` §FINDING B omits.
- `Fm::None` cases **must carry a body with divergent edits** (unlike
  `bom_matrix.rs:111-113`): assert `gen::note` yields a non-empty body whose edits
  change bytes, and assert the merged output differs from both sides. This proves
  `split` (`markdown.rs:115-146`) and the `body_start = bom_len` fix (`:124`) are reached.
- The "second merge" is a **genuinely divergent** merge of an already-merged note
  (`merge(merged, ours2, theirs2)` with `ours2 != theirs2 != merged`), not
  `merge(merged, merged, merged)` (`bom_matrix.rs:251`). Assert `ours2 != theirs2`.
- `frontmatter_set` cases assert `set == expected_composition(base)` (full bytes), not
  just BOM/fence count (`bom_matrix.rs:260-271`).
- Each test prints/asserts the case name so a failing seed is reproducible.

### 6.2 Property loop (hand-rolled)

Loop over e.g. 4096 deterministic seeds (plus the full explicit cross-product of the
small dimensions) and assert, for the applicable operation:

1. **BOM count preserved**: `boms(out) == boms(in)`; `== 1` when `bom`, `== 0` when
   not (`bom_matrix.rs:133-135`).
2. **BOM comes first**: `out.starts_with('\u{feff}')` iff `bom`; no second U+FEFF at
   byte 0 (`bom_matrix.rs:144-158`).
3. **Fences appear exactly once**: opening `---` once and closing `---`/`...` once,
   counted from `layout.front_matter`, not by substring (`bom_matrix.rs:137-142`).
4. **Unedited bytes identical**: `out[..E.start] == in[..E.start]` and
   `out[E.end+delta..] == in[E.end..]` (§4.0), plus full `assert_eq!(out, want)` for
   the explicit matrix.
5. **`merge(x, x, x) == x`** for every generated `x`.
6. **Idempotent and never compound**: `merge(merged, merged, merged) == merged`; three
   successive divergent merges keep one BOM and one fence pair; no byte appears twice.
7. **set → get round-trip**: `frontmatter_get(frontmatter_set(x,k,v), k) == Some(v)`
   for all `x`, `k`, `v` (including quoted/special values, `features.rs:239-258`).
8. **remove(set(x)) == x when the key was absent** (byte-for-byte, including EOLs and
   the BOM), for an `x` with no front matter and for an `x` whose front matter had
   other content. An `x` with an empty block is the documented exception: the result is
   `x` without the empty block (§8.6). Test all three shapes explicitly.
9. **Mid-file U+FEFF** preserved at the same absolute offset through merge, set,
   remove, relink, parse, save.
10. **UTF-16 BOM refused**: `String::from_utf8` returns `Err`
    (`delu-git/src/merge.rs:68-70`), `text()` is `None`, git merge produces a conflict
    copy (`:169-176`), and no note text is written.
11. **Mixed EOL**: opening fence, closing fence, every key line, every body line keep
    their own EOL byte-for-byte (the §3.4 example, both directions).
12. **`frontmatter_get`, `frontmatter_key`, `frontmatter_get_list`, `frontmatter_end`,
    relation writers** (`frontmatter_link_add/remove`, `add_relation/remove_relation`,
    `frontmatter_links`) covered with BOM and with mixed EOL; `edit.undo(apply(x)) == x`.
13. **`split` reached for `Fm::None`** (non-vacuity above) and BOM-no-FM divergence
    keeps exactly one BOM (`merge.rs:277-290` already covers this focused case; keep it).

### 6.3 Exact test files

| File | Covers |
|---|---|
| `crates/delu-md/tests/envelope.rs` (**new**) | `locate`/`NoteLayout` invariants (§1.4), get/set/remove/key/get_list, `frontmatter_end` → `front_matter_end`, `links`/`tags`, relation writers, mid-file U+FEFF, UTF-16 refusal at the `&str` boundary, mixed EOL, property loop, `mod gen` |
| `crates/delu-sync/tests/envelope_merge.rs` (**new**) | `merge_markdown`, `split`, `frontmatter::merge`; `Fm::None` reaches `split`; divergent second merge (no compounding); `merge(x,x,x)==x`; FINDING A mixed-EOL key merge; `mod gen` |
| `crates/delu-doc/tests/bom_matrix.rs` (**rewrite in place**) | relink, `parse_file`/`write_file`/`write_file_with`/`preserve`/`store.save_editor`, `front_with_title`/`full_title`, title-key paths; replace the 96 vacuous cases with the non-vacuous generated matrix; add `frontmatter_set` byte-identity; `mod gen`. Keep the real `Lib`/relink/save harness (`:178-216`, `:294-363`) |
| `crates/delu-git/tests/envelope.rs` (**new**) | `merge_trees` path (`merge.rs:164`), `text()` UTF-16 refusal (`:68-70`, `:143-146`), BOM preserved through the git three-way merge, conflict-copy behaviour; `mod gen` |
| `crates/delu-sync/tests/merge.rs` (keep) | existing focused tests: `mixed_line_endings_follow_ours` (`:190`), key/list merges (`:220-252`), BOM+FM byte-exact (`:255-275`), BOM-no-FM (`:277-290`) |
| `crates/delu-md/tests/features.rs`, `roundtrip.rs` (keep) | frontmatter range (`:143-144`, `:158-159`, `roundtrip.rs:26-33`), get/set round-trip (`:163-205`), BOM-created-frontmatter (`:209-238`) |
| `crates/delu-doc/tests/relink_wiki.rs` (keep) | line endings + front matter (`:79-80`), BOM + front-matter links (`:498-500`) |
| `crates/delu-voice/src/file.rs:193` (keep) | inserted-line EOL test |

The `mod gen` is intentionally duplicated in the four new/rewritten files rather than
shared as a dev-dependency or a `delu-md` test-support feature, per §6.1.

---

## 7. Out of scope

- **DocxXML (`.xml`) files** and `docxml::serialize` (`store.rs:3597`, `:3599`): a
  different format, out of the `[BOM?][FM?][body]` model.
- **YAML semantic parsing** of front-matter *values*: edits are string splices
  (`frontmatter.rs:1` "edit single keys by string splice"); `saphyr` is not involved.
  Key ordering, comments and quoting style are preserved as bytes.
- **A plural `frontmatter_keys()` API** and any change to YAML scalar/list semantics.
- **The `title:` / `delu-title:` product policy** (`FORMAT.md:9-11`,
  `front_with_title`): this spec fixes only its byte/offset/EOL handling, not which key
  Delu owns.
- **AI / reader / graph behaviour**: the AI never writes note text
  (`CONSTITUTION.md` Article 5); `add_relation` is unchanged in intent. Prompt, schema,
  budget and tier changes are unrelated.
- **UTF-16 / non-UTF-8 decoding**, CRDT (`loro`), annotation sidecars, the git
  binary/text classification beyond `text()`, and conflict-resolution UX.
- **Normalising a user's existing mixed-EOL note** to one style: explicitly forbidden
  by §3. Only newly created lines may choose an EOL.
- **Whole-workspace test / clippy / release runs**: per `AGENTS.md`, those are the
  owner's on main.

## 8. Owner decisions

All five were decided by the owner on 5 Dec 2026. They are binding for the
implementation; the notes below keep the reasoning of each.

1. **UTF-16 refusal UX: Decided — refuse, with an explicit warning.** A non-UTF-8
   `.md` is never rewritten, and the user always sees a small, non-blocking warning:
   "Not UTF-8 — left untouched" on that file's row, or once as a toast when sync or
   open meets it. Never silent: silence looks like data loss, and a file the user can
   see but the app will not touch must say why. The refusal path stays as §2 describes
   (git keeps the conflict copy; no decode, no partial merge, no write). The surfaces
   (row, toast, open dialog, sync report) are designed in
   [docs/design/non-utf8-warning.md](../design/non-utf8-warning.md).
2. **Generator: Decided — hand-rolled.** §6.1 keeps the ~40-line deterministic `mod gen`
   duplicated in the test files. `proptest` would be a new dev-dependency for four crates
   (Article 6 review plus a binary/wasm delta note) for no coverage this generator does
   not give. No proptest dependency is added.
3. **`merge_file::write`: Decided — preserve the BOM.** §4.2 / §5 step 4 stops dropping
   the BOM (`merge_file.rs:97`, comment at `:92`). The owner accepts the behaviour change
   to this legacy doc-level merge: under this model dropping the BOM is a bug.
4. **`front_matter()` blank-line folding: Decided — keep it as product behaviour.**
   `delu-doc/src/markdown.rs:1098-1099` folds leading blank body lines into the returned
   "front" string. This is intentional, not a latent bug. §4.6 keeps it and names the
   offset (`FrontMatterEnd`) that starts the body; no behaviour change in this pass.
5. **Delete `delu_md::frontmatter_end`: Decided — clean cutover, no shim.** §5 step 7
   deletes the public `delu_md::frontmatter_end` (`frontmatter.rs:416-427`) in favour of
   `layout.front_matter_end()`. All in-repo callers are listed in §4.7 and migrate in
   step 4; there are no external consumers. Per AGENTS.md "Default clean cutover" no
   alias, re-export or `#[deprecated]` shim is kept.
6. **`frontmatter_remove` and a bare block: Decided.** When the removed key was the
   block's only content — nothing remains between the fences except blank lines —
   `remove` deletes the whole front-matter block, both fences included, plus the EOL
   after the closing fence. The BOM stays at byte 0 and the body bytes stay verbatim.
   In every other case `remove` deletes exactly the key's line(s) and their EOL bytes
   and keeps every other byte. Rationale: removing the last property in the UI must
   return a note to no front matter, not leave a stray `---`/`---`; delu-doc already
   treats a bare block as noise (`front_with_title`). The documented consequence is
   that an `x` which already had an empty block loses that block, which holds no data
   (§6.2.8).
