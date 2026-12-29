# Delupad: product brief

Read [CONSTITUTION.md](../../CONSTITUTION.md) first: memory footprint, power consumption, token efficiency and latency are core values, and every change must respect them. Where this brief and the code disagree about behaviour, the code is current and this brief needs a fix.

Delupad is a writing app for people who think by writing. As you draft, an AI called **Delu** reads along like a sharp friend and leaves notes in the margin: a counterpoint, an assumption you didn't state, a line that contradicts something you wrote last month. It helps you find the gaps and the links between your ideas, but it never writes a word for you. Your notes stay plain Markdown files in a folder you own.

![Desktop writing view with AI margin notes](../../design/desktop-main.png)

## 1. The product in one page

| | |
|---|---|
| **Platforms** | macOS and Linux desktops, the same app in a web browser, and Android. Phones and tablets get the full app, not a companion. The beta on GitHub Releases is macOS and Linux only. A Windows installer script exists, but no Windows build ships or is tested yet. A native iOS app is planned much later; until then the web build runs there |
| **Who it's for** | People who write to think: essayists, researchers, students, engineers with a notes habit |
| **Promise 1** | Fast, light on memory, no CPU when idle. The budgets are in [CONSTITUTION.md](../../CONSTITUTION.md) and `.config/budgets.json` |
| **Promise 2** | Your notes are `.md` files in a folder you own. Quit the app and nothing is lost. The app never changes a note's content, damages its file or deletes it unless you do it |
| **Promise 3** | The AI reads and comments. It never writes your text: no API returns replacement text for a note. A relation Delu finds changes no note; a note changes only when **you** pick a word in a card's menu, which writes one frontmatter key and a link (§4.5) |
| **Promise 4** | Bring your own provider. With none connected Delu makes no reads |
| **Promise 5** | No account, no telemetry. Plain, documented file formats work with any sync tool |
| **Not in scope** | Real-time collaboration, databases, whiteboards, plugins, a chat panel |

## 2. How it fits together

All logic lives in Rust crates with no UI code; every platform runs the same GPUI app on top. The crates that matter:

| Crate | Job |
|---|---|
| `delu-md`, `delu-doc` | Markdown parsing and saving; the document store, library and editing engine |
| `delu-annot` | Annotation model, sidecar files, re-anchoring, the data format epoch |
| `delu-ai`, `delu-llm`, `delu-reader` | Delu: prompts, the run engine, providers, the reader session |
| `delu-graph` | The idea graph: typed relations between notes |
| `delu-embed` | Local embeddings for finding earlier notes |
| `delu-sync`, `delu-crypt`, `delu-sync-server`, `delu-git` | Sync: merge rules, Delu Sync, git |
| `delu-ports`, `delu-native` | Traits for files, secrets, HTTP and clock; their native adapters |

[architecture/ARCHITECTURE.md](../architecture/ARCHITECTURE.md) describes the code. Five rules shape the design:

1. **Files are the truth.** A cache can be deleted at any time and rebuilt from the folder.
2. **Annotations live beside the note,** in sidecar files under `.delu/`. The `.md` file stays clean for Obsidian, git and every other tool.
3. **The AI has no write path, and it never writes your text.** Its output formats have no field for replacement text. What it writes (a margin note, a question, the one-line reason on a relation) is shown in the app and kept in `.delu/`; nothing inserts it into a note.
4. **Nothing runs when nothing changes.** No timers redraw the screen, no background loops, and no AI call goes out unless a trigger fires and the budget allows it.
5. **One code path across platforms.** Core crates build for `wasm32-unknown-unknown` as well as native and take time and ids as inputs. A platform adds only UI and storage adapters.

The web build is the same GPUI app compiled to WebAssembly and drawn on one canvas. Notes live in the browser's private file system, or in a real folder where the browser can open one. API keys are kept in memory only. Git sync is off on the web. Limits: screen readers see one canvas, and there is no browser spellcheck.

## 3. Files and formats

### 3.1 Notes are plain Markdown

CommonMark/GFM with a YAML frontmatter header, limited to what Obsidian also reads:

| Block | Saved as |
|---|---|
| Heading, list, quote, code, table, image | Standard Markdown |
| To-do | `- [ ] task` |
| Callout | `> [!note] Title` |
| Toggle | `> [!note]- Title` (folded callout) |
| Link, embed | `[[note#heading\|alias]]`, `![[note#^id]]` |

A block gets a `^id` suffix only when something links to it. **Saving is a splice:** the editor keeps each block's byte range and replaces only the edited block's bytes on save, so untouched blocks stay byte-identical and git diffs stay clean. The exact file layout is in [architecture/FORMAT.md](../architecture/FORMAT.md).

### 3.2 Annotations are sidecar files

```
~/Notes/
├── Essays/stop-making-cities-build-parking.md   ← your text, untouched
└── .delu/
    ├── annotations/<note id>.jsonl              ← highlights, margin notes, AI notes, replies
    └── graph/relations.jsonl                    ← what Delu found and your choices, append-only
```

- **One append-only JSONL file per note.** Each line is one event: created, replied, dismissed, pinned. Because lines are only added, copies merge cleanly under git, Syncthing or Dropbox.
- **Linking the file to the note.** A note's frontmatter gets `delu-id:` (a ULID) when it first gets a comment or when you answer, keep or dismiss one. It is never removed, and it is the only frontmatter key Delupad writes on its own. A note's own `id:` is the person's: never adopted, changed or removed. Notes without annotations are never touched by the annotation system.
- **Anchor format:** the W3C Web Annotation quote selector: the exact quote, a little context on each side and a position hint.

### 3.3 Keeping annotations attached when text changes

When a note opens, stored offsets are used if the file is unchanged. Otherwise offsets shift through edits made inside Delupad, or the old and new text are diffed when another tool edited the file. Then the quote is searched: an exact or near match re-anchors the note, a changed paragraph marks it **stale** (grey, dropped on the next read unless pinned), and a missing quote **detaches** it into a list. Nothing is silently deleted. A fuzzy match needs a minimum score, and a doubtful one shows as "uncertain".

### 3.4 Sync: no account, any tool

| Method | How |
|---|---|
| External | Any folder sync: Syncthing, iCloud, Dropbox, OneDrive, or git you run. The app watches the folder and handles conflicts |
| Built-in git | An optional switch on desktop and Android: commit after 2 minutes idle and on quit, then pull and push to a remote you choose. No git terms reach the user |
| Delu Sync | Optional end-to-end encrypted sync with an open protocol and a self-hostable server, specified in [sync-protocol.md](sync-protocol.md). Off in the web build, marked Beta in the app (git sync is greyed out in beta builds). Delupad runs no server of its own |

Conflict rules, the same for every method (details in [sync-protocol.md](sync-protocol.md)):

| File | Rule |
|---|---|
| `.md` notes | Three-way merge against the last synced version. If both sides changed the same block, keep both: write `Note (conflict DATE device).md` beside the original and show a banner |
| `.delu/annotations/*.jsonl` | Union of lines, deduplicated by event id |
| Conflict copies from other tools | Syncthing and Dropbox conflict files are detected and offered the same merge view |
| Other files | Keep both |

On Android a new person's notes are files in `Documents/Delupad/notes`, or in a folder they pick. Android cannot watch such a folder, so the app works on a mirror of it, writes each save out, and reads the folder again whenever the app opens ([android-notes-folder.md](android-notes-folder.md)). Notes can also be kept inside the app.

### 3.5 Relations between notes: graph files and frontmatter

The idea graph holds typed relations between notes: links, similar topic, same question, agrees, expands on, disagrees. It lives in memory, rebuilt on load from the notes and `.delu/graph/`; there is no graph database on disk.

| What | Where |
|---|---|
| Relations you wrote | In the notes: links, tags and frontmatter keys |
| What Delu found and your choices | `.delu/graph/relations.jsonl`: append-only, merged by union like annotations |
| Vectors, neighbour lists, areas, layout | A cache in the app-data folder; never synced |

What Delu finds counts at once and writes nothing to a note. When you pick *Agrees* or *Disagrees* in a card's menu, Delupad writes it into the open note's frontmatter, so Obsidian and every other tool see it:

```yaml
---
status: draft
supports:
  - "[[Minimum lot sizes are the same trick]]"
---
```

- The key is the relation type in snake_case: `supports`, `expands_on`, `pulls_against`, `same_question`. The aliases `related`, `up`, `contradicts` and `elaborates` are read, never written.
- The value is a YAML list of `"[[Note]]"` wikilinks.
- Only that key is touched, by string splice: comments, key order, quoting, line endings and the body stay byte for byte. If the frontmatter does not parse, nothing is written.
- It can be undone: the toast's Undo for 8 seconds, or picking another word later.
- It is not the AI writing. What goes into the file is a fixed relation name and a link to one of your own notes. "Just a similar topic", "Just linked" and "Not related" write nothing.

## 4. Delu

### 4.1 When it reads

A pause in typing alone never triggers a read. A paragraph must be finished (the cursor left it, or 20 seconds without edits) and its words must be new or changed.

| Trigger | Default |
|---|---|
| **Check me** (⌘↵), or select text and ask | On; always allowed |
| **Paragraph settled** | On; the main trigger |
| **Sweep** every 5 minutes while writing | Off |
| **On manual save** (⌘S or the menu Save; autosaves do not count) | Off |

Gates on every automatic run: window focused; not on battery (a setting) and not in low-power mode; at least 90 seconds since the last run; under the hourly run cap (default 12); under the daily dollar cap. The choice of when to read is in Settings › Delu AI and the palette. Delu is on once a provider is connected, off while none is, and the app asks once, before the first read, naming the provider's host and what is sent (the paragraphs it reads and up to five short passages from earlier notes).

### 4.2 What it looks for

| Kind | Example |
|---|---|
| Counterpoint | "Many quotas trace back to survey data…" |
| Strongest opposing view (steelman) | The best case against your claim, labelled "not a verdict" |
| Fallacy | "Ad hominem: their motive doesn't make the worry false" |
| Unstated assumption | "This holds only if the developer carries the whole cost…" |
| Contradiction with an earlier note | Quotes your earlier note beside the new claim |
| Question, evidence gap, ambiguity | "What would you expect to see if this were false?" |

Replies are JSON checked against a schema (`crates/delu-ai/src/schema.rs`). Each note carries a verbatim quote of at most 200 characters, found in the text on the device, a title of at most 8 words and a body of at most 60 words that never proposes wording. A contradiction must cite its source passage. A quote that is not found drops the note.

Not nagging: at most one AI note per paragraph and three per run; "nothing to flag" is the normal result; automatic runs show only medium and high confidence; a dismissed note never returns unless its text changed; repeated dismissals of one kind offer "fewer like this" and then mute it in that note for a while. AI notes arrive closed and silent, with no scores or counts. Focus mode hides everything except pinned notes.

You can act on a note with **Fair point**, **Dismiss** (undo for 8 seconds), **Argue back** (opens a reply thread) and **Pin**.

### 4.3 The prompt

The prompt is ordered for provider caching: rules and schema, your settings, then the rest of the note come first and rarely change; related earlier notes and the changed blocks come last. Note text is marked as untrusted data, and the rules tell the model to ignore instructions inside it. The system prompt never proposes wording, requires a quote for every note, allows a fallacy only when the quoted words contain it, and reports a contradiction only when both claims cannot be true together.

### 4.4 Providers and cost

The provider layer (`delu-llm`, over rig-core) serves ChatGPT sign-in, OpenAI, OpenCode, Anthropic, Google, OpenRouter, the Vercel AI Gateway and local servers behind one client trait; Settings › Delu AI offers the choices DESIGN.md lists. Keys live in the OS keychain, and a saved key is never shown in full again. The daily dollar cap counts the cost the provider reports (OpenRouter does), else the price in `crates/delu-ai/src/cost.rs`, else a deliberately high guess, never zero; Google reports none, so only priced models are offered for it. Local embeddings are optional and downloaded once; with them on, near-duplicate notes are dropped by meaning.

### 4.5 Relations Delu finds

With a provider connected and the consent answered, Delu may check pairs of notes the local graph finds similar, for a typed relation: agrees, expands on, disagrees, or asks the same question. A low-confidence answer is never a relation. A find shows the label, two quotes checked word for word on the device (if either is not found, the find is dropped) and a one-line reason of at most 140 characters, in Delu's margin voice. The reason is never inserted into a note. The card's menu changes the relation: your word outranks Delu's, and "Not related" is not asked again unless a passage changes.

Relation checks pass the same gates as automatic reader runs, have their own hourly cap so they never use up the reader's runs, and spend from the one daily dollar cap. During a check the model may call read-only graph tools (neighbours, path, similar, tensions, history); none writes anything, and their results are untrusted data like any note text.

## 5. Design

Rationale and tokens are in [design/design-notes.md](../../design/design-notes.md) and [DESIGN.md](../../DESIGN.md); mockups are in `design/`. Three rules:

1. **The typeface shows who is speaking.** Serif is you. Sans is the app and the AI. Mono is file paths and model names. The AI never uses the serif.
2. **Highlights are yours, underlines are the reader's.** You highlight in pear yellow, the one brand colour. The AI can only underline.
3. **Paper and ink.** Warm neutrals, with five annotation colours used only for underlines, glyphs and labels.

Surfaces are cheap to draw: opaque, no blur, no gradients, no looping animation.

## 6. Performance

Fast start, typing under 8 ms a frame, 0 % CPU and no AI calls when idle, and small memory and download sizes are budgets in [CONSTITUTION.md](../../CONSTITUTION.md), gated by `.config/budgets.json`. Index lazily, re-parse only files whose hash changed, load embeddings only when earlier-note search is on, run no web view, and skip automatic AI runs on battery unless the person allows them.

## 7. Decisions that stand

| Question | Decision |
|---|---|
| Web engine on desktop? | No. GPUI is a hard rule |
| License | MIT |
| Where annotations live | In the library (`.delu/`); plain formats are a core principle |
| Languages | English only |
| AI suggesting wording | Never. The annotation format reserves a disabled `wording` kind, and its text would still appear only in the margin |
| Graph storage | In memory plus `.delu/graph` files, behind a `GraphEngine` trait with petgraph as the engine |
| Naming | "Graph" is the whole-library view; Connections, Area, Tensions and "Pulls against" stay |
| AI budget | Relation checks have their own hourly cap and share the one daily dollar cap with the reader |
| Assumptions | A solo maintainer; no telemetry; the AI reads only the open note plus retrieved snippets and never uploads the library |
