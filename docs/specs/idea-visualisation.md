# Idea visualisation: concept spec

*Written 4 Dec 2026. Status: concept, for the owner's review. Research and sources: [research-idea-visualisation.md](../research/research-idea-visualisation.md). Builds on [BRIEF.md](../BRIEF.md) (phase 6, "idea graph"), [embeddings.md](../embeddings.md) and [design-notes.md](../../design/design-notes.md).*

---

## 1. The problem

People who write to think pile up notes faster than they reread them. Links help, but only the links they remembered to make. Three things go missing:

1. **Forgotten neighbours.** A note from March says almost the same thing as today's draft, and nothing connects them.
2. **Quiet disagreements.** Two notes, months apart, pull against each other. The writer never sees them side by side.
3. **The shape of their thinking.** Which topics are dense, which are thin, which ideas sit alone, and which questions keep coming back.

Obsidian answers this with a graph view. Users report the same pattern for five years: the global graph is a "pretty but useless hairball", and the local graph, the backlinks list and typed views are what they actually use (research §1). Nobody reports reading an insight off a force-directed picture of a whole vault.

### Jobs to be done

| When I… | I want to… | So that… |
|---|---|---|
| am writing a paragraph | see which earlier notes it touches, and how | I build on my own thinking instead of repeating it |
| am about to publish | see every note that pulls against this one, with the two passages side by side | I resolve or own the tension before a reader finds it |
| open my library after a month away | see the few areas I've been thinking about, named in my own words | I know where to pick up |
| wonder why two notes feel related | see the chain of passages that connects them | I can trust the link, or reject it |
| keep asking the same question in different notes | see those questions together | I notice it's a real question and give it a note of its own |
| tidy my vault | find orphans, near-duplicates and notes that bridge two topics | I link, merge or archive with intent |

---

## 2. The concept in one paragraph

Delu builds a **typed graph of your ideas on your device**: every note is a node, and every relationship has a type, a direction, a source and evidence. Some relationships you wrote (links, tags, citations). Some Delu computes (similar meaning, the same question asked twice). Some come from the second reader (contradictions now, supports and elaborates later). Every edge can answer "why?" with **verbatim quotes from your own notes**, never with words the AI wrote for you. You see the graph first as a **Connections list** beside the note you're writing, then as a small **local graph** whose layout means something (agreement to the west, tension to the east), and only when you ask, as a **Map** of the whole library, grouped into areas named with your own note titles. The view that matters most is **Tensions**: pairs of your own passages that can't both be true, side by side.

---

## 3. Principles

1. **It never writes your text.** No API returns text for a note. Every label is your words: a note title, a quoted passage, or keywords taken from your notes. Confirming a relation writes nothing into the `.md` file. Relations live in `.delu/`.
2. **It earns its pixels.** A view ships only if it answers a job in §1. Lists come first; the picture comes second. The global map opens on your current note, not on a hairball. Position always means something, or the view says that it doesn't.
3. **Calm.** Nothing pulses, nothing loops, and nothing appears unasked. The layout settles once and stays put. The map uses no CPU when you aren't touching it. New relations arrive silently, as a count, like margin notes.
4. **Typed and honest.** Every edge says what kind it is, where it came from (you, Delu, or the reader) and how sure it is. What you wrote and what was computed never look the same.
5. **Local first.** v1 runs fully on the device, with no network and no language model. The LLM is an opt-in layer for v2, and it is mocked until then.
6. **Same app everywhere.** Desktop, web, tablet and phone get every view. Phones get a list-first layout, not a cut-down feature.

---

## 4. Vocabulary (what the user sees)

| Term in the UI | Meaning |
|---|---|
| **Connections** | The typed relationships of one note, as a grouped list |
| **Local graph** | The same, drawn as a small picture around the note |
| **Map** | The whole library as a picture, grouped into areas |
| **Area** | A cluster of notes that connect to each other more than to the rest. Named by its most central note's title |
| **Tension** | A pair of passages from your notes that contradict each other |
| **Path** | The shortest chain of connections between two notes |
| **Loose notes** | Notes with no connection at all |

Relation names, as the user reads them:

| Type (data) | Label in UI | Source | Phase |
|---|---|---|---|
| `LINKS_TO` | links to / linked from | your `[[wikilinks]]` and Markdown links | v1 |
| `EMBEDS` | embeds | `![[…]]` | v1 |
| `TAGGED` | shares tag `#x` | your tags | v1 |
| `CITES` | cites / both cite | links to a source note, shared URLs and DOIs | v1 |
| `RELATES_TO` | related (your key) | frontmatter keys you map, e.g. `related:`, `up:` | v1 |
| `SIMILAR_TO` | similar | local embeddings | v1 |
| `SAME_QUESTION` | asks the same question | question sentences, local embeddings | v1 |
| `CONTRADICTS` | pulls against | second reader's contradiction notes (exists since phase 4); in v2 also pair checks | v1 (from reader), v2 (proactive) |
| `SUPPORTS` | backs up | your frontmatter key, or v2 LLM | v1 (yours), v2 |
| `ELABORATES` | expands on | your frontmatter key, or v2 LLM | v1 (yours), v2 |

---

## 5. Where it lives (entry points)

| Entry point | What it opens | Key |
|---|---|---|
| **Connections panel** in the right column, beside the margin notes (desktop, landscape tablet) | List of this note's connections, grouped by type, with a small local graph on top | Cmd+Shift+C toggles |
| **Status chip** in the top bar, after the reader status: "7 connections · 1 tension" | The Connections panel | |
| **"Linked here"** in the sidebar (existing) | Gains a "Show all connections" row at its foot | |
| **End of the note** on phones and portrait tablets (where "Linked here" already sits) | A Connections section; tap opens the Connections sheet | |
| **Contradiction margin note** (existing double plum underline) | Gains an action "See in map" (G) that opens Tensions focused on this pair | G |
| **Palette** (Cmd+K) | `> Open map`, `> Connections of this note`, `> Path from this note to…`, `> Tensions`, `> Loose notes`. A note row gets "open in map" with Shift+Enter | |
| **Map** as a full view (replaces the editor pane; the sidebar stays) | Map, centred on the current note | Cmd+Shift+G |
| **Library header** (phone) | A "Map" button beside search | |

The second reader does **not** get a new margin-note kind for connections. Margin notes are for objections. Connections are facts about the library, so they live in the panel and show as a count. This keeps the reader's "one note per paragraph" budget intact.

---

## 6. Screens and states

Sizes are logical px and follow design-notes §4 and §11. Every colour is an existing token. Type rules hold: serif (Newsreader) is the user's words, so every quoted passage is serif; sans (Bricolage) is the app; mono (Geist Mono) is paths, keywords, counts and scores.

### 6.1 Visual language of the graph

| Element | Light | Dark | Notes |
|---|---|---|---|
| Canvas | `--paper` | `--paper` | No grid, no gradient, no vignette |
| Note node | Disc, `--ink-3` fill, radius 3 to 9 px by `sqrt(degree)` | `--ink-3` | Hit area 24 px pointer, 48 px touch |
| Current or selected note | Disc 12 px, `--hl` fill, 1.5 px `--hl-edge` ring | same tokens | Pear means "yours, here" |
| Keyboard focus | 2 px `--focus` ring, 3 px outside the disc | | Never colour alone |
| Loose note | Hollow ring, 1 px `--rule-3` | | |
| Dimmed (outside focus) | `--rule-2` fill, edges `--rule` | | Showcase, not hide (research §1) |
| `LINKS_TO` edge | 1 px `--rule-2`; in focus 1.5 px `--ink-3` | | Arrowhead 5 px only in focus and local graph |
| `SIMILAR_TO` | 1 px dotted `--rule-3` (2 on, 3 off) | | Never drawn in the global view unless a note is focused |
| `SAME_QUESTION` | 1 px `--ink-3`, 16 px "?" glyph tile at the midpoint | | |
| `CITES` | 1 px `--ink-4`, quote-mark glyph tile at the target end | | |
| `SUPPORTS` | 1.5 px `--ink-2`, arrowhead | | |
| `ELABORATES` | 1.5 px dashed `--ink-3` (4 on, 3 off), arrowhead | | |
| `CONTRADICTS` | Double 1.5 px line in plum line colour (`#a53d9f` / `#dc82d4`), not-equal glyph tile at midpoint (20 px, plum tint) | | The only coloured edge. Reuses the contradiction kind from design-notes §3 |
| Proposed (not yet confirmed, v2) | Same style at `--ink-4`, glyph tile outlined | | |
| Area label | Bricolage 650, 13 px, `--ink-2`; below it up to 3 keywords in Geist Mono 11 `--ink-3`, "·" separated | | Placed at the area's centre, collision-culled |
| Note label | Bricolage 500, 12 px, `--ink-2`, max 28 characters with ellipsis | | Shown by the LOD rules in §6.10 |
| Count badge on a collapsed area | Geist Mono 11, `--ink-3`, on a `--paper-3` pill | | |

Annotation hues other than plum are not used on the graph. They mean "the reader's kind of objection", and reusing them for relation types would blur that.

### 6.2 Connections panel (desktop, wide class, light)

Right column, 340 wide, replacing the margin notes while open (the margin's underlines stay in the text; the glyph gutter returns). Top to bottom:

1. **Header**, 44 high: "Connections" (Bricolage 650, 14), count in mono ("12"), a segmented control "List · Graph" (List is default), a "Open in map" icon button (Cmd+Shift+G), close (Esc).
2. **Local graph**, 340 × 260, only in Graph mode (§6.3).
3. **Groups**, each a 32 px group header (Bricolage 600, 12, `--ink-3`, upper-case not used) and rows:
   - **Pulls against** (plum not-equal glyph). Each row is a card on `--well`: the other note's title (Bricolage 600, 13), date in mono, then two serif quotes, "This note:" and "Theirs:", each 2 lines max, 15 px Newsreader. Actions on hover or focus: Open (Enter), Open beside (Cmd+Enter), Dismiss (D).
   - **Same question**: title, then the two questions in serif.
   - **Backs up / Expands on** (v1 from your frontmatter keys; v2 from the reader).
   - **Links**: "Links to" and "Linked from" in one group, 36 px rows: title, a mono arrow (→ or ←), folder in mono.
   - **Similar**: rows with title, a meaning bar (40 × 3 px, `--ink-3` on `--rule`, length = score), and on expand the best matching passage pair in serif.
   - **Cites**: shared sources, "Both cite Shoup — The High Cost of Free Parking".
   - **Shares tags**: one row of tag chips (existing chip style), each with a count.
4. **Footer**, 28 high, mono 11: "found on this device · updated 2 min ago".

Empty groups are not shown. If the note has no connections at all, the panel says "No connections yet" and one line in sans: "Link a note with [[ or keep writing. Similar notes appear once earlier-note search is on." with a button "Turn on earlier-note search" if it's off.

### 6.3 Local graph (the compass)

Deterministic, no physics, so it never moves on its own. The current note sits in the centre. Neighbours sit by relation type:

| Direction | Relation | Why |
|---|---|---|
| **West** | backs up, expands on | agreement on the left |
| **East** | pulls against | tension on the right, in plum |
| **North** | same question | what this note is asking |
| **South** | links, linked from, cites, similar | context underneath |

Within a sector, nodes sit on rings: ring 1 at 72 px for direct neighbours, ring 2 at 128 px for depth 2 (off by default). Order within a sector is by strength, strongest nearest the axis. At most 7 nodes per sector; the rest fold into a "+5" count node that opens the list. Labels show for every ring-1 node. Four faint axis labels in mono 10 `--ink-4` at the edges ("agrees", "pulls against", "asks", "context") show only until the user has opened the local graph three times, then hide.

Sizes: 340 × 260 in the panel; full screen on the phone (§6.13); 480 × 480 in the Map's side panel.

### 6.4 Map: full view (desktop, wide class)

The editor pane becomes the map. The sidebar stays. Anatomy:

- **Top bar**, 44: breadcrumb "Map", then a scope chip "All notes ▾" (or a folder), a search field "Find a note" (220 wide), relation filter chips (§6.8), a layout switch "Links · Meaning" (Meaning is v1.1), and on the right "Tensions 3" and the overflow menu.
- **Canvas**, fills the pane, `--paper`.
- **Side panel**, 340, on the right, shown when a note is selected: title (Bricolage 650, 17), path in mono, word count and dates in mono, the local graph at 340 × 260, then the Connections groups as in §6.2. Buttons: "Open note" (Enter), "Focus" (Space), "Path from here" (P).
- **Zoom controls**, bottom right, 3 stacked 32 px buttons: +, −, "fit". Mono zoom level above them only while zooming.
- **Status strip**, 28: mono, "2,014 notes · 41 areas · 6,880 connections shown of 19,210 · on this device".

On open, the map centres on the current note at mid zoom with its neighbourhood in focus. "Fit" shows the whole library.

### 6.5 States of the Map

| State | What shows |
|---|---|
| **Earlier-note search off** | The map works from links, tags and citations only. A one-line notice above the canvas, `--paper-2` strip: "Similar notes and same questions need earlier-note search (30 MB, on this device)." Button "Turn on". Dismiss stores the choice |
| **Empty** (0 or 1 note) | Centred, max 360 wide: the spectacles icon, "Nothing to map yet", serif sample line is not used (no user text exists), sans line "Write a few notes and link them with [[. The map fills in as you go." |
| **Indexing** | The map draws what it has (links are instant). The status strip reads "Reading notes for meaning · 640 of 2,014" in mono. No spinner, no progress animation; the number changes at most once a second. Nodes whose meaning isn't known yet have no similar edges. Area labels appear when clustering finishes, all at once, with the 160 ms fade from design-notes §6 |
| **Layout settling** | Only on the first open after a large change. Nodes move for at most 1.5 s, then stop. Reduced motion: no movement; the final layout appears at once |
| **On battery** | No re-layout. New notes appear at the centre of their neighbours. Status strip adds "layout paused on battery · Tidy" (Tidy runs it once) |
| **Error** | If the meaning index fails to load, the map falls back to links and says so in the strip: "Similar notes unavailable: model didn't load". Never a modal |

### 6.6 A 10-note library

Everything fits. No areas (areas need at least 12 notes and 2 clusters of 3). Every node is labelled. Every edge type in the filter is drawn. Layout is the force layout, fit to the pane with 72 px margins. If 3 or more notes are loose, they line up along the bottom edge in a row titled "Loose notes" (mono 11), so they read as a list, not as scattered dots.

### 6.7 A 2,000-note library and the hairball-avoidance state

Default view at "fit" zoom:

- Notes are grouped into **areas**. At far zoom each area draws as one disc (radius by `sqrt(size)`, `--paper-3` fill, `--rule-2` 1 px ring) with its label and count. Edges between areas are aggregated into one line per pair, 1 to 3 px by count, `--rule-2`. Contradictions between areas draw as one plum double line with a count on its glyph tile.
- Zooming in past an area's threshold (its disc reaches 160 px wide) replaces the disc with its notes. Labels appear by the LOD rules in §6.10.
- Similar edges are never drawn globally; they appear only around a focused note.

**Hairball guard.** If the drawn edge count in view would exceed 4 × the drawn node count, or 3,000, the map does not draw them all. It shows edges only between areas, plus all edges of the focused note, and the status strip says "Showing area links only · Show all" (mono, the last two words a text button). "Show all" draws everything at 1 px `--rule` until the next zoom. This is the designed state for large libraries, not an error.

### 6.8 Filters by relation type

A row of chips in the Map top bar and in the Connections header overflow: "Links", "Similar", "Same question", "Cites", "Tags", "Backs up", "Expands on", "Pulls against". Each chip carries its line sample (a 16 px stroke in the edge style) so the chip doubles as the legend. Chip style is the existing frontmatter chip; on is `--ink` text on `--paper-3`, off is `--ink-3` on `--paper` with `--rule-2` border. Keys 1 to 8 toggle them in order. A "Only tensions" preset (key T) turns everything off except Pulls against and dims notes with no tension.

The status strip always says what a filter hides: "Similar hidden" or "3 types hidden". (Reflect users lost trust when a graph silently missed notes; research §1.)

Filters by scope: a folder, a tag (`#` prefix in the search field), or "edited in the last 30 days". Saved views ("perspectives" in Neo4j Bloom terms) are v1.1.

### 6.9 Focus and neighbourhood view

Selecting a note (click, Enter, or tap) focuses it:

- The note gets the pear fill. Its depth-1 neighbours keep full colour and labels. Everything else dims to `--rule-2` (it stays in place, for context).
- Depth control in the side panel: "1 · 2 · 3" (keys [ and ] step it).
- Space re-centres the camera on the focused note in 160 ms (instant with reduced motion).
- Hovering or keyboard-focusing an edge shows a peek card (popover, 320 wide, one shadow): the relation label in sans, the two quotes in serif with their note titles in mono, the source ("from your link", "found by meaning, 0.62", "from the second reader, 14 Mar"), and for derived edges "Not related" (D) and, in v2, "Confirm" (A).

### 6.10 Level of detail

| Zoom (px per layout unit) | Draws |
|---|---|
| Far (areas under 160 px wide) | Area discs, area labels, aggregated area links, tension lines between areas |
| Mid | Note dots, labels for notes with radius ≥ 6 px or degree in the top 5 % of the view, one label per 120 × 32 px screen cell, the focused neighbourhood always labelled |
| Near | All labels that fit without overlap, edge glyph tiles, arrowheads |

Labels never overlap: a screen grid keeps one label per cell, ranked by focus, then degree, then recency. At most 80 labels are drawn per frame.

### 6.11 Path between two notes

From the side panel's "Path from here" (P), then pick a second note by clicking it or by typing in the search field:

- On the map, the path's nodes and edges draw in `--ink`, 2 px, everything else dims.
- The side panel becomes a **vertical chain**: each step is a note title (Bricolage 600, 13) and, between steps, the relation label in sans with the evidence passage in serif (2 lines). Example: "Stop making cities build parking" → links to → "Shoup — The High Cost of Free Parking" → similar (0.58), "*Free parking is a subsidy paid by everyone*" ↔ "*the bill is folded into rents*" → "Flat hunt — shortlist".
- "Another route" shows the next shortest path that avoids the middle note. "Only use…" restricts the path to chosen types (default: everything but tags).
- No path: "These notes don't connect yet." Nothing is proposed.

### 6.12 Tensions

A full view inside the Map ("Tensions 3" in the top bar), also reachable from the palette. It lists tensions, never invents them.

- **Grouped by pairs of areas**: a header row per pair, "Parking reform ≠ Flat hunt", in Bricolage 650 15 with the plum glyph, and in mono below it what they disagree "on": the 2 to 4 keywords both quotes share (e.g. "on: parking · flat · street"). These keywords are taken from the two passages, never generated.
- Under it, one card per tension: two wells side by side on desktop (stacked on phone), each with the serif quote, the note title and date in mono, and "open" links. Between them the not-equal glyph. Below, if the second reader wrote a question for the author when it found the contradiction, that question is shown in sans, exactly as in the margin note. Actions: Open both side by side (Enter), Dismiss tension (D: marks the edge dismissed; the margin note follows the existing dismiss rules), Pin (P).
- Sorted by most recent first, with a filter "only this note" when opened from a note.
- Empty: "No tensions found. The second reader looks for them while you write." If the reader is off: "Turn on the second reader to look for tensions."

### 6.13 Phone (compact, 390 × 844)

- **Connections sheet**: opened from the status chip in the note's top bar ("7 ↔"), from the end-of-note section, or from the dock's overflow. Content height first (max 60 %), full height on drag. Same groups as §6.2, 48 px rows. Tension cards stack the two quotes. Segmented "List · Graph" at the top.
- **Local graph, full screen**: pushed screen with back. The compass at 358 × 358, centred; below it a horizontal list of the selected neighbour's quote. Tap a node to select (shows its card at the bottom), double-tap to make it the centre.
- **Map**: pushed from the library header. Canvas full screen under a 48 px top bar (back, "Map", search, filter button). Filter chips live in a filter sheet. Selecting a note raises a **peek sheet** (content height, about 220 px): title, counts, "Open", "Focus", "Path", and the top 3 connections. Drag up for the full Connections list.
- **Tensions**: a pushed list, cards stacked.
- **Path**: pushed screen with the vertical chain only; a "See on map" button.
- One-finger drag pans. Pinch zooms on the map canvas only (an exception to design-notes §11.6, which bans pinch for text). Zoom buttons stay visible, because every gesture has a visible control.

### 6.14 Tablet

- **Portrait (820 × 1180, medium)**: the Connections panel is not a column. It opens as the in-flow card under the title (like the medium-class margin card), or as the 320 drawer from the right when invoked from the map. The Map is full width with the side panel as a 340 drawer over the canvas, flat scrim.
- **Landscape (1180 × 820, expanded)**: as desktop with the library closed: map plus 340 side panel. With the library pinned, the side panel becomes the peek sheet pattern at 480 wide, anchored bottom right.
- Touch metrics apply whenever the pointer is coarse (design-notes §11.5): nodes get 48 px hit areas; when two hit areas overlap, a tap opens a small chooser listing the overlapping notes.

### 6.15 Dark theme

Same tokens in their dark values. Pear focus fill becomes `#e2df50` with `--hl-ink` label text on it if the label sits inside. Plum line becomes `#dc82d4`. Area discs use dark `--paper-3`. Check: `--rule-2` edges on dark paper must stay at least 1.5:1 so they read as structure without competing with text; the focused edges in `--ink-3` are 6.0:1.

### 6.16 Onboarding

No tour. Three moments:

1. **First open of the Map** with at least 12 notes: a small card, top left of the canvas, 320 wide, dismissible: "Your notes, grouped by how they connect. Areas are named after their most connected note. Nothing here is written by AI." Buttons: "Show tensions", "Got it".
2. **First time the status chip shows a tension**: nothing extra. The plum glyph and the count are the signal.
3. **Earlier-note search off**: the notice in §6.5 is the only prompt.

### 6.17 Settings

A new section "Connections and map" in Settings (desktop section list; phone pushed screen):

| Setting | Default | Notes |
|---|---|---|
| Show connections count in the top bar | On | |
| Find similar notes | On when earlier-note search is on | Uses the existing model |
| Same-question detection | On | |
| Ignore these folders for similar and same question | Journal | Notes stay on the map, with links only |
| Your relation keys | `related` → related; `supports` → backs up; `contradicts` → pulls against; `elaborates` → expands on; `up` → related | Frontmatter keys read, never written |
| Source notes | notes with `type: source` or in "Reading notes" | Drives Cites |
| How many similar notes per note | 5 (3 to 10) | |
| Lay out the map on battery | Off | |
| Reduce motion | follows the OS | |
| (v2) Find relations with your model | Off | Separate opt-in from the second reader; shows cost estimate and budget share |
| Rebuild the graph | button | Deletes the cache and rebuilds; user relations in `.delu/` are kept |

### 6.18 Table view (accessible equivalent)

A third layout choice "Table" in the Map top bar: a sortable table of relations, one row per edge: From, Relation, To, Source (you, Delu, reader), Strength, Evidence (first quote, serif). Filter chips apply. Sorting by any column. It is the screen-reader and keyboard-first path, and the best view for tidying.

---

## 7. Interactions

### 7.1 Keyboard (desktop and tablets with a keyboard)

| Keys | Where | Action |
|---|---|---|
| Cmd+Shift+G | anywhere | Open the Map centred on the current note |
| Cmd+Shift+C | editor | Toggle the Connections panel |
| Tab / Shift+Tab | Map | Move through chrome, then into the canvas; in the canvas Tab cycles the focused note's neighbours in list order |
| Arrow keys | Map | Move focus to the nearest neighbour in that direction (spatial); in the local graph, arrows move between sectors |
| Alt+Arrow | Map | Follow an edge of a type: Alt+← agreement, Alt+→ tension, Alt+↑ same question, Alt+↓ context (matches the compass) |
| Enter | Map, list | Open the note (Cmd+Enter: open beside) |
| Space | Map | Focus and centre on the selected note |
| [ and ] | Map | Depth −/+ |
| 1–8 | Map | Toggle relation types; T: only tensions |
| / | Map | Search a note |
| P | Map | Path from the selected note (then pick a target) |
| D | Peek card, tension | Not related / dismiss |
| + / − / 0 | Map | Zoom in, out, fit |
| Esc | Map | Clear path, then clear focus, then close the map |

Every action also exists in the palette.

### 7.2 Touch

| Gesture | Where | Result |
|---|---|---|
| Tap | node | Select, raise the peek sheet |
| Double tap | node | Focus and centre |
| Long press | node | Menu: Open, Open beside (tablet), Focus, Path from here, Copy link |
| Tap | edge glyph tile | Peek card with the two quotes |
| One-finger drag | canvas | Pan |
| Pinch | canvas | Zoom (map only) |
| Long press then drag | node | Move and pin it (v1.1; pinned nodes show a 6 px pin dot) |
| Swipe left / right | tension card | Dismiss / pin (same as margin cards) |
| Swipe down | sheet | Close |
| System back | anywhere | Same as Esc |

### 7.3 Screen readers

GPUI's web build exposes one canvas (BRIEF §3.3), so the graph itself cannot be read on the web today. The Connections list and the Table view are the outline: each row reads as "Pulls against: Flat hunt, shortlist. This note: … Theirs: …". On native builds, the same list is the accessible tree as soon as GPUI exposes one. Focus moves announce the relation, direction and count: "Flat hunt, shortlist. 3 connections. Pulls against this note." Owner decision: accept this limit on web (§14).

---

## 8. Data model

### 8.1 Schema (Neo4j style)

```text
(:Note {id, path, title, folder, created, modified, words, degree, area})
(:Tag {name})
(:Area {id, label_note, keywords[], size, level})
(:Question {note, block, quote, anchor})          // a "?" sentence, verbatim
(:Source {key, kind: note|url|doi, title})
(:Claim {note, block, quote, anchor})             // v2, verbatim span only

(:Note)-[:LINKS_TO {block, alias, embed, count}]->(:Note)
(:Note)-[:EMBEDS {block}]->(:Note)
(:Note)-[:TAGGED]->(:Tag)
(:Note)-[:CITES {block}]->(:Source)
(:Note)-[:RELATES_TO {key}]->(:Note)               // your frontmatter keys
(:Note)-[:IN_AREA {weight}]->(:Area)
(:Note)-[:ASKS]->(:Question)
(:Question)-[:SAME_QUESTION {score}]-(:Question)  // undirected
(:Note)-[:SIMILAR_TO {score, csls, mutual, evidence[]}]-(:Note)   // undirected
(:Note)-[:CONTRADICTS {evidence[], annotation, model}]-(:Note)    // undirected
(:Note)-[:SUPPORTS {evidence[]}]->(:Note)
(:Note)-[:ELABORATES {evidence[]}]->(:Note)
(:Claim)-[:PART_OF]->(:Note)                      // v2
(:Claim)-[:SUPPORTS|CONTRADICTS|ELABORATES]->(:Claim)   // v2
```

```text
             TAGGED            CITES
   (Tag)<─────────(Note)───────────>(Source)
                  │ ▲  │
       LINKS_TO   │ │  │ ASKS          SAME_QUESTION
       EMBEDS     ▼ │  ▼           ┌──────────────┐
       RELATES_TO (Note)  (Question)──────────(Question)
       SIMILAR_TO   │
       CONTRADICTS  │ IN_AREA
       SUPPORTS     ▼
       ELABORATES (Area)
```

**Every edge carries** these common properties:

| Property | Type | Meaning |
|---|---|---|
| `id` | ULID | Stable across rebuilds when the evidence is the same (derived from type + endpoints + evidence hash) |
| `type` | enum, `#[non_exhaustive]` | As above |
| `origin` | `Authored` / `Computed` / `Reader` | You wrote it, Delu computed it, or the second reader found it |
| `status` | `Live` / `Proposed` / `Confirmed` / `Dismissed` / `Stale` | Authored and computed edges are Live. Reader edges are Proposed until you confirm (v2) |
| `weight` | f32 in 0..=1 | Strength, for layout, ranking and paths |
| `evidence` | list of `{note, block, anchor}` | Verbatim quotes, as W3C text-quote anchors (delu-annot `Anchor`) |
| `basis` | blake3 of both endpoints' relevant blocks | When it changes, the edge becomes Stale and is re-derived lazily |
| `at` | Unix ms, injected clock | When it was derived or decided |
| `model` | string, optional | For reader edges |

No property holds generated prose. The only free text in the graph is the user's own (quotes, titles) and, for contradictions, the reader's existing `question_for_author`, which is already shown in the margin today.

**Granularity.** Nodes are notes. Evidence is at block level. Block nodes are never drawn; the quotes are. (Logseq users were confused by a graph that ignored block links; research §1.)

### 8.2 Rust types (sketch, for `delu-graph`)

```rust
pub struct NoteKey(VaultPath);          // newtype; NoteId when the note has one
pub struct EdgeId(Ulid);
#[non_exhaustive] pub enum EdgeType { LinksTo, Embeds, Tagged, Cites, RelatesTo, SimilarTo,
    SameQuestion, Contradicts, Supports, Elaborates }
#[non_exhaustive] pub enum Origin { Authored, Computed, Reader }
#[non_exhaustive] pub enum Status { Live, Proposed, Confirmed, Dismissed, Stale }
pub struct Evidence { pub note: NoteKey, pub block: BlockId, pub anchor: delu_annot::Anchor }
pub struct Edge { id: EdgeId, ty: EdgeType, from: NodeIx, to: NodeIx, origin: Origin,
    status: Status, weight: f32, evidence: Vec<Evidence>, basis: [u8; 32], at: i64 }
pub trait IdeaStore { /* nodes, edges by type, neighbours(depth, types), path(a, b, types) */ }
```

`Edge` has no field for replacement or suggested text, the same guarantee as the annotation schema (BRIEF rule 3).

### 8.3 On disk

Two kinds of data, kept apart, following "files are the truth" and "the cache can be deleted at any time".

**A. Decisions, in the vault, synced** (`.delu/graph/`, append-only JSONL, union-merged like annotations):

```text
.delu/graph/relations.jsonl     user and reader decisions about edges
.delu/graph/views.jsonl         saved views and pinned positions (v1.1)
```

```json
{"ev":"dismissed","edge":"01JF…","type":"similar_to","a":"Essays/stop-making-cities-build-parking.md","b":"Journal/2026-03-14.md","basis":"b3:9f2c…","by":"user","at":1764806400000}
{"ev":"proposed","edge":"01JG…","type":"supports","a":"…","b":"…","evidence":[{"note":"…","block":"p4","exact":"…","prefix":"…","suffix":"…"}],"by":"ai","model":"mock","at":1764806500000}
{"ev":"confirmed","edge":"01JG…","by":"user","at":1764806600000}
```

Rules: one event per line; an edge's state is the fold of its events (as `delu-annot` folds annotation events); merge is a union deduplicated by event id; `delu-sync` adds `.delu/graph/*.jsonl merge=union` to `.gitattributes`. Contradiction edges are **not** copied here: they are read from the existing annotation sidecars, so there is one source of truth.

**B. Derived cache, never synced** (app data on desktop and Android, OPFS on the web, keyed by a vault id):

```text
graph/<vault>/manifest.json     format version, model id, corpus stats, mean vector, top-2 PCs
graph/<vault>/vectors.i8        note and block vectors, int8 + scale (FlatIndex layout)
graph/<vault>/knn.bin           top-k neighbour lists per note, with scores
graph/<vault>/areas.json        area membership, labels, resolution, seed
graph/<vault>/layout.bin        last positions per note (f32 x, y), per layout
```

Every cache file stores the content hash of what it was built from, so a stale cache is detected and rebuilt in place. Deleting the folder costs a rebuild, nothing else.

**Typed links you write** are read from frontmatter list keys (mapped in settings) and Dataview-style inline fields (`supports:: [[X]]`) if present. Delu never writes them.

---

## 9. Algorithms and budgets

All core code lives in a new crate `delu-graph` (wasm-clean: no threads, no clock, no randomness, no I/O). Work is sliced: the app calls `step(budget)` from idle frames and gets back "more to do" or "done", so nothing blocks the UI on the single-threaded web build.

**When it runs.** Never on a timer. The graph updates when (a) a note is saved and the Connections panel or Map is open, (b) the second reader runs (it already re-embeds changed notes), or (c) the user opens the Map. On battery, only (c) and "Tidy". This follows BRIEF rule 4.

| Step | Method | Budget (native, M-series) | Budget (web wasm) | Notes |
|---|---|---|---|---|
| Links, embeds, tags, frontmatter keys, sources | From `delu-core` `NoteMeta` (already parsed) | < 20 ms for 5k notes | < 80 ms | Instant on open |
| Note vectors | Mean of the note's block vectors from the existing semantic index, mean-centred, top 2 PCs removed ("all-but-the-top"), unit length | 150 ms per 20k blocks (measured embed speed) | about 4× | Re-embed only changed notes (content hash) |
| Similar neighbours | Brute-force int8 scan per note (FlatIndex), top 10, then CSLS (k = 10) and mutual-kNN; keep an edge when mutual, CSLS > 0 and raw cosine ≥ 0.4; show at most 5 per note | one row 4 ms at 20k; full build 2k notes < 1 s; 20k notes < 90 s, sliced and cached | 2k < 4 s; 20k sliced over idle time | No HNSW: flat is exact and fast enough to 100k (research §3) |
| Evidence for similar | Best block pair between the two notes (max of block-block cosine over their blocks) | < 1 ms per edge, computed lazily when shown | same | This is the "why" quote |
| Same question | Question sentences (ending in "?", ≥ 5 words, not in code or quotes) embedded; pairs across notes with cosine ≥ 0.75, mutual top-3 | < 200 ms per 5k questions | < 1 s | Pure local; precision checked in evals |
| Areas | Leiden on the union graph: links weight 1.0, confirmed relations 1.0, similar = CSLS score, shared tags 0.3 (only tags on fewer than 5 % of notes), seed from the vault id, resolution 1.0 | < 300 ms at 20k nodes, 100k edges | < 1.5 s | Leiden, not Louvain: no disconnected areas (research §3). Areas under 3 notes join "loose" |
| Area labels | Title of the note with the highest weighted degree inside the area, plus the top 3 c-TF-IDF terms (unigrams and bigrams from the area's text, stopwords out) | < 100 ms | < 400 ms | Every label word is guaranteed to occur in the area's notes |
| Tension topic keywords | Terms shared by the two evidence quotes, ranked by c-TF-IDF | trivial | trivial | |
| Global layout | Barnes-Hut force layout (d3-force constants: velocity decay 0.4, theta 0.9, alpha decay 0.0228, alpha min 0.001), two levels: areas first (≤ 300 super-nodes), then notes inside each area with a weak spring to their area's centre | first layout of 2k notes < 1.5 s; 20k < 6 s | 6 ms per frame time slice | Warm start from `layout.bin` at alpha 0.3; a weak anchor spring to the saved position; new notes start at the centroid of their placed neighbours |
| Local graph | Deterministic compass placement | < 1 ms | < 1 ms | No simulation |
| Path | Dijkstra over chosen types, cost = 1 / weight; "another route" = rerun with the middle node removed | < 10 ms at 20k | < 40 ms | |
| Hit testing | Quadtree over visible positions, rebuilt when layout settles | < 5 ms build | | Radius query with 24 / 48 px targets |
| Draw | GPUI `canvas`: `paint_quad` for discs, `paint_path` with `PathBuilder::stroke` (and `dash_array`) for edges; edge paths cached and rebuilt only when an endpoint moves | ≤ 4 ms per frame for 3,000 edges and 2,000 nodes in view | ≤ 8 ms | Straight edges only; double line = two offset paths |

**Battery and frames.** The map requests frames (`request_animation_frame`) only while the layout is hot, during a drag, pan or zoom, or during a 160 ms camera move. When alpha drops below the minimum, it stops for good. The map at rest is 0 % CPU. On battery the layout never runs unless "Tidy" is pressed, and then it is capped at 3 s.

**Stability.** The mental-map research (research §4) says preserved layouts make people faster and more accurate. So: positions persist; re-layout starts warm; an edit to one note moves only its neighbourhood; areas keep their place (the area-level layout is anchored); and "Tidy" (a full fresh layout) is an explicit user action.

**Memory.** 20k notes: vectors 5 MB (note) plus the existing block index; kNN lists 1 MB; graph 20k nodes and about 150k edges in a `petgraph::StableGraph` about 10 MB; layout 160 KB. Inside the 300 MB at 50k notes budget (BRIEF §7).

---

## 10. Tech choices

| Need | Choice | Why | Rejected |
|---|---|---|---|
| Graph store | In-memory typed property graph on `petgraph` 0.8 (`StableGraph`), behind the existing `IdeaStore` trait; decisions in `.delu/graph/*.jsonl`; derived data in a rebuildable cache | Pure Rust, MIT/Apache, builds for wasm32, no second source of truth to keep in step with the files | **Neo4j**: a GPL JVM server, can't run in a browser or on a phone. **relate by Neo4j** (Apache-2.0, Cypher 25, in-RAM, wasm): the closest fit, but four weeks old with minor releases every few days and a 2.7 MB gzip wasm; revisit as an export and query target. **Kùzu**: archived Oct 2025; forks LadybugDB (C++ core, no wasm32-unknown-unknown) and RyuGraph (stalled). **CozoDB**: no release since Dec 2023. **SurrealDB**: BSL licence, heavy. **Grafeo**: promising (GQL, 1.1 MB gzip wasm) but young, one maintainer, MSRV 1.100. **Oxigraph**: RDF, wrong model. **SQLite** (BRIEF's plan): not on the web build, and the graph is small enough to hold in RAM |
| Query language | None in v1. A typed Rust `GraphQuery { seeds, types, depth, direction, filters }` that matches the UI controls. v2 may add "export to relate" for people who want Cypher | The jobs in §1 are BFS, paths and filters, not ad hoc queries | Writing our own Cypher or GQL |
| Embeddings | Existing `delu-embed` + potion-base-8M | Already shipped, on device, 256 dims, fast | A transformer model (size); HNSW crates (pull in rayon, mmap or C++) |
| Hubness fix | Mean-centring + removing the top 2 PCs, then CSLS and mutual-kNN | Cheap, deterministic, aimed at "everything is similar" and hub notes | A global cosine threshold (fails across vaults) |
| Clustering | Leiden, our own implementation (about 300 lines) or `leiden-rs` 0.8 (MIT/Apache) if it builds for wasm32 without threads | Connected communities; deterministic with a seed | HDBSCAN on UMAP (marks many personal notes as noise; UMAP is non-deterministic and heavy on wasm) |
| Labels | Note titles + c-TF-IDF keywords | The user's own words | LLM-written cluster names |
| Layout | Our own Barnes-Hut force layout (about 300 lines), d3-force constants | MIT, deterministic, time-sliced | `forceatlas2` crate (AGPL-3.0); `fdg-sim` (stale since 2022); GPU layout (not needed at 20k; cosmos.gl is WebGL-only and has Android gaps) |
| Semantic layout (v1.1) | PCA of note vectors (`linfa-reduction` or 50 lines of power iteration), then a few force steps | Deterministic and stable when notes are added | UMAP |
| Rendering | GPUI `canvas` element with `paint_quad` and `paint_path` (`PathBuilder` supports stroke width and dashes) | Already in the vendored GPUI; one code path for desktop, web and Android | A web view (breaks the GPUI rule) |

---

## 11. Phases

### v1: on device, no LLM (6 weeks, BRIEF phase 6)

| Week | Ships |
|---|---|
| 1 | `delu-graph`: model, builder from `Workspace`, links/tags/sources/frontmatter keys, contradiction edges from annotation sidecars, `.delu/graph/relations.jsonl` with fold and union merge |
| 2 | Note vectors, centring, kNN, CSLS, mutual filter, evidence pairs, same-question; cache files; evals (§12) |
| 3 | Connections panel and sheet (list first), status chip, palette commands, contradiction "See in map" |
| 4 | Leiden areas and labels, force layout with warm start, the Map canvas with LOD and the hairball guard |
| 5 | Focus, filters, path, tensions, table view, compass local graph |
| 6 | Phone and tablet layouts, dark theme, onboarding, settings, performance and battery checks on web and Android, parity rows |

Done when: a 2,000-note test vault opens the Map in under 1 s from cache; held-out link recovery and similar precision meet §12 targets; Map at rest uses 0 % CPU; every view works by keyboard and touch.

### v1.1: small additions

"By meaning" layout (PCA); saved views and pinned nodes; **gaps and bridges**: two areas with high meaning overlap and few links, shown as a question card in Tensions ("Your notes on X and Y share these words but don't link") with quotes from both, never generated text.

### v2: the reader proposes relations (opt-in, mocked until live AI)

- **Candidates** are cheap and local: each note's similar edges (CSLS top 5), plus pairs in the same area that share a question or a source. Only pairs whose basis hash changed are sent again.
- **One call checks up to 5 pairs.** Each pair sends the two best-matching blocks (not whole notes), inside the untrusted-data tags of BRIEF §5.5. The cached prefix holds the rules and schema. Output per pair: `{relation: supports|elaborates|contradicts|same_question|none, quote_a, quote_b, confidence}`. No other text. Both quotes are checked locally (`quote_in_text`); misses are dropped.
- **Gates**: the same as automatic reader runs (focused window, not on battery, budget), its own hourly cap (default 6 calls) and a share of the daily dollar cap. The first full pass over a vault is a manual action that shows an estimate first: about 1 call per 5 candidate pairs; for 2,000 notes about 1,200 calls, roughly $0.50 on Haiku 5.5 at BRIEF §5.6 prices (estimate).
- **Incremental**: when a block settles, only that note's candidates are rechecked; results are cached by `(basis_a, basis_b, model, prompt version)`.
- **Proposed, then confirmed.** Reader relations arrive as Proposed (outlined glyph). Confirm (A) or Not related (D). Nothing is written to notes.
- **Claims (v2.1)**: verbatim spans the reader marks as a claim, anchored like annotations, so tensions can point at the exact sentence. Enables BRIEF phase 6's "what rests on this premise?" and "I used to think X, now Y" as a timeline of a claim's tensions.
- **Optional on-device NLI**: a small NLI cross-encoder as a pre-filter was considered. Published numbers show low precision on cross-document contradiction (16 % for NLI alone in one 2025 benchmark), so it would only rank candidates, never decide. Not planned unless the LLM step proves too costly.

---

## 12. Evals

Extend `crates/delu-evals` with a `graph` suite, same rules as today: no LLM judge for headline numbers, deterministic, runs in CI, committed baseline.

**Data**: `evals/graph/vault/`, a synthetic vault of about 80 notes on 6 topics (written for the purpose, public-domain style), with `evals/graph/gold.jsonl` listing labelled pairs: `{a, b, type, quote_a, quote_b}` for similar, same question, supports, elaborates, contradicts and "unrelated but sharing words" (hard negatives). Plus a "real vault" mode the owner can run on their own notes, writing only to stdout.

| Metric | How | v1 target |
|---|---|---|
| Held-out link recovery | Hide 15 % of wikilinks, rank all other notes by the similar score; hits@5 and MRR | hits@5 ≥ 0.35 on the synthetic vault; report raw vs centred vs CSLS |
| Similar precision@5 | Against gold similar pairs and hard negatives | ≥ 0.6 |
| Hubness | Skewness of k-occurrence; share of edges on the top 1 % of notes | top 1 % hold < 10 % of similar edges |
| Same-question precision / recall | Against gold | precision ≥ 0.7 |
| Area quality | Adjusted Rand index against the 6 gold topics; zero disconnected areas | ARI ≥ 0.5; disconnected = 0 |
| Label grounding | Every word in every label occurs in its area's notes | 100 % (hard fail) |
| Evidence grounding | Every evidence quote is found in its note (`quote_in_text`) | 100 % (hard fail) |
| No-write invariant | Type-level: `delu-graph` has no API that takes or returns note text for writing; a test greps the public API | pass |
| Layout stability | Edit one note; mean displacement of notes outside its 2-hop neighbourhood | < 2 % of the view width |
| Budgets | Bench: build, kNN row, Leiden, layout on 2k and 20k synthetic notes | §9 numbers |
| v2 typed relations | Per type precision, recall and quote grounding with `MockLlm` cassettes; dismissal rate from real use later | precision ≥ 0.7 per type before it ships on by default |

The report adds a "graph" table to `delu-evals`' output and JSON, and `--compare` fails on regression, as today.

---

## 13. Privacy and offline

| Part | Runs where | Network |
|---|---|---|
| Links, tags, sources, frontmatter keys, areas, labels, layout, paths, table | Device | None |
| Similar and same question | Device (potion-base-8M, already downloaded once with consent) | None after the model download |
| Tensions in v1 | From the second reader's existing contradiction notes | Only what the reader already sent |
| v2 relations | Your chosen model (BYOK), opt-in separately | Two short blocks per pair, never the whole vault |

Nothing from the graph is sent anywhere else. No telemetry. The web build keeps the cache in OPFS and the decisions in the vault like every other sidecar.

---

## 14. Risks and open questions

### Risks

| Risk | Odds | Impact | What we do |
|---|:-:|:-:|---|
| The map is pretty and useless anyway | Medium | High | List first; map opens on your note; tensions as the headline; measure use of each view in the owner's own use before polishing the global map |
| "Similar" feels random (static embeddings miss negation and word order) | Medium | Medium | CSLS and mutual-kNN, evidence quotes on every edge, "Not related" learns per pair, eval targets |
| Hub notes (index, template) link to everything | High | Medium | All-but-the-top centring and CSLS; exclude-folders setting; cap shown per node |
| Layout cost on wasm and Android | Medium | Medium | Two-level layout, cache, time slicing, battery rule; Android check in week 6 |
| Users read AI relations as facts | Medium | High (BRIEF §9, Jakesch et al.) | Proposed state, origin shown on every edge, quotes not summaries, dismiss everywhere |
| Sync conflicts in `.delu/graph` | Low | Low | Append-only JSONL with union merge, like annotations |
| Screen readers can't read the web canvas | High | Medium | Connections list and Table view are complete equivalents |

### Open questions for the owner

1. **Store.** BRIEF §3.2 planned SQLite behind `IdeaStore`. The web build has no SQLite, and the graph fits in memory. Approve "in-memory petgraph + JSONL decisions + rebuildable cache" instead?
2. **Confirming a relation writes nothing to the note.** Should there also be a user action "Add to frontmatter" (the user's own edit, e.g. `supports: [[X]]`) so the relation travels to Obsidian? Recommendation: no in v1.
3. **v2 wording.** Should reader-proposed relations carry a one-line reason (sans, like a margin note), or only the relation label and two quotes? Recommendation: quotes only, plus the reader's question when it has one.
4. **Names.** "Connections", "Map", "Area", "Tensions", "Pulls against". Keep, or prefer "Graph" for Obsidian users?
5. **Compass directions.** Agreement west and tension east. Fine, or should tension sit north to lead?
6. **Pinch on the map.** design-notes §11.6 bans pinch. Allow it on the map canvas only?
7. **Scope of v1 tensions.** Only the reader's existing contradiction notes, which means a user with the reader off sees none. Acceptable for v1?
8. **Default "ignore for similar" folder.** Journal by default, or nothing?
9. **Phase placement.** BRIEF places the idea graph in phase 6, after Android. The Connections panel (weeks 1 to 3) could ship earlier, since it needs no map. Pull it forward?
10. **relate by Neo4j.** Track it as a v2 "export and query" target, or drop the idea of a query language entirely?
11. **Budget.** Should v2 relation checks share the reader's hourly cap (12) or have their own (proposed: 6)?

---

## 15. Brief for the mockup designer

Draw these frames in the existing language: `design/mockup.html` for desktop (window frame, 1440 × 1100, frame plus 48 for renders), `design/mockup-mobile.html` for phone (390 × 844) and tablets (820 × 1180, 1180 × 820). Use the "Field Notes" vault and the parking essay as sample content, so the frames tell one story. The essay "Stop making cities build parking" pulls against "Flat hunt — shortlist" (14 Mar, the existing contradiction: "I would happily rent a flat without one" against "No off-street parking is a dealbreaker"). It is backed up by "Shoup — The High Cost of Free Parking", which it also cites. It asks the same question as "Newsletter ideas, winter": "Who pays for the kerb?" against "Who actually pays for street parking?". Library sizes: 412 files (as in the sidebar) for most frames; separate frames for 10 and 2,000.

Rules to keep: opaque surfaces, one shadow (popovers and sheets only), no gradients, no glow, no blur, nothing animated at rest. Serif only for the user's words (quotes). Plum only for tensions. Pear only for the current note. Every edge style from §6.1 appears in the legend chips. Every frame in light; frames marked "dark" also in dark. Add each to the `?shot=` system with the ids below.

| # | Frame id | Size | Must show |
|---|---|---|---|
| 1 | `desktop-connections` | 1440 × 1100 | Writing view with the Connections panel (List) in the right column: header with count and "List · Graph"; groups Pulls against (one tension card with two serif quotes), Same question, Links (4 rows with → and ←), Similar (3 rows with meaning bars, one expanded showing the passage pair), Cites ("Both cite Shoup…"), tag chips; footer "found on this device". Top bar chip "12 connections · 1 tension". Underlines remain in the text; margin shows the glyph gutter |
| 2 | `desktop-connections-graph` | 1440 × 1100 | Same, with Graph selected: the compass local graph 340 × 260 on top (west 2 nodes, east 1 plum node, north 1 node with "?" edge, south 6 nodes, one "+3" fold), axis labels visible (first-time state), list below |
| 3 | `desktop-map-10` | 1440 × 1100 | Map of a 10-note vault: all labels, every edge style present at least once, 3 loose notes in a bottom row labelled "Loose notes", legend chips in the top bar, status strip "10 notes · 14 connections · on this device" |
| 4 | `desktop-map-2000` | 1440 × 1100 | Map of 2,000 notes at "fit" zoom: about 40 area discs with labels (title + mono keywords) and counts; aggregated area links; two plum tension lines between areas with counts; current note's area partly opened; status strip with the "Showing area links only · Show all" hairball state |
| 5 | `desktop-map-2000-dark` | 1440 × 1100 | Frame 4 in dark |
| 6 | `desktop-map-focus` | 1440 × 1100 | Mid zoom, the essay focused (pear), depth 1 neighbours labelled, others dimmed in place; side panel with title, path, counts, local graph and Connections; a peek card open on a similar edge showing two serif quotes and "found by meaning · 0.62", "Not related D" |
| 7 | `desktop-map-filter` | 1440 × 1100 | "Only tensions" preset: chips state visible, only plum edges drawn, notes without tensions dimmed, status strip "7 types hidden" |
| 8 | `desktop-map-path` | 1440 × 1100 | Path from the essay to "Flat hunt — shortlist": the path in ink 2 px on the canvas, side panel as a vertical chain of 3 steps with relation labels and serif evidence; "Another route" and "Only use…" controls |
| 9 | `desktop-tensions` | 1440 × 1100 | Tensions view: two area-pair groups ("Parking reform ≠ Flat hunt", mono "on: parking · flat · street"), three tension cards with side-by-side wells, the reader's question in sans under one, actions with key caps |
| 10 | `desktop-tensions-dark` | 1440 × 1100 | Frame 9 in dark |
| 11 | `desktop-map-empty` | 1440 × 1100 | Empty state, 1 note |
| 12 | `desktop-map-indexing` | 1440 × 1100 | 412-note vault: links drawn, no areas yet, strip "Reading notes for meaning · 140 of 412"; the notice strip "Similar notes and same questions need earlier-note search" variant as a second crop |
| 13 | `desktop-map-onboarding` | 1440 × 1100 | First open card on the canvas, top left |
| 14 | `desktop-map-table` | 1440 × 1100 | Table view: columns From, Relation, To, Source, Strength, Evidence (serif), sorted by Relation, filter chips on |
| 15 | `settings-connections` | 1440 × 1100 | Settings section "Connections and map" with every row from §6.17, matching `settings.png` |
| 16 | `phone-connections` | 390 × 844 | Connections sheet at content height over the note: List mode, a tension card stacked, links rows 48 px |
| 17 | `phone-connections-dark` | 390 × 844 | Frame 16 in dark |
| 18 | `phone-local-graph` | 390 × 844 | Full-screen compass, a selected neighbour's card at the bottom |
| 19 | `phone-map` | 390 × 844 | Map with areas, 48 px top bar (back, Map, search, filter), zoom buttons; peek sheet raised for one note |
| 20 | `phone-map-filters` | 390 × 844 | Filter sheet: relation chips with line samples, scope (folder, tag, last 30 days) |
| 21 | `phone-tensions` | 390 × 844 | Tensions list, cards stacked, swipe affordance as on margin cards |
| 22 | `phone-path` | 390 × 844 | Path as a vertical chain, "See on map" |
| 23 | `tablet-portrait-map` | 820 × 1180 | Map full width, side panel as a 340 drawer with flat scrim |
| 24 | `tablet-landscape-map` | 1180 × 820 | Map with the 340 side panel, library closed, key hints shown (hardware keyboard state) |
| 25 | `tablet-landscape-map-dark` | 1180 × 820 | Frame 24 in dark |

Also add to `design-notes.md` a §12 "Idea visualisation" with the edge style table from §6.1 and the compass, so the tokens live next to the others.
