# Idea visualisation: concept spec

*Written 4 Dec 2026. Status: decided. The owner's decisions of 4 Dec 2026 are folded in (§15.2), and v1 and v2 ship as one delivery (§12). Research and sources: [research-idea-visualisation.md](../../research/research-idea-visualisation.md) and the engine spike [research-graph-engine-spike.md](../../research/research-graph-engine-spike.md). Builds on [BRIEF.md](../BRIEF.md), [embeddings.md](../../architecture/embeddings.md) and [design-notes.md](../../../design/design-notes.md). Mockup: [mockup-ideas.html](../../../design/mockup-ideas.html), frames in [design/ideas/](../../../design/ideas/).*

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

Delu builds a **typed graph of your ideas on your device**: every note is a node, and every relationship has a type, a direction, a source and evidence. Some relationships you wrote (links, tags, citations, frontmatter keys). Some Delu computes (similar meaning, the same question asked twice). Some Delu finds with your model: contradictions, and **proposed** relations (backs up, expands on, pulls against, same question) that count only when you confirm them. Every edge can answer "why?" with **verbatim quotes from your own notes**. A proposed relation also carries one line from Delu, in its margin voice, and that line never enters a note. Confirming a relation is your own edit: it writes one key to the note's frontmatter, so Obsidian and other tools see it. You see the graph first as a **Connections list** beside the note you're writing, then as a small **local graph** whose layout means something (agreement to the west, tension to the east), and only when you ask, as a **Graph** of the whole library, grouped into areas named with your own note titles. The view that matters most is **Tensions**: pairs of your own passages that can't both be true, side by side.

---

## 3. Principles

1. **It never writes your text.** No API returns text for a note. Every label is your words: a note title, a quoted passage, or keywords taken from your notes. Delu's words (a question on a tension, the one-line reason on a proposed relation) are shown in the app in sans and stored in `.delu/`, like a margin note; nothing can insert them into a note. **Confirming a relation is the user's action, and it always writes to the note**: one frontmatter key, made of the relation type and a wikilink to a note title (§8.4). Neither part is text the AI wrote. Only that key is touched, and the write can be undone.
2. **It earns its pixels.** A view ships only if it answers a job in §1. Lists come first; the picture comes second. The global graph opens on your current note, not on a hairball. Position always means something, or the view says that it doesn't.
3. **Still at rest.** Nothing pulses, nothing loops, and nothing appears unasked. The layout settles once and stays put. The graph uses no CPU when you aren't touching it. New relations arrive silently, as a count, like margin notes.
4. **Typed and honest.** Every edge says what kind it is, where it came from (you, Delu, or the reader) and how sure it is. What you wrote and what was computed never look the same.
5. **Local first, AI by consent.** Links, similar notes, same questions, areas, layout and paths run fully on the device, with no network and no language model. Relation checks by your model are on by default once a provider is connected and the consent sheet answered yes (§11); switching them off is a choice that stays. They run on `MockLlm` until live AI ships.
6. **Same app everywhere.** Desktop, web, tablet and phone get every view. Phones get a list-first layout, not a cut-down feature.

---

## 4. Vocabulary (what the user sees)

| Term in the UI | Meaning |
|---|---|
| **Connections** | The typed relationships of one note, as a grouped list |
| **Local graph** | The same, drawn as a small picture around the note |
| **Graph** | The whole library as a picture, grouped into areas. Sidebar row "Graph ⇧⌘G" |
| **Area** | A cluster of notes that connect to each other more than to the rest. Named by its most central note's title |
| **Tension** | A pair of passages from your notes that contradict each other |
| **Path** | The shortest chain of connections between two notes |
| **Loose notes** | Notes with no connection at all |
| **Proposed** | A relation Delu suggests between two notes. Dashed until you confirm it |
| **Confirm** | Your decision to keep a proposed relation. It writes the relation to the note's frontmatter |

Relation names, as the user reads them:

| Type (data) | Label in UI | Source | Frontmatter key |
|---|---|---|---|
| `LINKS_TO` | links to / linked from | your `[[wikilinks]]` and Markdown links | |
| `EMBEDS` | embeds | `![[…]]` | |
| `TAGGED` | shares tag `#x` | your tags | |
| `CITES` | cites / both cite | links to a source note, shared URLs and DOIs | |
| `RELATES_TO` | related (your key) | frontmatter keys you map, e.g. `related:`, `up:` | read only |
| `SIMILAR_TO` | similar | local embeddings | |
| `SAME_QUESTION` | asks the same question | question sentences, local embeddings; relation checks; your key | `same_question` |
| `PULLS_AGAINST` | pulls against | Delu's contradiction notes; relation checks; your key | `pulls_against` |
| `SUPPORTS` | backs up | your key; relation checks | `supports` |
| `EXPANDS_ON` | expands on | your key; relation checks | `expands_on` |

The frontmatter key is the type in snake_case. The four keys in the last column are the ones Confirm writes (§8.4). Delu reads them back as authored relations, together with the read-only aliases set in §6.17.

---

## 5. Where it lives (entry points)

| Entry point | What it opens | Key |
|---|---|---|
| **Connections panel** in the right column, beside the margin notes (desktop, landscape tablet) | List of this note's connections, grouped by type, with a small local graph on top | Cmd+Shift+C toggles |
| **Status chip** in the top bar, after the reader status: "12 connections · 1 tension · 2 proposed" (the last part only when there are proposals) | The Connections panel | |
| **Sidebar row "Graph"** under Pinned, with its shortcut | The Graph, centred on the current note | Cmd+Shift+G |
| **"Linked here"** in the sidebar (existing) | Gains a "Show all connections" row at its foot, with the count | |
| **End of the note** on phones and portrait tablets (where "Linked here" already sits) | A Connections section; tap opens the Connections sheet | |
| **Contradiction margin note** (existing double plum underline) | Gains an action "See in graph" (G) that opens Tensions focused on this pair | G |
| **Palette** (Cmd+K) | `> Open graph`, `> Connections of this note`, `> Path from this note to…`, `> Tensions`, `> Proposed relations`, `> Loose notes`. A note row gets "open in graph" with Shift+Enter | |
| **Graph** as a full view (replaces the editor pane; the sidebar stays) | Graph, centred on the current note | Cmd+Shift+G |
| **Library header** (phone) | A "Graph" button beside search | |

Delu does **not** get a new margin-note kind for connections. Margin notes are for objections. Connections are facts about the library, and proposed relations are questions about it, so both live in the panel and show as a count. This keeps the reader's "one note per paragraph" budget intact.

---

## 6. Screens and states

Sizes are logical px and follow design-notes §4 and §11. Every colour is an existing token. Type rules hold: serif (Newsreader) is the user's words, so every quoted passage is serif; sans (Bricolage) is the app; mono (Geist Mono) is paths, keywords, counts and scores.

### 6.1 Visual language of the graph

| Element | Light | Dark | Notes |
|---|---|---|---|
| Canvas | `--paper` | `--paper` | No grid, no gradient, no vignette |
| Note node | Disc, `--ink-3` fill, radius 3 to 9 px by `sqrt(degree)` | `--ink-3` | Hit area 24 px pointer, 48 px touch |
| Current or selected note | Disc 12 px (10 px on the phone Graph), `--hl` fill, 1.5 px `--hl-edge` ring | same tokens | Pear means "yours, here" |
| Note on a path | Disc 7 px, `--ink` | | |
| Keyboard focus | 2 px `--focus` ring, 3 px outside the disc | | Never colour alone |
| Loose note | Hollow ring, 1 px `--rule-3` | | |
| Dimmed (outside focus) | `--rule-2` fill, edges `--rule` | | Showcase, not hide (research §1) |
| `LINKS_TO` edge | 1 px `--rule-2`; in focus 1.5 px `--ink-3` | | Arrowhead 5 px only in focus and local graph |
| `SIMILAR_TO` | 1 px dotted `--rule-3` (2 on, 3 off) | | Never drawn in the global view unless a note is focused |
| `SAME_QUESTION` | 1 px `--ink-3`, 16 px "?" glyph tile at the midpoint | | |
| `CITES` | 1 px `--ink-4`, quote-mark glyph tile at the target end | | |
| `TAGGED` (two notes share a tag) | 1 px round dots (1 on, 4 off) `--rule-3`, "#" tile at the midpoint | | Off in the "Only use…" path default |
| `SUPPORTS` | 1.5 px `--ink-2`, arrowhead | | |
| `EXPANDS_ON` | 1.5 px dashed `--ink-3` (4 on, 3 off), arrowhead | | |
| `PULLS_AGAINST` | Double 1.5 px line in plum line colour (`#a53d9f` / `#dc82d4`), not-equal glyph tile at midpoint (20 px, plum tint) | | The only coloured edge. Reuses the contradiction kind from design-notes §3 |
| Proposed (not yet confirmed) | The relation's own line in `--ink-4`; its glyph tile gets a dashed outline. A relation with no tile (Backs up, Expands on) gets a dashed "+" tile while proposed | | Never colour alone. Proposed cards and rows use the same dashed outline |
| Several relations between two notes | One line, in the strongest style (tension first, then backs up, expands on, same question, cites, links, similar, tags). The line is the pair's card: a similar topic beside a link or a mark adds nothing to it | | The peek card lists them all. The status strip and the chips count a pair once, as the Table and the side panel do |
| Path | 2 px `--ink`, an arrowhead per step | | |
| Between collapsed areas | One line per pair, 1 to 3 px by count, `--rule-2`; tensions keep the double plum line with a count on the tile | | |
| Area label | Bricolage 650, 13 px, `--ink-2`; below it up to 3 keywords in Geist Mono 11 `--ink-3`, "·" separated | | Placed under the disc when the area is collapsed, under its hub note when it is open; collision-culled |
| Note label | Bricolage 500, 12 px, `--ink-2`, max 28 characters with ellipsis | | Shown by the LOD rules in §6.10 |
| Label halo | Every label on the canvas carries a 4 px stroke in the canvas colour | | A line never runs through a letter |
| Opened area | 1 px `--rule` circle 6 px outside its notes | | |
| Count on a collapsed area | Geist Mono 11, `--ink-3`, inside the disc. The name sits under the disc, so the two never collide | | |

Annotation hues other than plum are not used on the graph. They mean "the reader's kind of objection", and reusing them for relation types would blur that.

### 6.2 Connections panel (desktop, wide class, light)

Right column, 380 wide by default, replacing the margin notes while open (the margin's underlines stay in the text; the glyph gutter returns). The left edge drags (15 px hit strip, 48 dp on touch, resize cursor; ←/→ on the focused handle, Home for the default, double-click for the default), between 300 and 560 wide, kept across restarts. In a pane too narrow for the minimum panel plus a readable note the panel shrinks toward 300 first and only then becomes the phone sheet (§6.13). The Graph's side panel (§6.4) shares this width. Top to bottom:

1. **Header**, 44 high: "Connections" (Bricolage 650, 14), count in mono ("12"), an "Open in the Graph" icon button (Cmd+Shift+G), close (Esc). The count is the number of items under All (below) — every row or card the panel lists, proposed or confirmed alike.
2. **Filter chips**: All, Tensions, Related, Links, in one row at every width (300–560), each showing its count only when it has one (zero counts are hidden). One list stands under them; a chip other than All keeps only its items. Every item belongs to at least one chip besides All, All is exactly the union of the chips, and the header count, the chip counts, the top bar's Links button and the Graph's side panel all read the one counting function (§6.2, "Items and counts").
3. **Groups**, in this order, each heading (Bricolage 600, 12, `--ink-3`, count in mono at the right) directly above its own items and shown only when the group has some:
   - **Tensions**: confirmed pulls-against relations and proposed ones, proposals first as proposal cards (§6.20). A confirmed row is a card on `--well`: the other note's title (Bricolage 600, 13), date in mono, then two serif quotes, "This note:" and "Theirs:", each 2 lines max, 15 px Newsreader. Actions on hover or focus: Open (Enter), Open beside (Cmd+Enter), Confirm (A, writes `pulls_against`), Dismiss (D).
   - **Near this paragraph**: live hits for the caret paragraph (§1.6) as passage cards (below), or its working state with no heading (off, consent, downloading, verifying, loading, indexing, waiting, needs-download with its download offer, failed with Try again). Ready with nothing near there is no group at all. Under the Related chip only actual hits show; the working states belong to All. There is no word minimum: a short paragraph queries like any other, against the passage floor (raw cosine 0.50 on the static model — measured 15 Dec 2026: true matches 0.51–0.71, unrelated passages up to 0.44; showing nothing beats noise).
   - **Elsewhere in this note**: the similar-passage cards from the index, one per note, leaving out every note the near list already shows — one similar list, near first, no note twice.
   - **Related**: proposed same-question/backs-up/expands-on relations as proposal cards, then confirmed rows: same-question (title, then the two questions in serif); backs up / expands on (36 px rows with the same mono arrow as Links, so the row says which note backs up which: ← means the other note backs up this one; → means this note backs up or expands on the other); then shared citations (one "Same source" card per shared source: the other note's title in bold, the source in short, Open at the citation; several notes on one source share the card, each its own row); shared-tag chips (each with a count) at the end of the group.
   - **Links**: "Links to" and "Linked from" in one group, 36 px rows: title, a mono arrow (→ or ←), folder in mono; linked-here lines under their linking notes; proposed link-shaped relations as proposal cards.
   - There is no separate Proposed group: a proposal stands in its relation's group, under All and under its chip, always as the proposal card (§6.20) with Confirm / Not related, never as a bare row. Shared citations stand in Related as one "Same source" card per shared source — the other note's title in bold, the source in short (site and page, the full address on hover), an Open button like the other cards, opening the other note at its citation; several notes citing one source share a card, each note its own clickable row; a citation never hides a near passage from the same note, and one card counts as one item however many notes share it.
   - **Passage cards** (near and elsewhere): the other note's name and its passage only — plain readable text (Markdown structure stripped: emphasis, links, bullets, callouts, headings), three lines at most, no score bar, no repeated name, no "found on this device" line. Actions (Open; Not related on a near hit) show only on the picked card (raised surface, `--rule-2` border): picked by pointer, by Tab + Enter/Space, or on touch by the first tap, which picks and never opens.
4. **Footer**, mono 11 ink-3, at least 28 high and wrapping: the engine's real state this frame — "Looking for tensions…" while a check runs (a small pulse only while work runs and only with motion on), waiting and for what (indexing with its counts, a hold with its reason, no provider), "Up to date" with the real time it last landed ("updated 2 min ago"; the last check time is kept on this device across restarts, and while rechecks are still pending — after a prompt change or before the first check — the line says "Checks this note after your next edit" instead), off, paused with the reason, or failed as one short plain line with the action that helps ("Plan limit used up until 22 Dec" with **Change model**; offline or an unusable answer with **Try again**) from the one shared mapping `delu_reader::plain_llm_failure` — the same words the note bar's stopped state uses. A provider's raw error body is never shown anywhere; it goes to the call log only. No state is ever a fixed string.

Empty groups are not shown. An empty filter says what is empty there — "No tensions in this note", "Nothing related yet", "No links here" — never "No connections yet" while other chips hold items. Under All with nothing at all, the live group's state stands in their place, and a note with no connections at all still gets the hint to link with [[ or keep writing where the list would be.

**Items and counts.** An item is one row or card in the list: a confirmed relation hop, a proposal card, an elsewhere similar-passage card (one per note), a near-this-paragraph hit (one per note), a shared-tag chip, a Links entry (one per linking note, its linking lines under it), or a shared-citation row (one per source). A relation's chip follows its type, proposed or confirmed alike (pulls-against → Tensions; same question, backs up, expands on, similar, cites, tags, near hits → Related; links to, embeds, relates to → Links). Results landing in the engine redraw the panel at once — proposals, similarity, index progress, holds and failures, confirm and dismiss — with no click and no polling.

### 6.3 Local graph (the compass)

Deterministic, no physics, so it never moves on its own. The current note sits in the centre. Neighbours sit by relation type:

| Direction | Relation | Why |
|---|---|---|
| **West** | backs up, expands on | agreement on the left |
| **East** | pulls against | tension on the right, in plum |
| **North** | same question | what this note is asking |
| **South** | links, linked from, cites, similar | context underneath |

Within a sector, nodes sit on rings: ring 1 at 72 px for direct neighbours (108 px on the phone, where 72 px would put the south notes 23 px apart, under the 48 px touch target), ring 2 at 128 px for depth 2 (off by default). Order within a sector is by strength, strongest nearest the axis. West, east and north hold at most 7 nodes; south, the busiest, holds 5. The rest fold into a "+3" count node that opens the list. Labels show for every ring-1 node, wrapped to two lines beside west and east nodes (under them on the phone). A proposed neighbour sits in its relation's sector, drawn in the proposed style. Four faint axis labels in mono 10 `--ink-4` at the edges ("agrees", "pulls against", "asks", "context") show only where there is room, which is the docked Connections panel and the phone screen, and only until the user has opened the local graph three times.

Sizes: the panel width × 250 in the Graph's side panel (380 by default, §6.2); 358 × 372 on the phone (§6.13). Pinch zooms the local graph (§7.2); nothing else about it moves.

### 6.4 Graph: full view (desktop, wide class)

The editor pane becomes the graph. The sidebar stays. Anatomy:

- **Top bar**, 44: breadcrumb "Graph", then a scope button "All notes ▾" (or a folder), a search field "Find a note" (220 wide, key /), a layout switch "Links · Table" (a "Meaning" layout between them is v1.1 and is not drawn until it works; Table is §6.18), and on the right "Proposed 3" (only when there are proposals, §6.19), "Tensions 3" and the overflow menu.
- **Chip row**, 36: the relation filter chips (§6.8) and, at the right, "Only tensions". The row is also the legend.
- **Canvas**, fills the pane, `--paper`.
- **Side panel**, at the shared panel width (380 by default, §6.2), on the right, shown when a note is selected: title (Bricolage 650, 17), path in mono, word count and dates in mono, the local graph at panel width × 250 (no axis labels here), then the Connections groups as in §6.2. Buttons: "Open note" (Enter), "Focus" (Space), "Path from here" (P).
- **Zoom controls**, bottom right, 3 stacked 32 px buttons: +, −, "fit". Mono zoom level above them only while zooming.
- **Status strip**, 28: mono, "2,014 notes · 41 areas · 6,880 connections shown of 19,210 · on this device".
- **Loose notes**: a note with no connection is never a dot on the canvas, at any library size. The canvas draws connected notes only and "fit" fits those. A library with areas shows the pill, bottom left, 28 high: "Loose notes 63". A library with no areas, in an expanded or wide window, shows one row along the bottom instead (§6.6); compact and medium windows use the pill. Either opens one list of the loose notes in the side panel (§6.5a).

On open, the graph is at "fit": every connected note in view with 72 px margins (never past 100 %), the current note filled pear and its neighbourhood in full ink (frames `desktop-graph-10`, `desktop-graph-2000`). A big library reads as area discs there, and the area that holds the current note is open. The camera does not open zoomed on the note: that left the rest of the library off screen and the graph looked empty. Space (§6.9) is what centres on the focused note. The portrait tablet has one pane, so the selected note's panel is a drawer at the shared panel width over a flat scrim, shown after a pick (`tablet-portrait-graph`).

### 6.5 States of the Graph

| State | What shows |
|---|---|
| **Earlier-note search off** | The graph works from links, tags and citations only. A one-line notice above the canvas, `--paper-2` strip: "Similar notes and same questions need earlier-note search (30 MB, on this device)." Button "Turn on". Dismiss stores the choice |
| **No connections** (2 or more notes, none linked) | The same centred block: "Nothing to draw yet", "None of your 412 notes connect yet. Link two with [[ and the graph starts there." Only the empty state: no dots, no row |
| **Empty** (0 or 1 note) | Centred, max 360 wide: the Delu mark icon, "Nothing to draw yet", no sample text (none of it would be the user's), sans line "Write a few notes and link them with [[. The graph fills in as you go." The relation chips show as unavailable and carry no key hints |
| **Indexing** | The graph draws what it has (links are instant). The status strip reads "Reading notes for meaning · 640 of 2,014" in mono. No spinner, no progress animation; the number changes at most once a second. The Similar and Same question chips show as unavailable (outlined, faded) until the pass ends. Nodes whose meaning isn't known yet have no similar edges. Area labels appear when clustering finishes, all at once, with the 160 ms fade from design-notes §6 |
| **Layout settling** | Only on the first open after a large change. Nodes move for at most 1.5 s, then stop. Reduced motion: no movement; the final layout appears at once |
| **On battery** | No re-layout. New notes appear at the centre of their neighbours. Status strip adds "layout paused on battery · Tidy" (Tidy runs it once) |
| **Error** | If the meaning index fails to load, the graph falls back to links and says so in the strip: "Similar notes unavailable: model didn't load". Never a modal |

### 6.5a Loose notes

A note with no connection is listed, never drawn. The status strip counts both sides when loose notes outnumber connected ones: "412 notes · 7 connected · 405 loose".

- **Row** (no areas; expanded and wide): title "Loose notes · n" in mono 11 over a hairline, then as many of the most recently edited as fit on one line, 250 px each (ring, title 13/500), then a "+n more" button (24 high, radius 6, `--raised`, 1 px `--rule-2`, 12/600 `--ink-2`).
- **Pill** (areas, or compact and medium windows): "Loose notes n", bottom left.
- **List**: the title, "+n more", the pill and the palette command "Loose notes" open it in the side panel: 44 px head (ring, "Loose notes", count, close), one help line "Not tied to anything yet. Link one with [[ and it joins the graph.", rows 36 high (48 on touch) with the ring, the title 13/500 and the folder in mono 11, grouped by when they were last edited ("This week", the month, "Earlier in 2026"), newest first, virtualised; a 28 px foot "405 loose · newest first". The first row is selected; ↑ and ↓ move, ↵ opens the note, Esc closes the list.

### 6.6 A 10-note library

Everything fits. No areas (areas need at least 12 notes and 2 clusters of 3). Every node is labelled. Every edge type in the filter is drawn. Layout is the force layout, fit to the pane with 72 px margins. Loose notes line up along the bottom edge in the row of §6.5a, so they read as a list, not as scattered dots. Once a library has areas, they move into the "Loose notes n" pill (§6.4). The status strip counts pairs, one a line: "10 notes · 12 connections".

### 6.7 A 2,000-note library and the hairball-avoidance state

Default view at "fit" zoom:

- Notes are grouped into **areas**. At far zoom each area draws as one disc (radius by `sqrt(size)`, `--paper-3` fill, `--rule-2` 1 px ring) with its count inside and its label under it. Edges between areas are aggregated into one line per pair, 1 to 3 px by count, `--rule-2`. Contradictions between areas draw as one plum double line with a count on its glyph tile.
- Zooming in past an area's threshold (its disc reaches 160 px wide) replaces the disc with its notes inside a 1 px `--rule` circle. The area that holds the current note opens in place at fit zoom. Labels appear by the LOD rules in §6.10.
- Similar edges are never drawn globally; they appear only around a focused note.

**Hairball guard.** If the drawn edge count in view would exceed 4 × the drawn node count, or 3,000, the graph does not draw them all. It shows edges only between areas, plus all edges of the focused note, and the status strip says "Showing area links only · Show all" (mono, the last two words a text button). "Show all" draws everything at 1 px `--rule` until the next zoom. This is the designed state for large libraries, not an error.

### 6.8 Filters by relation type

A row of chips under the Graph top bar (its own 36 px row) and in the Connections header overflow: "Links", "Similar", "Same question", "Cites", "Tags", "Backs up", "Expands on", "Pulls against". Each chip carries its line sample (a 20 to 30 px stroke in the edge style) so the row doubles as the legend. Chips are 24 high on desktop and 36 on touch; on is `--ink` text on `--paper-3`, off is `--ink-3` on `--paper` with a `--rule-2` border and a faded sample, unavailable is `--ink-4` with a `--rule` border. Keys 1 to 8 toggle them in order; the key caps show on the chips whenever a keyboard is attached. A "Only tensions" preset (key T) sits at the right end of the row: it turns everything off except Pulls against and dims notes with no tension. On the phone the row moves into a filter sheet (§6.13); on a portrait tablet it scrolls sideways.

The status strip always says what a filter hides, and offers the way back: "Similar hidden", "7 types hidden · Show all types". (Reflect users lost trust when a graph silently missed notes; research §1.)

Filters by scope: a folder, a tag (`#` prefix in the search field), or "edited in the last 30 days". Saved views ("perspectives" in Neo4j Bloom terms) are v1.1.

### 6.9 Focus and neighbourhood view

Selecting a note (click, Enter, or tap) focuses it:

- The note gets the pear fill. Its depth-1 neighbours keep full colour and labels. Everything else dims to `--rule-2` (it stays in place, for context).
- Depth control in the side panel: "1 · 2 · 3" (keys [ and ] step it).
- Space re-centres the camera on the focused note in 160 ms (instant with reduced motion).
- Hovering or keyboard-focusing an edge shows a peek card (popover, 320 wide, one shadow): the relation label in sans, the two quotes in serif with their note titles in mono, the source ("from your link", "found by meaning · 0.62", "from Delu, 14 Mar"), and for derived edges "Not related" (D). On a proposed edge the card is the proposal card (§6.20, 340 wide) with "Confirm" (A).

### 6.10 Level of detail

| Zoom (px per layout unit) | Draws |
|---|---|
| Far (areas under 160 px wide) | Area discs, area labels, aggregated area links, tension lines between areas |
| Mid | Note dots, labels for notes with radius ≥ 6 px or degree in the top 5 % of the view, one label per 120 × 32 px screen cell, the focused neighbourhood always labelled |
| Near | All labels that fit without overlap, edge glyph tiles, arrowheads |

Labels never overlap: a screen grid keeps one label per cell, ranked by focus, then degree, then recency. At most 80 labels are drawn per frame.

**Semantic stages and depth (G5, the camera that knows the zoom).** The stages are thresholds on the zoom (px per layout unit), not a shader: hubs (a note with 4 or more relations) are named from 0.42, every note from 0.80, each fading in across a 0.16 band (so labels are fully readable at 0.96, the mockup's threshold in `docs/plans/gpu-ui-ideas.html`). Below the note stage a hub keeps its ink while a leaf is a 2.5 px `--rule-2` dot and a line to a leaf is a faint rule; tensions and the focused note's lines keep their own style, so the shape of the graph still reads. A small graph (24 connected notes or fewer) is always at the near stage. While the camera flies to a place (a zoom button, Fit, an area opening, a recentre: 160 ms `ease_move` at Gentle, the 420 ms camera spring at Playful, instant at Off) the edges sit on a plane at 0.92 and the labels on one at 1.06, sliding at most 4 px against the note plane; at rest the planes coincide exactly and the stored camera costs nothing. A pan, a wheel and a pinch stay direct. Contracts and the frame benchmark live in `scene.rs` (`HUB_ZOOM`, `NOTE_ZOOM`, `Depth`) and `ui/perf_tests.rs`. Orca web frames at 1440 and 390, Playful and Gentle, and the three label stages: `docs/screenshots/g5/`.

### 6.11 Path between two notes

From the side panel's "Path from here" (P), then pick a second note by clicking it or by typing in the search field:

- On the graph, the path's nodes and edges draw in `--ink`, 2 px, everything else dims.
- The side panel becomes a **vertical chain**: each step is a note title (Bricolage 600, 13) and, between steps, the relation label in sans with the evidence passage in serif (2 lines). Example: "Stop making cities build parking" → links to → "Shoup — The High Cost of Free Parking" → similar (0.58), "*Free parking is a subsidy paid by everyone*" ↔ "*the bill is folded into rents*" → "Flat hunt — shortlist".
- "Another route" shows the next shortest path that avoids the middle note. "Only use…" restricts the path to chosen types. Default: everything but Tags.
- **A line that joins the two notes directly is left out.** The question a path answers is "what else connects these?", and for the essay and "Flat hunt — shortlist" the shortest path would otherwise be their tension. The panel says so in one line ("These two also pull against each other directly. That line is left out here, so the path shows what else joins them.") and the status strip names what was not used ("Tags and Pulls against not used").
- No path: "These notes don't connect yet." Nothing is proposed.

### 6.12 Tensions

A full view inside the Graph ("Tensions 3" in the top bar), also reachable from the palette. It lists tensions, never invents them. In this view the chip row is replaced by a view row: "Show: All notes · Only this note", "Sorted: Most recent first", and the move keys.

- **Headed by the two notes**: a header row per tension, the titles of the two notes the quotes come from ("Some people just see better ≠ Talent is a rumour"), in Bricolage 650 15 with the plum glyph. In mono below it, when the two notes sit in different areas, the two area names ("Parking reform ≠ Flat hunt"), then what they disagree "on": the 2 to 4 keywords both quotes share (e.g. "on: parking · flat · street"). These keywords are taken from the two passages, never generated.
- Under it, one card per tension: two wells side by side on desktop (stacked on phone), each with the serif quote, the note title and the note's own date (its `created`, the same date the margin card shows) in mono, and "open" links. Between them the not-equal glyph. Below, if Delu wrote a question for the author when it found the contradiction, that question is shown in sans, exactly as in the margin note. Actions: Open both side by side (Enter), Confirm (A: keeps the tension as a relation and writes `pulls_against` to the first note, §8.4), Dismiss tension (D: marks the edge dismissed; the margin note follows the existing dismiss rules), Pin (P).
- Sorted by most recent first, with a filter "only this note" when opened from a note.
- Empty: "No tensions found. Delu looks for them while you write." If the reader is off: "Turn on Delu to look for tensions."
- Tensions come from two places: Delu's contradiction margin notes (drawn in full plum as soon as the note exists, because the user has already been shown it in the margin), and relation checks (§11), which arrive as Proposed and turn plum when confirmed.

### 6.13 Phone (compact, 390 × 844)

- **Connections sheet**: opened from the status chip in the note's top bar (the graph icon, the count and, if there is a tension, the plum glyph), from the end-of-note section, or from the dock's overflow. Content height first (max 60 %), full height on drag. At content height the seven groups do not fit, so they flatten: a tension keeps its card with the two quotes stacked, and everything else is one 48 px row with its line sample, the title and the relation name ("proposed", "same question", "backs up"), proposals first. Full height brings back the group headers and quotes of §6.2. Segmented "List · Graph" at the top.
- **Local graph, full screen**: pushed screen with back. The compass at 358 × 372 with a 108 px ring, centred; west and east labels sit under their notes. Tap a node to select it: a card at the bottom shows the relation, the note, its two quotes as a row that swipes sideways, and "Open", "Make centre", "Dismiss". Double-tap also makes it the centre; "Make centre" is the visible control for that gesture.
- **Graph**: pushed from the library header. Canvas full screen under a 48 px top bar (back, "Graph", search, filter button). Filter chips live in a filter sheet. Selecting a note raises a **peek sheet** (content height, 308 px: the title row, three 44 px actions and three 48 px rows): title, counts, "Open", "Focus", "Path", and the top 3 connections. Drag up for the full Connections list.
- **Tensions**: a pushed list, cards stacked.
- **Path**: pushed screen with the vertical chain only; a "See on graph" button.
- One-finger drag pans. Pinch zooms on the Graph canvas and on the local graph, and nowhere else (the one exception to design-notes §11.6, which keeps pinch away from text). Zoom buttons stay visible on the Graph, because every gesture has a visible control.
- **Proposed relation**: a sheet at content height with the proposal card's parts stacked (§6.20): relation and title, the two quotes in wells, the check line, the reader's line, then "Confirm", "Not related", "Open" at 48 px, and the hint "Confirm adds supports: to this note's frontmatter. Undo for 8 seconds." After Confirm the sheet closes and the toast sits above the dock.

### 6.14 Tablet

- **Portrait (820 × 1180, medium)**: the Connections panel is not a column. It opens as the in-flow card under the title (like the medium-class margin card), or as the 320 drawer from the right when invoked from the graph. The Graph is full width with the side panel as a shared-width drawer over the canvas, flat scrim. The chip row scrolls sideways.
- **Landscape (1180 × 820, expanded)**: as desktop with the library closed: graph plus the shared-width side panel. With the library pinned, the side panel becomes the peek sheet pattern at 480 wide, anchored bottom right.
- Touch metrics apply whenever the pointer is coarse (design-notes §11.5): nodes get 48 px hit areas; when two hit areas overlap, a tap opens a small chooser listing the overlapping notes. Key caps show on chips and actions only while a hardware keyboard is attached.

### 6.15 Dark theme

Same tokens in their dark values. Pear focus fill becomes `#e2df50` with `--hl-ink` label text on it if the label sits inside. Plum line becomes `#dc82d4`. Area discs use dark `--paper-3`. Check: `--rule-2` edges on dark paper must stay at least 1.5:1 so they read as structure without competing with text; the focused edges in `--ink-3` are 6.0:1.

### 6.16 Onboarding

No tour. Three moments:

1. **First open of the Graph** with at least 12 notes: a small card, top left of the canvas, 320 wide, dismissible: "Your notes, grouped by how they connect. Areas are named after their folder, or their most connected note. A dashed line is a relation Delu proposes; it counts only if you confirm it." Buttons: "Show tensions", "Got it". A library of 12 notes or more with no areas gets a second wording instead (never both): "7 notes connect so far. The graph draws the notes that connect. The other 405 are loose. They wait in a row at the bottom instead of floating about, and each one joins in the moment you link it with [[." Buttons: "Show loose notes", "Got it". Dismissing it is kept across launches.
2. **First time the status chip shows a tension**: nothing extra. The plum glyph and the count are the signal.
3. **Earlier-note search off**: the notice in §6.5 is the only prompt.

### 6.17 Settings

A new section "Connections and graph" in Settings (desktop section list; phone pushed screen). The settings window keeps its 1180 × 820 layout, where this section is one scrolling column; the mockup frame is drawn at 1440 × 1100 like the other desktop frames, in two columns.

| Setting | Default | Notes |
|---|---|---|
| Show connections count in the top bar | On | |
| Find similar notes | On when earlier-note search is on | Uses the existing model |
| Same-question detection | On | |
| Ignore these folders for similar and same question | Journal | Notes stay on the graph, with links only |
| Your relation keys | Written on Confirm and read: `supports` → backs up; `expands_on` → expands on; `pulls_against` → pulls against; `same_question` → same question. Also read, never written: `related` → related; `up` → related; `contradicts` → pulls against; `elaborates` → expands on | Each key is a list of `[[wikilinks]]`. "Add a key" adds a read-only alias. The four written keys are fixed |
| Source notes | notes with `type: source` or in "Reading notes" | Drives Cites |
| How many similar notes per note | 5 (3 to 10) | |
| Lay out the graph on battery | Off | |
| Reduce motion | follows the OS | |
| Find relations with your model | On (never chosen) | On once a provider is connected and consent answered yes; a chosen off stays off. Sends two short passages per pair, never the library (§11) |
| Relation checks per hour | 6 (1 to 12) | Their own cap. The cost counts toward the one daily dollar cap set for Delu |
| Check the whole library once | button "Show estimate" | Shows the number of checks and a cost estimate before anything is sent (§11.3) |
| Confirming writes the relation to the note | Always on (locked switch) | One frontmatter key, as your own edit, with undo (§8.4). Not optional: it is what makes the relation visible to Obsidian and other tools |
| Rebuild the graph | button | Deletes the cache and rebuilds; user relations in `.delu/` are kept |

Under the rows the section shows the full legend ("How relations are drawn": every line style with its source, ending with "proposed, not yet confirmed · your model") and a privacy line with the lock icon: what runs on the device, where the reader's reasons and your decisions live (`.delu/graph/`), and that a relation you confirm is the only thing added to a `.md` file.

### 6.18 Table view (accessible equivalent)

A third layout choice "Table" in the Graph top bar: a sortable table of relations, one row per edge: From, Relation, To, Source, Strength, Evidence (first quote, serif). Source is who made the relation: "you" (links, tags, sources), "your key" (frontmatter), "Delu" (similar, same question) or "reader". Strength shows a bar and a score for computed relations and a dash for authored ones. A shared-tag row shows the tag in mono where the passage would be. A proposed relation is a row like any other, with the dashed sample and "backs up · proposed". Filter chips apply. Sorting by any column. It is the screen-reader and keyboard-first path, and the best view for tidying.

### 6.19 Proposed relations (the queue)

After a pass over the library there can be many proposals, so they have a view of their own beside Tensions ("Proposed 3" in the top bar, `> Proposed relations` in the palette). It reads like Tensions.

- A view row replaces the chip row: "Show: All notes · Only this note", "Relation: All ▾", and the move keys.
- Grouped by relation: "Backs up · Expands on", "Pulls against", "Same question". Under a Pulls against group, the mono "on:" keywords as in §6.12.
- One card per proposal: two wells side by side (stacked on the phone) with the serif quotes, the note titles and dates in mono and "open" links; between them an arrow for a directed relation or the not-equal glyph in `--ink-3` for Pulls against. Below: the check line "both passages found word for word · left backs up right" (mono, check icon), then the reader's one-line reason in sans with the Delu mark icon and "Delu · shown here only" in mono.
- **Left and right.** For Backs up and Expands on the left note is the one that backs up or expands on the right one, and the left note gets the key. Pulls against and Same question have no direction; the more recently edited note sits left and gets the key.
- Actions on the focused card: Confirm (A), Not related (D), Open both side by side (Enter), and in mono what Confirm will do: "adds `supports:` to the left note's frontmatter".
- Status strip: "3 proposed", "relation checks: 2 of 6 this hour", "$0.03 of $1.00 today, shared with Delu", and the keys at the right.
- Empty: "Nothing proposed. Relation checks run while you write." If it is switched off: "Turn on Find relations with your model in Settings."
- Unobtrusive: proposals arrive silently, as a count in the chip and on "Proposed". No toast, no badge animation.

### 6.20 The proposal card, Confirm and undo

**The proposal card** is the one shape a proposed relation takes: as the peek card on a proposed line (340 wide), as a card in the queue, and — in the panel's compact gallery shape — in the Connections list (380 by default) and as a sheet on the phone. Raised surface with a 1 px `--rule-2` outline in the panel (a **1 px dashed `--ink-4` outline** on the peek card, the same "not yet confirmed" mark as the dashed tile). The panel card, top to bottom:

1. **Kind row**: the relation's glyph tile and label in sans 12.5/600, phrased from the note you are in ("Pulls against", "Backs up this note"); at the right, ink-3 "Suggested".
2. **The other note's title** (Bricolage 650, 14).
3. **Theirs**: the other note's passage in serif 15/21 `--ink-2`, plain text, three lines at most.
4. **The ask**: Delu's reason in sans 13 — a question or an observation in Delu's margin voice ("Both call a rule a hidden tax. Is this essay the evidence that note leans on?"). It has no copy-to-note or insert action.
5. **Actions**, always shown (a proposal is a decision waiting, not a row to pick): Confirm (primary), Not related, Open.

The peek and queue cards keep the detailed shape: both quotes ("This note" / "Theirs", up to 3 lines each) and the check line "both passages found word for word" (always there, because a proposal whose quotes are not found is dropped before it is shown, §11.2), the reader's reason with its "Delu · shown here only" footer, and under the actions the line for what Confirm will do ("Confirm adds `supports:` to this note's frontmatter").

**Confirm** does three things at once: writes the key to the note (§8.4), appends a `confirmed` event (§8.3), and moves the row to its group (the relation now draws in its normal style). Then:

- **Toast**, bottom centre of the editor (above the dock on the phone), 8 seconds: check icon, "Added `supports` to this note's frontmatter", button "Undo" (Cmd+Z). One line, one action, as design-notes asks of toasts.
- **In the note**, the properties row gains the key as a linked chip; in source view the frontmatter shows the new lines:

```yaml
---
status: draft
tags: [cities, housing]
supports:
  - "[[Minimum lot sizes are the same trick]]"
---
```

- **Undo** is offered three ways: the toast for 8 seconds, Cmd+Z as one step in the note's own undo history, and later "Remove relation" on the confirmed row. All three run the same inverse edit (§8.4).
- **Not related** writes nothing to any note. The pair is not proposed again unless one of the two passages changes.
- If the write cannot be made (the frontmatter is not valid YAML, or the file is read-only) the relation stays Proposed and the toast says why in one line: "Couldn't add to the frontmatter: the header isn't valid YAML." Confirm never succeeds without the write.

---

## 7. Interactions

### 7.1 Keyboard (desktop and tablets with a keyboard)

| Keys | Where | Action |
|---|---|---|
| Cmd+Shift+G | anywhere | Open the Graph centred on the current note |
| Cmd+Shift+C | editor | Toggle the Connections panel |
| Tab / Shift+Tab | Graph | Move through chrome, then into the canvas; in the canvas Tab cycles the focused note's neighbours in list order |
| Arrow keys | Graph | Move focus to the nearest neighbour in that direction (spatial); in the local graph, arrows move between sectors |
| Alt+Arrow | Graph | Follow an edge of a type: Alt+← agreement, Alt+→ tension, Alt+↑ same question, Alt+↓ context (matches the compass) |
| Enter | Graph, list | Open the note (Cmd+Enter: open beside) |
| Space | Graph | Focus and centre on the selected note |
| [ and ] | Graph | Depth −/+ |
| 1–8 | Graph | Toggle relation types; T: only tensions |
| / | Graph | Search a note |
| P | Graph | Path from the selected note (then pick a target) |
| A | Proposal card, peek card on a proposed line, queue, tension | Confirm: keep the relation and write it to the note's frontmatter |
| D | Peek card, proposal, tension | Not related / dismiss |
| Cmd+Z | after Confirm | Undo the frontmatter write (also "Undo" on the toast, 8 s) |
| G | contradiction margin note | See in graph |
| + / − / 0 | Graph | Zoom in, out, fit |
| Esc | Graph | Clear path, then clear focus, then close the graph |

Every action also exists in the palette.

### 7.2 Touch

| Gesture | Where | Result |
|---|---|---|
| Tap | node | Select, raise the peek sheet |
| Double tap | node | Focus and centre (on the local graph: make it the centre). The "Focus" and "Make centre" buttons do the same |
| Long press | node | Menu: Open, Open beside (tablet), Focus, Path from here, Copy link |
| Tap | edge glyph tile | Peek card with the two quotes |
| One-finger drag | canvas | Pan |
| Pinch | Graph canvas, local graph | Zoom. Allowed on these two and nowhere else |
| Long press then drag | node | Move and pin it (v1.1; pinned nodes show a 6 px pin dot) |
| Swipe left / right | tension card | Dismiss / pin (same as margin cards) |
| Tap | "Undo" on the toast | Take the frontmatter write back |
| Swipe down | sheet | Close |
| System back | anywhere | Same as Esc |

### 7.3 Screen readers

GPUI's web build exposes one canvas (BRIEF §3.3), so the graph itself cannot be read on the web today. The Connections list and the Table view are the outline: each row reads as "Pulls against: Flat hunt, shortlist. This note: … Theirs: …". On native builds, the same list is the accessible tree as soon as GPUI exposes one. Focus moves announce the relation, direction and count: "Flat hunt, shortlist. 3 connections. Pulls against this note." This limit is accepted on the web build (§15.1).

---

## 8. Data model

### 8.1 Schema (Neo4j style)

```text
(:Note {id, path, title, folder, created, modified, words, degree, area})
(:Tag {name})
(:Area {id, label_note, keywords[], size, level})
(:Question {note, block, quote, anchor})          // a "?" sentence, verbatim
(:Source {key, kind: note|url|doi, title})
(:Claim {note, block, quote, anchor})             // later (§11.7), verbatim span only

(:Note)-[:LINKS_TO {block, alias, embed, count}]->(:Note)
(:Note)-[:EMBEDS {block}]->(:Note)
(:Note)-[:TAGGED]->(:Tag)
(:Note)-[:CITES {block}]->(:Source)
(:Note)-[:RELATES_TO {key}]->(:Note)               // your frontmatter keys
(:Note)-[:IN_AREA {weight}]->(:Area)
(:Note)-[:ASKS]->(:Question)
(:Question)-[:SAME_QUESTION {score}]-(:Question)  // undirected
(:Note)-[:SIMILAR_TO {score, csls, mutual, evidence[]}]-(:Note)   // undirected
(:Note)-[:PULLS_AGAINST {evidence[], annotation, model}]-(:Note) // undirected
(:Note)-[:SUPPORTS {evidence[]}]->(:Note)
(:Note)-[:EXPANDS_ON {evidence[]}]->(:Note)
(:Claim)-[:PART_OF]->(:Note)                      // later
(:Claim)-[:SUPPORTS|PULLS_AGAINST|EXPANDS_ON]->(:Claim)   // later
```

```text
             TAGGED            CITES
   (Tag)<─────────(Note)───────────>(Source)
                  │ ▲  │
       LINKS_TO   │ │  │ ASKS          SAME_QUESTION
       EMBEDS     ▼ │  ▼           ┌──────────────┐
       RELATES_TO (Note)  (Question)──────────(Question)
       SIMILAR_TO   │
       PULLS_AGAINST  │ IN_AREA
       SUPPORTS     ▼
       EXPANDS_ON (Area)
```

**Every edge carries** these common properties:

| Property | Type | Meaning |
|---|---|---|
| `id` | ULID | Stable across rebuilds when the evidence is the same (derived from type + endpoints + evidence hash) |
| `type` | enum, `#[non_exhaustive]` | As above |
| `origin` | `Authored` / `Computed` / `Reader` | You wrote it, Delu computed it, or Delu found it |
| `status` | `Live` / `Proposed` / `Confirmed` / `Dismissed` / `Stale` / `Removed` | Authored and computed edges are Live, and so are tensions that come from a contradiction margin note. Relation-check edges are Proposed until you confirm. Removed is a confirmed relation the user took back |
| `weight` | f32 in 0..=1 | Strength, for layout, ranking and paths |
| `evidence` | list of `{note, block, anchor}` | Verbatim quotes, as W3C text-quote anchors (delu-annot `Anchor`) |
| `basis` | blake3 of both endpoints' relevant blocks | When it changes, the edge becomes Stale and is re-derived lazily |
| `at` | Unix ms, injected clock | When it was derived or decided |
| `model` | string, optional | For reader edges |
| `reason` | one line, at most 140 characters, optional | Delu's question or observation on a proposed edge (§11.2). Display only |

Two properties hold words the reader wrote: `reason` on a proposed edge and, for contradictions, the reader's existing `question_for_author`, which is already shown in the margin today. Both are display only. Neither has a path into a note (§8.2, §8.4). Everything else in the graph is the user's own text (quotes, titles) or a number.

**Granularity.** Nodes are notes. Evidence is at block level. Block nodes are never drawn; the quotes are. (Logseq users were confused by a graph that ignored block links; research §1.)

### 8.2 Rust types (sketch, for `delu-graph`)

```rust
pub struct NoteKey(VaultPath);          // newtype; NoteId when the note has one
pub struct EdgeId(Ulid);
#[non_exhaustive] pub enum EdgeType { LinksTo, Embeds, Tagged, Cites, RelatesTo, SimilarTo,
    SameQuestion, PullsAgainst, Supports, ExpandsOn }
/// The relation types Confirm can write. as_key() is the frontmatter key: the type in snake_case.
#[non_exhaustive] pub enum RelationKey { Supports, ExpandsOn, PullsAgainst, SameQuestion }
#[non_exhaustive] pub enum Origin { Authored, Computed, Reader }
#[non_exhaustive] pub enum Status { Live, Proposed, Confirmed, Dismissed, Stale, Removed }
pub struct Evidence { pub note: NoteKey, pub block: BlockId, pub anchor: delu_annot::Anchor }
pub struct Reason(String);              // private field; one line, at most 140 chars; display only
pub struct Edge { id: EdgeId, ty: EdgeType, from: NodeIx, to: NodeIx, origin: Origin,
    status: Status, weight: f32, evidence: Vec<Evidence>, reason: Option<Reason>,
    basis: [u8; 32], at: i64 }
pub trait GraphEngine { /* §8.5 */ }
```

`Edge` has no field for replacement or suggested text, the same guarantee as the annotation schema (BRIEF rule 3). `Reason` is the one generated string on an edge. Its only readers are the UI and the JSONL writer. The function that writes a note (§8.4) takes a `RelationKey` and two `NoteKey`s and no string, so nothing the model wrote can reach a note. A test on the public API checks this (§13).

### 8.3 On disk

Two kinds of data, kept apart, following "files are the truth" and "the cache can be deleted at any time".

**A. Decisions, in the vault, synced** (`.delu/graph/`, append-only JSONL, union-merged like annotations):

```text
.delu/graph/relations.jsonl     append-only: proposals, confirmations, dismissals, removals
.delu/graph/views.jsonl         saved views and pinned positions (v1.1)
```

```json
{"ev":"dismissed","edge":"01JF…","type":"similar_to","a":"Essays/stop-making-cities-build-parking.md","b":"Journal/2026-03-14.md","basis":"b3:9f2c…","by":"user","at":1764806400000}
{"ev":"proposed","edge":"01JG…","type":"supports","a":"Essays/stop-making-cities-build-parking.md","b":"Reading notes/minimum-lot-sizes-are-the-same-trick.md","evidence":[{"note":"…","block":"p6","exact":"A parking mandate is a tax nobody voted for","prefix":"…","suffix":"…"},{"note":"…","block":"p2","exact":"…","prefix":"…","suffix":"…"}],"reason":"Both call a rule a hidden tax. Is this essay the evidence that note leans on?","basis":"b3:71aa…","by":"ai","model":"mock","at":1764806500000}
{"ev":"confirmed","edge":"01JG…","wrote":{"note":"Essays/stop-making-cities-build-parking.md","key":"supports","target":"Minimum lot sizes are the same trick"},"by":"user","at":1764806600000}
{"ev":"removed","edge":"01JG…","by":"user","at":1764806700000}
```

Rules: the file is **append-only**: a line is never rewritten or deleted, and undoing a decision appends a new event. One event per line; an edge's state is the fold of its events (as `delu-annot` folds annotation events); merge is a union deduplicated by event id; `delu-sync` adds `.delu/graph/*.jsonl merge=union` to `.gitattributes`. Tensions that come from a contradiction margin note are **not** copied here: they are read from the existing annotation sidecars, so there is one source of truth; only a decision about one (confirmed, dismissed) is logged. The log is also the history the reader's `history` tool reads (§11.4).

**Where the truth is.** This replaces the SQLite store BRIEF §3.2 first planned: the graph lives in memory, and on disk there are only the notes, this log and the cache below. A confirmed relation exists because its key is in the note's frontmatter; the log holds its evidence, the reader's reason and its history. If the wikilink is deleted by hand or in Obsidian, the edge is gone on the next read, Delu appends `removed` with `"by":"file"`, and the pair is not proposed again until a passage changes. A key typed by hand is an authored relation with no log entry.

**B. Derived cache, never synced** (app data on desktop and Android, OPFS on the web, keyed by a vault id):

```text
graph/<vault>/manifest.json     format version, model id, corpus stats, mean vector, top-2 PCs
graph/<vault>/vectors.i8        note and block vectors, int8 + scale (FlatIndex layout)
graph/<vault>/knn.bin           top-k neighbour lists per note, with scores
graph/<vault>/areas.json        area membership, labels, resolution, seed
graph/<vault>/layout.bin        last positions per note (f32 x, y), per layout
```

Every cache file stores the content hash of what it was built from, so a stale cache is detected and rebuilt in place. Deleting the folder costs a rebuild, nothing else.

**Typed links you write** are read from frontmatter list keys (the four written keys plus the read-only aliases in §6.17) and Dataview-style inline fields (`supports:: [[X]]`) if present. Delu writes a key in exactly one situation: when you confirm a relation (§8.4). Inline fields are never written.

### 8.4 The frontmatter write and its undo

Confirming a relation **always** writes it to a note's frontmatter. The write is the user's action: it runs only from Confirm (the A key, the button, the tap). There is no automatic path and no "confirm all". The reader cannot call it: relation checks have read-only tools and no write path (§11.4).

| Rule | Detail |
|---|---|
| Key | The relation type in snake_case: `supports`, `expands_on`, `pulls_against`, `same_question`. Fixed, not configurable |
| Value | A YAML list of wikilinks, each a double-quoted string: `"[[Note]]"`. The link text is what Delu writes for any wikilink to that note: the file name without its extension, with the folder path only when the name alone is ambiguous. No alias, no heading |
| Why this shape | Obsidian shows a list of quoted wikilinks as a linked list property, and its backlinks see it. relate's Markdown codec reads a frontmatter key that holds wikilinks as a relationship of that type, so the optional adapter (§8.5) gets the same edge with no translation |
| Which note | Directed relations (`supports`, `expands_on`): the note that backs up or expands on the other. Undirected ones (`pulls_against`, `same_question`): the note you confirm from (the current or focused note; in the queue, the left note). One note is written, never both; Delu reads the key from either side |
| What is touched | Only that key. Every other byte of the file stays as it was: other keys, comments, key order, quoting, blank lines, line endings, the body |
| Undo | Always possible (below) |

**The edit is one splice.** `delu-md` computes a byte offset, the bytes to insert and, in one case, a range to replace. BRIEF §3.2 already asks for this ("edit our own key by string splice so user comments survive").

| The frontmatter has… | The splice |
|---|---|
| no frontmatter at all | Insert a new block at the top of the file (after a byte-order mark if there is one), using the file's own line ending: `---`, the key, one item, `---` |
| no such key | Insert the key line and one item line directly before the closing `---` |
| the key as a block list | Insert one item line after the last item, copying the indent and dash style of the items already there |
| the key as a flow list (`supports: ["[[A]]"]`) | Insert `, "[[Note]]"` before the closing `]` |
| the key with no value (`supports:`) | Insert one item line under it |
| the key as one scalar (`supports: "[[A]]"`) | Replace the key's value with a block list holding the old value and the new one. The only case that changes existing bytes, and they belong to the key |
| the target already listed, in any link form that resolves to the same note | No write. The relation is confirmed against the key that is already there |
| YAML that does not parse, or a read-only file | No write. Confirm fails, the relation stays Proposed, and one line says why (§6.20) |

Example, before and after confirming "this note backs up Minimum lot sizes are the same trick":

```yaml
---                          ---
status: draft                status: draft
tags: [cities, housing]      tags: [cities, housing]
---                          supports:
                               - "[[Minimum lot sizes are the same trick]]"
                             ---
```

**How it is applied.** If the note is open, the splice goes through the editor's buffer as one undo step and is saved by the normal splice-only save. If it is not open, `delu-core` writes it with the same check as any save: the file's content hash must match what was read, otherwise it is read again and the splice recomputed once. To git and other sync tools it is an ordinary Markdown edit.

**Undo.** The splice is stored with its inverse. Undo is offered three ways (§6.20): the toast for 8 seconds, Cmd+Z in the note's undo history, and "Remove relation" later. All three do the same thing:

1. If the inserted bytes are still in the file exactly as written, remove exactly those bytes (and restore the replaced scalar, in that one case). When nothing else changed in between, the file is byte-identical to what it was before Confirm.
2. If the user has edited the key since, remove only the list item that points at the target; if that leaves an empty list under a key Delu created, remove the key too.
3. Append `removed` to the log. After the toast or Cmd+Z the relation is Proposed again. After "Remove relation" it is Removed and is not proposed again unless a passage changes.

**Where the code lives.** `delu-md::frontmatter::add_relation(src: &str, key: RelationKey, target: &WikiTarget) -> Result<Splice, FrontmatterError>` and `remove_relation`: pure functions, no I/O, wasm-clean, no panics on bad YAML. `delu-core` applies the splice. `delu-graph` never writes a note. Tests: bytes outside the splice are identical for every case in the table (property test over real-world frontmatter, CRLF and BOM included); add then undo returns the original bytes; a second Confirm of the same pair writes nothing.

### 8.5 One engine trait, two engines

Everything that asks the graph a question (the UI, relation checks, the reader's tools, evals) goes through one trait. It replaces the `IdeaStore` of BRIEF §3.2.

```rust
pub trait GraphEngine {
    fn apply(&mut self, batch: &[GraphChange]) -> Result<(), GraphError>;            // upsert and remove notes and edges
    fn neighbours(&self, q: &NeighbourQuery) -> Result<Subgraph, GraphError>;        // seeds, types, depth 1..=3, direction, statuses, limit
    fn path(&self, q: &PathQuery) -> Result<Option<Path>, GraphError>;               // from, to, types, max_hops, skip_direct
    fn similar(&self, q: &SimilarQuery) -> Result<Vec<Scored<NoteKey>>, GraphError>; // by note or by passage, k
    fn tensions(&self, q: &TensionQuery) -> Result<Vec<EdgeView>, GraphError>;       // for a note, an area or the library
    fn history(&self, q: &HistoryQuery) -> Result<Vec<RelationEvent>, GraphError>;   // decisions on a note or a pair, optionally as of a time
    fn capabilities(&self) -> Capabilities;                                          // { cypher, max_hops, … }
    fn cypher(&self, q: &CypherQuery) -> Result<Rows, GraphError>;                   // GraphError::Unsupported unless capabilities().cypher
}
```

| Engine | Crate | Runs on | Role |
|---|---|---|---|
| `PetgraphEngine` (default) | `delu-graph`, on `petgraph` 0.8 `StableGraph` | Every platform, the web build included | The core. All typed queries; history is a fold of the log |
| `RelateEngine` (optional) | `delu-graph-relate`, cargo feature `relate`, off by default | Native desktop first | A Cypher adapter over relate (Neo4j's embedded graph database). It loads the same notes and the same log, and adds `cypher` and richer as-of queries |

**No lock-in.**

1. The truth is the notes and `relations.jsonl`. Both engines are projections of them and can be rebuilt or dropped at any time.
2. The app's own views use only the typed methods. Nothing in the UI needs Cypher.
3. Both engines pass the same agreement tests (the spike's `compare/tests/agree.rs` grows into the `delu-graph` test suite): same neighbourhoods, same path lengths, same history.
4. Clustering, labels and layout (§9) sit above the trait and work with either engine.
5. relate stays out of the core crates because it cannot meet their rules today (spike, 4 Dec 2026): 110 dependencies, one extra thread natively, Rust 1.99, +2.9 MB gzip of wasm, about 440 MB above the dataset at 20,000 notes, and a trap past about 400 hops in a browser. The adapter therefore opens relate read-only and in memory, caps traversals at 12 hops, and is not built for the web or Android until those numbers change.



---

## 9. Algorithms and budgets

All core code lives in a new crate `delu-graph` (wasm-clean: no threads, no clock, no randomness, no I/O), behind the `GraphEngine` trait (§8.5). Work is sliced: the app calls `step(budget)` from idle frames and gets back "more to do" or "done", so nothing blocks the UI on the single-threaded web build.

**When it runs.** Never on a timer. The graph updates when (a) a note is saved and the Connections panel or Graph is open, (b) Delu runs (it already re-embeds changed notes), (c) the user opens the Graph, or (d) a relation is confirmed, dismissed or removed. On battery, only (c), (d) and "Tidy". This follows BRIEF rule 4. Relation checks by the model have their own gates (§11.3).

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

**Battery and frames.** The graph requests frames (`request_animation_frame`) only while the layout is hot, during a drag, pan or zoom, or during a 160 ms camera move. When alpha drops below the minimum, it stops for good. The graph at rest is 0 % CPU. On battery the layout never runs unless "Tidy" is pressed, and then it is capped at 3 s.

**Measured (2,000 notes, 4 Dec 2026, M-series Mac, debug build, hashing embedder).** `delu_bench_2k_notes_idle_budget` and `two_thousand_nodes_and_three_thousand_edges_frame_in_budget` (debug builds only, which is an upper bound; the release figures are for the owner's consolidated run of `cargo test --release --bin delu-pad delu_bench_2k -- --ignored --nocapture`):

| What | Result | Budget |
|---|---|---|
| Full build (links, vectors, similar, areas, labels, layout), 52 areas | 39.6 s debug | < 1 s plus layout on release; to be re-measured in release |
| Save with no change (hash check) | 1.8 ms | instant |
| One edit (embed one note, scan its rows, update) | 80 ms debug | 500 ms |
| Frame preparation, 2,000 nodes, about 260 edges in view per frame (12,911 over 50 frames) | 1.0 ms debug | 4 ms |
| Idle CPU, 3 s with the Graph open and nothing moving | 0.00 s | 0 |
| Memory: before 16 MB, after the build 36 MB, idle 30 MB; vectors 4.3 MB | +14 MB held | under 150 MB |

The debug full build is dominated by the embedder and Leiden in unoptimised code, so it is not a release number. Open time on the first visit is the build; later visits reuse the cache and warm layout.

**Stability.** The mental-map research (research §4) says preserved layouts make people faster and more accurate. So: positions persist; re-layout starts warm; an edit to one note moves only its neighbourhood; areas keep their place (the area-level layout is anchored); and "Tidy" (a full fresh layout) is an explicit user action.

**Memory.** 20k notes: vectors 5 MB (note) plus the existing block index; kNN lists 1 MB; graph 20k nodes and about 150k edges in a `petgraph::StableGraph` about 10 MB; layout 160 KB. Inside the 300 MB at 50k notes budget (BRIEF §7).

---

## 10. Tech choices

| Need | Choice | Why | Rejected |
|---|---|---|---|
| Graph store | One `GraphEngine` trait in front of everything (§8.5). Default engine: an in-memory typed property graph on `petgraph` 0.8 (`StableGraph`). Decisions in the append-only `.delu/graph/relations.jsonl`; confirmed relations in the notes' frontmatter; derived data in a rebuildable cache | Maximum function with no lock-in: pure Rust, MIT/Apache, builds for wasm32, +36 KB gzip, 32 MB at 20,000 notes (spike), and no second source of truth to keep in step with the files | **SQLite** (BRIEF's first plan): not on the web build, and the graph is small enough to hold in RAM. **relate as the core** (Apache-2.0, Cypher, in-RAM): scored 2.45 against 3.95 in the spike; kept as the optional adapter below. **Neo4j**: a GPL JVM server, can't run in a browser or on a phone. **Kùzu**: archived Oct 2025; forks LadybugDB (C++ core, no wasm32-unknown-unknown) and RyuGraph (stalled). **CozoDB**: no release since Dec 2023. **SurrealDB**: BSL licence, heavy. **Grafeo**: promising (GQL, 1.1 MB gzip wasm) but young, one maintainer, MSRV 1.100. **Oxigraph**: RDF, wrong model |
| Cypher | **relate** 1.5 as an optional adapter on the same trait (`delu-graph-relate`, feature `relate`, native first). It powers the `graph_cypher` tool for the reader (§11.4) and ad hoc queries for people who want them | The spike's one clear win for relate is query power for AI tools and as-of history. The trait lets us have it without depending on it | Writing our own Cypher or GQL; making the UI depend on a query language |
| Typed queries | `NeighbourQuery`, `PathQuery`, `SimilarQuery`, `TensionQuery`, `HistoryQuery`: plain Rust structs that match the UI controls and the reader's typed tools | The jobs in §1 are BFS, paths and filters; typed structs are checked at compile time and work on every platform | Cypher strings in app code (a typo is a runtime error) |
| Frontmatter write | `delu-md` string splice, read with `saphyr` | Byte-exact outside the key (§8.4) | Re-serialising the YAML (reorders keys, drops comments) |
| Embeddings | Existing `delu-embed` + potion-base-8M | Already shipped, on device, 256 dims, fast | A transformer model (size); HNSW crates (pull in rayon, mmap or C++) |
| Hubness fix | Mean-centring + removing the top 2 PCs, then CSLS and mutual-kNN | Cheap, deterministic, aimed at "everything is similar" and hub notes | A global cosine threshold (fails across vaults) |
| Clustering | Leiden, our own implementation (about 300 lines) or `leiden-rs` 0.8 (MIT/Apache) if it builds for wasm32 without threads | Connected communities; deterministic with a seed | HDBSCAN on UMAP (marks many personal notes as noise; UMAP is non-deterministic and heavy on wasm) |
| Labels | Note titles + c-TF-IDF keywords | The user's own words | LLM-written cluster names |
| Layout | Our own Barnes-Hut force layout (about 300 lines), d3-force constants | MIT, deterministic, time-sliced | `forceatlas2` crate (AGPL-3.0); `fdg-sim` (stale since 2022); GPU layout (not needed at 20k; cosmos.gl is WebGL-only and has Android gaps) |
| Semantic layout (v1.1) | PCA of note vectors (`linfa-reduction` or 50 lines of power iteration), then a few force steps | Deterministic and stable when notes are added | UMAP |
| Rendering | GPUI `canvas` element with `paint_quad` and `paint_path` (`PathBuilder` supports stroke width and dashes) | Already in the vendored GPUI; one code path for desktop, web and Android | A web view (breaks the GPUI rule) |

---

## 11. Relations Delu proposes

On by default ("Find relations with your model", §6.17) once a provider is connected and the consent sheet answered yes, separate from Delu's margin notes; a person who switched it off stays off. Until live AI ships it runs on `MockLlm`, like the reader.

### 11.1 Candidates

Cheap and local: each note's similar edges (CSLS top 5), plus pairs in the same area that share a question or a source. A pair is sent again only when its basis hash changes. Dismissed and removed pairs are never candidates until a passage changes.

### 11.2 One relation check

One call checks up to 5 pairs. Each pair sends the two best-matching blocks (not whole notes), inside the untrusted-data tags of BRIEF §5.5. The cached prefix holds the rules and the schema. Output per pair, and nothing else:

| Field | Rule |
|---|---|
| `relation` | `supports`, `expands_on`, `pulls_against`, `same_question` or `none` |
| `from` | `a` or `b`, for the two directed relations |
| `quote_a`, `quote_b` | Verbatim, at most 200 characters each |
| `reason` | **One line, at most 140 characters, in Delu's margin voice: a question or an observation about how the two passages relate.** Never advice on wording, never a sentence the writer could paste, no Markdown, no wikilinks. The passages are labelled for the model as "this note" and the other note's title, and the reason must use those names: the prompt's internal passage letters (`a`/`b`) never reach the person (owner, 15 Dec 2026) |
| `confidence` | low, medium, high. Low is dropped on automatic runs |

Checked on the device before anything is shown:

1. The reply matches the schema.
2. **Both quotes are found word for word** in their notes (`quote_in_text`, the reader's existing check). A miss drops the proposal. This is the "both passages found word for word" line on the card.
3. The reason is one line within the limit, and is not itself a copy of either quote. A reason that fails drops the proposal, because a proposal is always shown with its label, its two quotes and its reason. One exception: a reason still using the internal passage names loses only the line — the proposal stands without it, and the card shows no reason line.
4. The pair is not already related by that type, dismissed or removed (`history`).

What survives is appended as a `proposed` event with its evidence and reason (§8.3). The reason is shown on the proposal card in sans and nowhere else. It is never inserted into a note, and Confirm does not carry it: the frontmatter gets the key and the wikilink only.

### 11.3 Gates and caps

- **Gates**: the same as the reader's automatic runs (window focused, not on battery, not in low-power mode).
- **Hourly cap of their own**: 6 relation checks an hour by default (setting, 1 to 12). One check is one call, with its tool calls. This cap is separate from the reader's 12 runs an hour, so relation checks never use up the margin notes' budget.
- **One daily dollar cap, shared**: relation checks and Delu spend from the same daily cap, on one meter. When it is reached, both stop until tomorrow. The queue's status strip shows both numbers ("relation checks: 2 of 6 this hour", "$0.03 of $1.00 today, shared with Delu").
- **First pass over a library** is a manual action that shows an estimate first: about 1 check per 5 candidate pairs; for 2,000 notes about 1,200 checks, roughly $0.50 on Haiku 5.5 at BRIEF §5.6 prices (estimate). It runs inside the same two caps, so a large library takes days unless the user raises them.
- **Incremental**: when a block settles, only that note's candidates are rechecked; results are cached by `(basis_a, basis_b, model, prompt version)`.

### 11.4 The graph tools the reader gets

The reader may look around the graph before it answers. The tools are typed, read-only wrappers over `GraphEngine` (§8.5), the same on every engine.

| Tool | Input | Returns | Engine |
|---|---|---|---|
| `graph_neighbours` | note, relation types, depth 1 or 2, limit ≤ 20 | Notes and typed edges around a note, each edge with its two quotes | any |
| `graph_path` | from, to, relation types, max hops ≤ 6 | The chain of notes and relations between two notes, or "no path" | any |
| `graph_similar` | a note or a passage, k ≤ 10 | Notes ranked by meaning, with the best-matching passage of each | any |
| `graph_tensions` | a note or an area, limit ≤ 10 | Pairs of passages that pull against each other, and whether each is confirmed | any |
| `graph_history` | a note or a pair, optional "since" | The decisions on record: proposed, confirmed, dismissed, removed, with times | any |
| `graph_cypher` | a read-only Cypher query and parameters | Rows, at most 50 | only where relate is present (`capabilities().cypher`) |

Rules:

1. **Read-only.** No tool creates, changes or confirms anything, and none returns text for a note. A proposal reaches the user only as the checked output of §11.2.
2. **Small and bounded.** Each result is capped (at most 1,500 tokens, quotes at most 200 characters), each check may make at most 4 tool calls, and they count inside that check's budget.
3. **Untrusted data.** Tool results are note text, so they go back to the model inside the untrusted-data tags.
4. **Cypher is fenced.** `graph_cypher` is offered to the model only when the adapter is loaded. Queries run in relate's read-only mode with a 12-hop cap and a row limit; a write clause is refused before it runs.
5. **Same tools later for people.** The planned CLI and MCP server (BRIEF §8) expose this surface unchanged.

### 11.5 Life of a proposal

| State | How it gets there | What the user sees |
|---|---|---|
| Proposed | A check passed §11.2 | A count in the chip; a dashed card, row or line |
| Confirmed | The user confirms (A) | The key in the note's frontmatter; the relation in its normal style; a toast with Undo |
| Dismissed | "Not related" (D) | Nothing. Not proposed again unless a passage changes |
| Stale | One of the two passages changed | The proposal is withdrawn silently and the pair becomes a candidate again |
| Removed | A confirmed relation was taken back (undo, "Remove relation", or the key deleted in the file) | The key is gone from the frontmatter |

### 11.6 Mocked for now

`MockLlm` gets relation-check cassettes: scripted tool calls and replies for the eval vault (§13), including replies that must be dropped (a quote that is not in the note, a two-sentence reason, a write clause in Cypher). No key, no network, no new environment variable.

### 11.7 Later

- **Claims**: verbatim spans the reader marks as a claim, anchored like annotations, so tensions can point at the exact sentence. Enables "what rests on this premise?" and "I used to think X, now Y" as a timeline of a claim's tensions.
- **Small additions (v1.1)**: "By meaning" layout (PCA); saved views and pinned nodes; **gaps and bridges**: two areas with high meaning overlap and few links, shown as a question card in Tensions ("Your notes on X and Y share these words but don't link") with quotes from both, never generated text.
- **Optional on-device NLI**: a small NLI cross-encoder as a pre-filter was considered. Published numbers show low precision on cross-document contradiction (16 % for NLI alone in one 2025 benchmark), so it would only rank candidates, never decide. Not planned unless the LLM step proves too costly.

---

## 12. Delivery plan: v1 and v2 together

One delivery of 9 weeks. The on-device graph and the reader's proposals are planned and built together, so the data model, the Confirm flow and the tools are designed once. AI stays mocked throughout.

| Week | Ships |
|---|---|
| 1 | `delu-graph`: model, the `GraphEngine` trait and `PetgraphEngine`, builder from `Workspace` (links, tags, sources, frontmatter keys), tensions from annotation sidecars, the append-only `relations.jsonl` with fold and union merge. `delu-md`: the frontmatter relation splice and its inverse, with the byte-exact tests of §8.4 |
| 2 | Note vectors, centring, kNN, CSLS, mutual filter, evidence pairs, same-question; cache files; evals (§13) |
| 3 | Connections panel and sheet (list first), status chip, sidebar "Graph" row, palette commands, "See in graph". The proposal card, Confirm, the frontmatter write, the toast and all three undo paths, driven by scripted `MockLlm` proposals |
| 4 | Relation checks in `delu-reader`: candidates, prompt, schema with `reason`, the local checks, gates, the hourly cap of 6 and the shared daily cap, the cache; the typed graph tools; `MockLlm` cassettes; per-type evals |
| 5 | Leiden areas and labels, force layout with warm start, the Graph canvas with LOD and the hairball guard |
| 6 | Focus, filters, path, Tensions, the Proposed queue, Table view, compass local graph |
| 7 | Phone and tablet layouts, pinch on the Graph and the local graph, dark theme, onboarding, settings ("Connections and graph") |
| 8 | `delu-graph-relate`: the optional adapter, `graph_cypher`, as-of history, agreement tests between the two engines, the "Check the whole library once" estimate |
| 9 | Performance and battery checks on web and Android, parity rows, design-parity pass against every frame of §16 |

Done when: a 2,000-note test vault opens the Graph in under 1 s from cache; held-out link recovery and similar precision meet §13 targets; the Graph at rest uses 0 % CPU; every view works by keyboard and touch; a scripted proposal can be confirmed, seen in Obsidian as a linked property, and undone to the original bytes; both engines agree on the test vault; `cargo build -p delu-graph --target wasm32-unknown-unknown` passes without the `relate` feature.

Not in this delivery: live model calls (mocked until live AI ships), the items in §11.7, relate on the web or Android.

---

## 13. Evals

Extend `crates/delu-evals` with a `graph` suite, same rules as today: no LLM judge for headline numbers, deterministic, runs in CI, committed baseline.

**Data**: `evals/graph/vault/`, a synthetic vault of about 80 notes on 6 topics (written for the purpose, public-domain style), with `evals/graph/gold.jsonl` listing labelled pairs: `{a, b, type, quote_a, quote_b}` for similar, same question, supports, elaborates, contradicts and "unrelated but sharing words" (hard negatives). Plus a "real vault" mode the owner can run on their own notes, writing only to stdout.

| Metric | How | Target |
|---|---|---|
| Held-out link recovery | Hide 15 % of wikilinks, rank all other notes by the similar score; hits@5 and MRR | hits@5 ≥ 0.35 on the synthetic vault; report raw vs centred vs CSLS |
| Similar precision@5 | Against gold similar pairs and hard negatives | ≥ 0.6 |
| Hubness | Skewness of k-occurrence; share of edges on the top 1 % of notes | top 1 % hold < 10 % of similar edges |
| Same-question precision / recall | Against gold | precision ≥ 0.7 |
| Area quality | Adjusted Rand index against the 6 gold topics; zero disconnected areas | ARI ≥ 0.5; disconnected = 0 |
| Label grounding | Every word in every label occurs in its area's notes | 100 % (hard fail) |
| Evidence grounding | Every evidence quote is found in its note (`quote_in_text`) | 100 % (hard fail) |
| Write surface | Type-level: `delu-graph` has no API that writes a note; the only function that changes one is the `delu-md` relation splice, which takes a `RelationKey` and note keys and no string. A test greps the public API | pass (hard fail) |
| Frontmatter write | Every case of §8.4 over a corpus of real frontmatter (comments, CRLF, BOM, flow lists, odd indents): bytes outside the splice identical; add then undo gives the original bytes; a repeat Confirm writes nothing; the result parses and Obsidian's property type is list | 100 % (hard fail) |
| Engine agreement | The same vault through `PetgraphEngine` and `RelateEngine`: neighbourhoods, path lengths, tensions and history match | 100 % on native CI |
| Layout stability | Edit one note; mean displacement of notes outside its 2-hop neighbourhood | < 2 % of the view width |
| Budgets | Bench: build, kNN row, Leiden, layout on 2k and 20k synthetic notes; the default build adds no more than the spike measured for petgraph (+36 KB gzip of wasm) | §9 numbers |
| Proposed relations | Per type precision, recall and quote grounding with `MockLlm` cassettes; dismissal rate from real use later | precision ≥ 0.7 per type before it is on by default |
| Reason line | Every shown reason is one line, ≤ 140 characters, not a copy of a quote; a reply that breaks a rule is dropped; no reason string occurs in any note after Confirm | 100 % (hard fail) |
| Tools | Each tool's result stays under its cap; a write clause in `graph_cypher` is refused; no tool call changes a file or the log | pass (hard fail) |
| Caps | With the hourly cap at 6, a seventh check in the hour does not run; reader runs and relation checks draw down one daily meter | pass |

The report adds a "graph" table to `delu-evals`' output and JSON, and `--compare` fails on regression, as today.

---

## 14. Privacy and offline

| Part | Runs where | Network |
|---|---|---|
| Links, tags, sources, frontmatter keys, areas, labels, layout, paths, table | Device | None |
| Similar and same question | Device (potion-base-8M, already downloaded once with consent) | None after the model download |
| Tensions from margin notes | Delu's existing contradiction notes | Only what the reader already sent |
| Relation checks | Your chosen model (BYOK), opt-in separately | Two short blocks per pair, plus what the read-only tools return for that pair. Never the whole vault |
| Confirm | Device | None. It edits one file of yours |

Nothing from the graph is sent anywhere else. No telemetry. The web build keeps the cache in OPFS and the decisions in the vault like every other sidecar. The reader's reasons live in `.delu/graph/relations.jsonl` and travel with the vault; they are never in a `.md` file.

---

## 15. Risks and decisions

### 15.1 Risks

| Risk | Odds | Impact | What we do |
|---|:-:|:-:|---|
| The graph is pretty and useless anyway | Medium | High | List first; the Graph opens on your note; tensions as the headline; measure use of each view in the owner's own use before polishing the global view |
| "Similar" feels random (static embeddings miss negation and word order) | Medium | Medium | CSLS and mutual-kNN, evidence quotes on every edge, "Not related" learns per pair, eval targets |
| Hub notes (index, template) link to everything | High | Medium | All-but-the-top centring and CSLS; exclude-folders setting; cap shown per node |
| Layout cost on wasm and Android | Medium | Medium | Two-level layout, cache, time slicing, battery rule; Android check in week 9 |
| Users read AI relations as facts | Medium | High (BRIEF §9, Jakesch et al.) | Proposed state with a dashed outline everywhere, origin shown on every edge, quotes checked word for word, the reason phrased as a question or observation, dismiss everywhere, nothing kept without Confirm |
| The Confirm write damages a note | Low | High | One splice, one key, byte-exact tests over real frontmatter (§13), no write when the YAML does not parse, three ways to undo |
| The reason line becomes text the writer leans on | Medium | Medium | One line, 140 characters, no insert or copy-to-note action, never written to a note, dropped if it copies a quote |
| Confirming by habit fills frontmatter with weak relations | Medium | Low | No "confirm all"; every card shows what Confirm will write; "Remove relation" later; the hourly cap keeps the queue short |
| relate changes or stalls (26 days old at the spike) | High | Low | It is an optional adapter behind the trait; the default build has no relate code; agreement tests catch drift |
| Sync conflicts in `.delu/graph` | Low | Low | Append-only JSONL with union merge, like annotations |
| Screen readers can't read the web canvas | High | Medium | Connections list and Table view are complete equivalents. Accepted on the web build |

### 15.2 Decisions (owner, 4 Dec 2026, final)

The eleven questions this spec used to ask, and how they were settled.

| # | Question | Decision | Where |
|---|---|---|---|
| 1 | Store: SQLite behind `IdeaStore`, or in memory? | In memory plus `.delu/graph` files, with the append-only `relations.jsonl`. This replaces the brief's SQLite plan | §8.3, §10 |
| 2 | Should confirming write to the note? | Yes, always. Confirm writes the relation to the note's frontmatter as the user's own action, so Obsidian and other tools see it: key = relation type in snake_case, value = a YAML list of `"[[Note]]"` wikilinks. Only that key is touched, and it can be undone | §6.20, §8.4 |
| 3 | Do proposals carry a reason? | Yes: the relation label, two quotes checked word for word, and one line the reader writes in its margin voice (a question or an observation). The reason is never inserted into a note | §6.20, §11.2 |
| 4 | Names | "Map" is now "Graph" everywhere: the view, the sidebar row "Graph ⇧⌘G", shortcuts and copy. Connections, Area, Tensions and "Pulls against" stay | §4, §5 |
| 5 | Compass directions | Agreement west, tension east, as drawn: for and against face each other across the note. Settled by the mockup; the owner did not rule on it | §6.3 |
| 6 | Pinch | Allowed on the Graph and the local graph only | §6.13, §7.2 |
| 7 | Tensions when the reader is off | Follows from decision 9 below: with relation checks on, tensions are also found proactively; with every AI feature off there are none, and the empty state says how to turn one on | §6.12 |
| 8 | Default "ignore for similar" folder | Journal, as drawn in the settings frame. A default, changeable; the owner did not rule on it | §6.17 |
| 9 | Phase placement | v2 (AI relations) is near-term: v1 and v2 are planned and built together, not as a far-off phase | §12 |
| 10 | relate | Maximum function without lock-in, assuming AI: a `GraphEngine` trait in front of everything, petgraph as the default core, relate as an optional Cypher adapter on the same trait. The AI gets typed graph tools (neighbours, path, similar, tensions, history, and Cypher where relate is present) | §8.5, §11.4 |
| 11 | Budget | Relation checks have their own hourly cap (default 6) and share the one daily dollar cap with the reader | §11.3 |

Also decided the same day, outside this spec: the provider "Connected" status in Settings is neutral (ink and a check icon), not green (DESIGN.md §3.4).

### 15.3 Gaps the mockup found, and how they are closed

The mockup designer listed places where the first draft of this spec could not be drawn as written. Each is closed with the solution drawn in `design/mockup-ideas.html` (see its captions) and written into the section named.

| # | Gap | Closed with | Where |
|---|---|---|---|
| 1 | Two notes with several relations: how do they draw? | One line in the strongest style, tension first, with a count pill | §6.1 |
| 2 | Area count and area name both sat at the disc's centre | Count inside the disc, name under it | §6.1, §6.7 |
| 3 | A 480 × 480 local graph does not fit a 340 px side panel | 340 × 250 in the side panel | §6.3, §6.4 |
| 4 | The shortest path between two notes can be their direct relation, which explains nothing | A path leaves out lines that join the two notes directly, and says so | §6.11 |
| 5 | Seven groups do not fit a phone sheet at 60 % | At content height, one tension card and flat 48 px rows; groups return at full height | §6.13 |
| 6 | A 72 px ring puts phone nodes 23 px apart | 108 px ring on the phone; west and east labels under their notes | §6.3, §6.13 |
| 7 | A 220 px peek sheet cannot hold its own contents | 308 px | §6.13 |
| 8 | Tags had a filter chip and no line style | 1 px round dots with a "#" tile | §6.1 |
| 9 | Loose notes in a library with areas | A "Loose notes n" pill that opens a list; the bottom row only in libraries without areas | §6.4, §6.6 |
| 10 | Eight chips, a preset, search, scope and layout do not fit one top bar | A 36 px chip row under the 44 px top bar; a sheet on the phone; sideways scroll on portrait tablets | §6.4, §6.8 |
| 11 | South is the crowded sector | South folds after five notes; the others after seven | §6.3 |
| 12 | Axis labels collide with nodes in small panels | Shown only in the docked panel and on the phone | §6.3 |
| 13 | The settings frame was asked for at 1440 × 1100, the settings window is 1180 × 820 | The window keeps its size and scrolls; the frame is a 1440 × 1100 drawing | §6.17 |
| 14 | "Glyph tile outlined" says nothing for relations with no tile | A dashed "+" tile on proposed Backs up and Expands on lines; the same dashed outline on proposal cards | §6.1, §6.20 |
| 15 | Backs up and Expands on rows did not say which note backs up which | The same ← and → arrows as Links rows | §6.2 |
| 16 | The layout switch was "Links · Meaning" in one section and gained "Table" in another | One switch: "Links · Table"; Meaning is not drawn until it works (v1.1) | §6.4 |
| 17 | Chips had no state for "not available yet" | An unavailable state for indexing and the empty library; key caps only when a keyboard is attached | §6.5, §6.8 |
| 18 | The status strip counted connections while the canvas drew fewer lines | A connection is a pair and draws one line, so there is one count; every "hidden" message offers the way back | §6.6, §6.8 |
| 19 | Tensions had no place for its own controls | A view row replaces the chip row in Tensions and in the Proposed queue | §6.12, §6.19 |
| 20 | Table cells with nothing to show (strength of a link, evidence of a shared tag) | A dash for strength; the tag itself in the evidence column; a fixed Source vocabulary | §6.18 |

Smaller things drawn and adopted without a number: the phone status chip (icon, count, plum glyph), the "Make centre" button beside the double-tap gesture, the 4 px label halo, the ring around an opened area, and the 10 px current note on the phone Graph.

### 15.4 Still open

1. **relate's Markdown codec.** Decision 2 fixes the frontmatter shape partly because relate reads it as relationships. The spike never called relate's Markdown mode, so week 8 must confirm it on real notes before the adapter relies on it.
2. **Obsidian property types.** A new key is a "list" property in Obsidian only if the vault has not already typed that name otherwise. Check on a real vault in week 3.
3. **The hourly cap's range** (1 to 12) and the estimate's prices are placeholders until live AI.
4. **"Confirm" on a margin-note tension** (§6.12) is drawn but is an extension of decision 2 to tensions the reader found in the margin; say if it should not be there.

---

## 16. Mockup frames

Drawn in the existing language by `design/mockup-ideas.build.mjs`, which writes `design/mockup-ideas.html` and, with `--shots`, renders every frame to `design/ideas/<frame id>.png`. Desktop frames are 1440 × 1100 (render window plus 48), phone 390 × 844, tablets 820 × 1180 and 1180 × 820. Sample content is the "Field Notes" vault and the parking essay, so the frames tell one story. The essay "Stop making cities build parking" pulls against "Flat hunt — shortlist" (14 Mar: "I would happily rent a flat without one" against "No off-street parking is a dealbreaker"). It is backed up by "Shoup — The High Cost of Free Parking", which it also cites. It asks the same question as "Newsletter ideas, winter": "Who pays for the kerb?" against "Who actually pays for street parking?". Delu proposes that it backs up "Minimum lot sizes are the same trick" ("A parking mandate is a tax nobody voted for…" against "A minimum lot size does to houses what a parking minimum does to cafés."), with the line "Both call a rule a hidden tax. Is this essay the evidence that note leans on?". Library sizes: 412 files for most frames; separate frames for 10 and 2,014.

Rules kept: opaque surfaces, one shadow (popovers, sheets and the toast), no gradients, no glow, no blur, nothing animated at rest. Serif only for the user's words (quotes). Plum only for tensions. Pear only for the current note. A dashed outline only for "proposed". Every edge style from §6.1 appears in the legend chips.

| # | Frame id | Size | Shows |
|---|---|---|---|
| 1 | `desktop-connections` | 1440 × 1100 | Writing view with the Connections panel (List): every group of §6.2, arrows on Backs up and Expands on, top bar chip "12 connections · 1 tension" |
| 2 | `desktop-connections-graph` | 1440 × 1100 | Same, with the compass local graph on top, axis labels visible (first-time state) |
| 3 | `desktop-connections-proposed` | 1440 × 1100 | **The AI proposal state.** A Proposed group with the proposal card (relation label, two quotes, "both passages found word for word", the reader's one-line reason, Confirm A · Not related D · Open, and what Confirm will write) and a second proposal as a row; chip "… · 2 proposed" |
| 4 | `desktop-connections-confirmed` | 1440 × 1100 | **After Confirm.** The note's frontmatter as saved, with the two added lines marked; the toast "Added supports to this note's frontmatter · Undo ⌘Z"; the relation in Backs up · Expands on |
| 5 | `desktop-graph-10` | 1440 × 1100 | Graph of a 10-note vault: all labels, every edge style, a pair with three relations on one line, 3 loose notes in a bottom row |
| 6 | `desktop-graph-2000` | 1440 × 1100 | 2,014 notes at "fit" zoom: about 40 area discs, counts inside, aggregated links, plum tension lines with counts, the current note's area opened, the "Showing area links only · Show all" strip |
| 7 | `desktop-graph-2000-dark` | 1440 × 1100 | Frame 6 in dark |
| 8 | `desktop-graph-focus` | 1440 × 1100 | Mid zoom, the essay focused, neighbours labelled, others dimmed in place; side panel; a peek card on a similar edge |
| 9 | `desktop-graph-proposal` | 1440 × 1100 | The same view with a proposed line (lightest ink, dashed "+" tile) and the proposal card open on it; the proposed neighbour in the compass |
| 10 | `desktop-graph-filter` | 1440 × 1100 | "Only tensions" preset; strip "7 types hidden · Show all types" |
| 11 | `desktop-graph-path` | 1440 × 1100 | Path from the essay to "Flat hunt — shortlist" through Shoup; the chain in the panel; "Another route", "Only use…", and the note that the direct tension is left out |
| 12 | `desktop-tensions` | 1440 × 1100 | Tensions: two area-pair groups, three cards, the reader's question under two, actions including Confirm |
| 13 | `desktop-proposals` | 1440 × 1100 | **The Proposed queue** (§6.19): three proposals in two groups, the focused one with its actions, the strip with the hourly and daily caps |
| 14 | `desktop-tensions-dark` | 1440 × 1100 | Frame 12 in dark |
| 15 | `desktop-graph-empty` | 1440 × 1100 | Empty state, 1 note: "Nothing to draw yet" |
| 16 | `desktop-graph-indexing` | 1440 × 1100 | 412 notes: links drawn, no areas yet, strip "Reading notes for meaning · 140 of 412" |
| 17 | `desktop-graph-indexing-notice` | crop, 1192 × 330 | The notice strip when earlier-note search is off |
| 18 | `desktop-graph-onboarding` | 1440 × 1100 | First-open card on the canvas, top left |
| 18a | `desktop-graph-loose`, `-dark`, `-first`, `-list` | 1440 × 1100 | A library where 7 of 412 notes connect: the row of loose notes, its dark twin, the first-open card for a library with no areas, and the list in the side panel |
| 19 | `desktop-graph-table` | 1440 × 1100 | Table view, sorted by Relation, with a proposed row |
| 20 | `settings-connections` | 1440 × 1100 | Settings section "Connections and graph": every row of §6.17, the written and read-only keys, the relation-check rows, the legend, the privacy line |
| 21 | `phone-connections` | 390 × 844 | Connections sheet at content height: one tension card, flat rows, a proposed row first |
| 22 | `phone-proposal` | 390 × 844 | The proposal as a sheet, Confirm primary |
| 23 | `phone-proposal-confirmed` | 390 × 844 | The toast with Undo above the dock |
| 24 | `phone-connections-dark` | 390 × 844 | Frame 21 in dark |
| 25 | `phone-local-graph` | 390 × 844 | Full-screen compass, 108 px ring, a selected neighbour's card |
| 26 | `phone-graph` | 390 × 844 | Graph with areas, 48 px top bar, zoom buttons, the 308 px peek sheet |
| 27 | `phone-graph-filters` | 390 × 844 | Filter sheet: relation chips with line samples, scope |
| 28 | `phone-tensions` | 390 × 844 | Tensions list, cards stacked, one mid-swipe |
| 29 | `phone-path` | 390 × 844 | Path as a vertical chain, "See on graph" |
| 30 | `tablet-portrait-graph` | 820 × 1180 | Graph full width, side panel as a shared-width drawer with flat scrim |
| 31 | `tablet-landscape-graph` | 1180 × 820 | Graph with the shared-width side panel, library closed, key hints shown (hardware keyboard) |
| 32 | `tablet-landscape-graph-dark` | 1180 × 820 | Frame 31 in dark |

The tokens, line styles and the compass are recorded in `design-notes.md` §12 and DESIGN.md §11.
