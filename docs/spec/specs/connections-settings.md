# Settings › Connections and graph: simpler, with earlier-note search on by intention

Status: proposal for owner approval, 14 Dec 2026. No app code in this step.
Mockup: [`design/mockup-connections-settings.html`](../../../design/mockup-connections-settings.html).
Builds on [`idea-visualisation.md`](idea-visualisation.md) §6.17 (the section
this replaces), [`delu-ai-settings.md`](delu-ai-settings.md) §2 (where the
earlier-note switch lives today), `docs/architecture/embeddings.md`,
`docs/architecture/network.md`, and `DESIGN.md` §1–§2, §7.

Owner, 14 Dec 2026, on a screenshot of the section: "some options require me
to turn on earlier-note search but it's not clear where to turn it on? this
entire screen … reads very unclear and unintuitive — reassess and simplify,
and ensure it conveys effectively to the user what they do. also why not
turn earlier-note search on by default".

Second part, same day: Settings › Appearance rows that change nothing
visible (the Outline switch first) get the same treatment — a tiny live
preview on the row. §7.

## 1. What is true today (audit)

Code: `apps/delu-pad/src/delu_graph/page.rs::graph_page`,
`delu_graph/prefs.rs::GraphPrefs`, `delu_sync/prefs.rs::SyncPrefs`,
`delu_sync/ui.rs::sync_search_row`, `delu_sync/native.rs::sync_embed`,
`delu_sync/capability.rs::meaning_search`, `crates/delu-embed`,
`crates/delu-graph` (benches `budgets`, `live_query`), `crates/delu-reader`.

Today's page, row by row:

| Row today | Saved as / default | What it does | Problem |
|---|---|---|---|
| "The graph" + status text | — (derived) | Counts, areas, held state as one sentence | A text row dressed as a setting; the state already belongs in the Graph status strip |
| Show connections count in the top bar | `show_count`, on | "12 connections · 1 tension" chip after Delu's status | Healthy; keep |
| Find similar notes | `similar`, on in prefs | Dotted similar edges + Similar group in Connections | Inert while earlier-note search is off; switch draws off with no in-place way on |
| Same-question detection | `same_question`, on in prefs | "?" tiles + Same question group | Same |
| How many similar notes per note | `per_note` 5, range 3–10 | Cap shown per note | Stepper stays live while inert; the count means nothing yet |
| Folders left out of similar and same question | `ignore_folders`, `["Journal"]` | Those notes stay links-only | Text only: the value is shown but cannot be changed here — a dead end |
| Find relations with your model | `ai_relations`, off | Delu proposes backs up / expands on / pulls against / same question between pairs; sends two short passages per pair, never the library | Jargon ("relations", "your model" with no name); needs a connected provider + consent, neither stated in place |
| Checks per hour | `checks_per_hour` 6, range 1–12 | Own cap; dollars count toward Delu's one daily cap | Live while the feature above is off |
| Check the whole library once | button + estimate | One pass over the library, on demand only | Estimate is a fact crammed into a hint; held/blocked states have no in-place next step |
| Status ("Ready · 0/6 checks this hour") | derived | Whether checks may run now | Second status-as-text-row; duplicates the row above the page |
| Confirming writes to the note … "always on" | — (a rule, not a setting) | Confirming writes one frontmatter key (`supports:` etc.), never Delu's words; undoable | A non-control in control clothing; DESIGN.md has a locked-on switch for exactly this, and help text is plainer still |
| Lay out the graph on battery | `layout_on_battery`, off | Off: new notes sit beside neighbours until Tidy (3 s cap) | Healthy; keep, plain words already |
| First lines when zoomed in | `excerpts`, on | First two lines under a label at close zoom, read on this device | Healthy; keep |
| Rebuild the graph | button | Deletes cache, rebuilds; decisions in `.delu/` kept | Healthy; keep |

Footer paragraph today repeats the privacy and frontmatter facts a third
time. Four rows append the same sentence — "Turn on earlier-note search
first." — with no link and no control. The switch those rows mean lives in
**Settings › Delu AI › More** (`sync_search_row`, owned by `delu-sync`,
saved as `SyncPrefs.meaning_search` in `delu-sync.json`, default **off**).
The Graph itself has a "[Turn on]" notice strip that jumps to that page
(idea-visualisation §6.5); Settings is the one surface that strands the user.

So the section has three faults, not fourteen:

1. **A hidden prerequisite.** Similar, Same question, the per-note count and
   the folder list all need `meaning_search`, which is off by default and
   switched elsewhere. The prefs already default the dependents on, so the
   page shows four "on" intentions drawn as off switches.
2. **Facts drawn as controls.** Status, held state and "always on" are
   rows with no control; controls whose feature is off (checks per hour,
   the stepper) stay live. Nothing says what blocks what, in place.
3. **No preview.** Nothing shows what a similar dotted line, a "?" tile or
   a proposed relation looks like on the Graph or in Connections — the
   very surfaces these switches change (DESIGN.md §1: let the UI do the
   talking; §7: kind rows show a sample).

## 2. Earlier-note search: what it is, what it costs

Earlier-note search is the local embedding model `minishlab/potion-base-8M`
(MIT): two pinned files (`model.safetensors` 30,236,760 B + `vocab.txt`
219,690 B = **30,456,450 B, about 30 MB**), fetched once over HTTPS from
`huggingface.co` (redirect to its CDN), SHA-256 checked, kept in the app
cache (native) or the browser's private storage OPFS (web). Nothing is
bundled, so no build grows. The download sends no note text and no
identifier (`network.md`, embedding row). After that, search runs on this
device with no network: it embeds each block once (changed blocks only),
keeps an int8 flat table (256 B per block), and brute-force scans it.

Measured / derived (Apple Silicon laptop, release; `embeddings.md` real-model
numbers, plus benches run 14 Dec 2026 on this tree):

| Cost | 150 notes | 2,000 notes | 20,000 notes | Source |
|---|---|---|---|---|
| Model load (parse 30 MB) | ~12 ms once | same | same | `embeddings.md` |
| Embed every block, first index (real model ~130k texts/s; ~3 blocks/note synthetic shape) | <0.05 s | ~0.1 s | ~0.5 s | derived from `embeddings.md`; hashing stand-in bench: 0.5 / 5.6 / 56.9 ms |
| Full similar build (brute force, hashing vectors) | 2.7 ms | 52.9 ms | 2,225.9 ms | `cargo bench -p delu-graph --bench budgets` (14 Dec 2026) |
| One live passage query, embedding included (p95) | ~6 µs | ~82 µs (5k) | ~334 µs (20k); repeat ~0.1 µs cached | `live_query` bench (14 Dec 2026); budgets 260 µs @5k, 700 µs @20k hold |
| RAM while on | model ~30 MB + index ~0.2 MB | + ~2.6 MB | + ~26 MB | 29,528×256 f32 table; 256 B/block |
| RAM and CPU while off or idle | 0 MB, 0 % | 0 MB, 0 % | 0 MB, 0 % | `LazyEmbedder` loads on first use; off drops the embedder and frees vectors (`delu_sync/native.rs`, `delu_graph/model.rs::set_embedder`) |
| Disk | 30 MB cache, once | same | same; index is rebuilt in memory (~1 s per 100k blocks) | `embeddings.md` |

What breaks or slows with it on: nothing on the typing path (queries are
sub-millisecond and off that path; the index builds in the background in
slices with a "Reading notes for meaning · n of N" count that changes at
most once a second). The first full index at 20,000 notes is seconds of
background CPU, once. Two honest costs remain: the 30 MB download (metered
connections, web storage quota — Safari may evict OPFS, then it re-downloads)
and ~31–57 MB resident while on, against the Constitution's 150 MB idle
budget at 5,000 notes (Article 1: "Embedding model in memory: 0 MB unless
'Search by meaning' is on" — that budget already prices this state).
Web: same files into OPFS, wasm embedding slower than native (single
thread, size-optimised; still sliced, never blocking a frame past the 6 ms
graph slice). Android: native cost as above, plus real battery/thermal
cost for the one-off index at large libraries — defer the full index on
battery / low-power mode.

Privacy: search itself sends nothing anywhere. The one downstream fact:
when Delu next reads, matched earlier passages (at most 5 × 800 chars,
Article 3) can ride along in that read to the chosen provider — the
consent sheet and the Delu AI privacy line already govern every send, and
the proposed copy (§5) says this once, where the switch is.

## 3. On by default? Recommendation: on by intention, downloaded on first need

**Recommend Option A (§4): the master switch defaults on; the 30 MB
download still waits for one deliberate tap in place** — shown on the
Connections page itself, on first Graph/Connections use, or at Check me —
never at install or first launch, never silently on a metered or
battery-constrained device. The preference says "yes, I want related
notes"; the network still waits for the person, which keeps
Constitution Article 6 ("nothing leaves the device unless the user turns
it on") intact without asking the owner to amend it: the tap on
"Download (30 MB, once)" is the turn-on, in the place the wish was
expressed. `SyncPrefs.meaning_search` keeps its saved meaning; only the
factory default for new saves changes (existing saves are untouched — a
person who turned it off stays off).

Why not simply leave it off (Option B)? Because off-by-default is what
produced this screen: two groups missing from Connections, a permanent
notice strip on the Graph, contradiction retrieval stuck on keywords, and
four rows apologising for a switch on another page. The measured costs
above are one-off seconds and tens of MB while on; the benefit is the
product's core job (BRIEF §1: forgotten neighbours, unseen disagreements).
Why not download at first launch idle? 30 MB of unasked-for data on
metered web/Android, OPFS quota surprises in a browser tab, and an index
built for a library the person may never open in the Graph — all cost,
no shown benefit, and a consent promise broken in spirit.

Conditions that ship with A: download only on the explicit tap (desktop,
web and Android alike); full first index sliced in the background and
deferred while on battery / low-power / hidden window; failure falls back
to keyword search with "Try again" in place; turning the master switch
off drops the model and vectors (0 MB, as today).

## 4. The two options

Both options share the same skeleton; they differ only in the default and
where the download is offered. Mockup frames show both.

**Option A (recommended) — "Find related notes", on by intention.**
One master switch at the top of the section. Under it, folded details:
Similar notes, Same-question detection (each with its sample line), How
many per note, Folders left out (editable chips). When the model is not
yet downloaded, the master row shows one inline button — "Download,
30 MB once · runs on this device" — and the details below it are visibly
waiting ("Waiting for the download"), not dead. A small live preview
under the group shows the three things the switch buys: a dotted similar
line, a "?" same-question line, and the Connections groups they land in.
Status ("Graph ready · 2,014 notes · 41 areas") becomes one state line
under the heading, not a row. "Delu suggests relations" is its own group
with plain words, its checks-per-hour stepper visibly held while off, and
the always-on frontmatter fact demoted to one help sentence. The Delu AI
› More row mirrors the same switch and state (one row, two homes; the
Connections home is canonical).

**Option B — same page, off until the person turns it on here.**
The master switch defaults off; its row carries "Turn on" inline, which
flips `meaning_search` and starts the same download. Everything else is
identical, including the preview and the in-place reasons. B keeps the
current consent shape exactly and fixes discoverability; it keeps the
factory state that made Similar/Same-question invisible until found.

Shared rules for both (the simplification itself):

- Dependencies resolve in place: a dependent row is either visibly
  waiting with the reason named, or its stepper/control is held
  (disabled look + reason beside it). No row repeats "Turn on … first"
  without the control that does it.
- One master switch owns the prerequisite; dependents keep their own
  switches (a person may want similar notes without same-question tiles).
- Status is state under the heading; counts, held and caps read as facts
  in mono, never as settings rows.
- "Always on" facts become help text under their group, once.
- Every group that changes the Graph or Connections shows a sample of it
  (preview strip; existing edge styles, design-notes §12).
- Copy is final in §5; jargon from today ("earlier-note search model",
  "Same-question detection", "Relations from your model", "frontmatter
  key", "Their own cap. The dollars count toward…") does not survive.

Desktop: the existing two-column Connections shape (DESIGN.md §7, 560 +
470) keeps its columns; groups order as: state line, Find related notes
(master + folded details + preview), Delu suggests relations, The graph.
Phone (Compact): pushed screen, one column; master switch first, details
folded under it, preview strip full width; 48 px rows. Web: identical,
with the download landing in OPFS; Android: identical, download tap never
offered as automatic on metered/battery.

## 5. Final copy (ships verbatim or returns through this spec)

Heading kept: **Connections and graph**. Intro (≤64 chars, DESIGN.md §7):
"See how your notes connect. Delu never writes in your notes."

| Where | Copy |
|---|---|
| State line (under intro, mono) | "Ready · 2,014 notes · 41 areas" / held form names the hold: "Held: Delu is waiting for you to confirm where drafts go" |
| Group | Find related notes |
| Master row | "Find related notes" — help: "Notes that mean something similar, and questions you asked twice. Runs on this device." |
| Master, model missing | Button "Download (30 MB, once)" + help "Then it stays on this device. No network after that." |
| Master, downloading | "Downloading from huggingface.co · 42%" (existing phase copy, kept) |
| Master, ready | "Ready · search runs on this device." (+ provider sentence from today when a provider is connected: "Matched passages can go with a Delu read to {host}.") |
| Detail: Similar | "Similar notes" + sample dotted line + help "A dotted line on the Graph, and a group in Connections." |
| Detail: Same question | "Same question asked twice" + sample "?" line + help "Sentences ending in ?, compared by meaning." |
| Detail: How many | "How many similar notes per note" (3–10, default 5) |
| Detail: Folders | "Folders left out" + editable chips + help "These notes still join by links. They are left out here." |
| Waiting state (details, model missing) | "Waiting for the download above" (in `--ink-3`, switch held looking) |
| Group | Delu suggests relations |
| Row | "Suggest relations between notes" — help: "Delu proposes that one note backs up, expands on or pulls against another. You confirm; nothing is added until you do." |
| Needs provider | "Connect Delu AI first" button → Settings › Delu AI (in place of a dead switch) |
| Checks | "Checks per hour" + help "At most 6. The cost counts toward Delu's daily limit in Settings › Delu AI." Held while suggests is off: "Turn on above to set this" |
| Library pass | Button "Check the whole library" + fact "About 1,240 checks, up to $0.31. It never starts on its own." |
| Always-on fact (help, under group) | "When you confirm a suggestion, Delupad adds one line to that note's header (for example `supports:`). Delu's words are never added. You can undo." |
| Group | The graph |
| Rows kept | "Show connections count in the top bar" · "First lines when zoomed in" ("The first two lines of a note under its label, close up. Read on this device.") · "Lay out the graph on battery" ("Off: new notes appear beside their neighbours until you press Tidy.") · "Rebuild the graph" button ("Deletes the cache and rebuilds it. Your decisions are kept.") |
| Footer (once) | "Links, tags, sources, areas, layout and paths are worked out on this device with no network." |

Honest limits kept visible: English-only model (a note in another language
still joins by links; similar-by-meaning is weaker) goes in the master's
help only if the picker data says so — not as a new row.

## 6. Acceptance criteria

1. No row on the page says "Turn on earlier-note search first" (or any
   other prerequisite) without the control that satisfies it in the same
   row or directly above it. The four dependents read as waiting, with
   the reason visible, while the model is missing.
2. The master switch is the only control for `meaning_search` on this
   page; flipping it is flipping the Delu AI › More switch (same pref,
   both homes update). Turning it off drops the embedder and graph
   vectors; idle memory returns to the off baseline.
3. Default (new save, Option A): master on, download not started until
   the inline tap / first Graph or Connections open / Check me; no
   network at install or first launch. Existing saves unchanged.
4. Downloading / verifying / loading / failed / ready states draw in
   place with today's phase copy; failed offers "Try again" in place and
   search falls back to keywords. Progress updates at most once a second.
5. First full index after download: background, sliced, deferred on
   battery / low-power / hidden window; Graph status strip shows
   "Reading notes for meaning · n of N"; Similar/Same-question chips
   unavailable until ready (idea-visualisation §6.5, unchanged).
6. Preview strip draws with existing tokens/edge styles only (dotted
   similar, "?" tile, plum tension, dashed proposed), in light and dark,
   desktop and phone; nothing animates at rest.
7. Status and held/cap facts are state text under the heading / beside
   their controls; no text-only rows remain except the Rebuild and
   Check-library action rows. The frontmatter rule appears once, as help.
8. "Folders left out" is editable on this page (add/remove chips persist
   to `ignore_folders`); a folder left out still appears on the Graph by
   links. Stepper and checks-per-hour are visibly held (DESIGN.md
   disabled treatment) whenever their master is off.
9. "Suggest relations" without a connected/consented provider shows
   "Connect Delu AI first" / held copy in place and starts no check;
   with one, checks respect the hourly cap and the one daily cap, and
   the library-pass estimate names calls and dollars before running.
10. Regression: `cargo clippy -p delu-pad --all-targets -- -D warnings`
    and the page's render tests (element counts updated to the new rows)
    pass; graph benches (`budgets`, `live_query`) stay within budgets.

## 7. Appearance: rows whose effect you cannot see (second part)

Audit of `settings.rs::appearance_page` (plus Typewriter scrolling, whose
home is General › Editing since ux-simplify slice 7):

| Row | Effect visible? | Treatment |
|---|---|---|
| Appearance (System/Light/Dark) | Yes — the page and sample flip at once | None. The healthy example. |
| Dark style (Warm/Black) | Only in dark look; held in light with "Used when the look is dark" | Two swatch previews (warm-dark vs black page) beside the row; held look + reason in place when light |
| Motion (Off/Gentle/Playful) | No — animation cannot be judged from words | Three-frame strip under the row (still → fade / spring positions); tapping a segment plays it once in the strip, then still. Nothing loops (Constitution Art. 2) |
| Paper mode | Yes on the sample, but the help is one long sentence doing the preview's job | Before/after swatch pair (warm paper vs black-on-white); help shrinks to "Auto: stops motion when the device saves power or runs hot." |
| Titles travel | No static effect; held unless Motion is Playful, reason stated in place | Two-frame mini (title in list → title on page); held look stays |
| Interface font / size | Yes — chrome changes at once | None |
| Dim other paragraphs (`paragraph_focus`) | No — no description at all today, and the fade only shows in an open note with the caret mid-page | Mini preview on the row: three paragraphs, middle full ink, others faded, toggling with the switch; the sample page paragraphs follow the same pref |
| Document font / theme / text size | Yes — the sample page is the preview (caption names theme + size) | None; keep as the pattern |
| **Outline** (`hide_outline`, switch draws "on = shown") | **No — a note without headings shows no change, and the row has no description** (desktop rail beside the page; phone: ⋯ › Outline sheet; hidden entirely in focus mode) | **Mini live preview on the row** (below) + one plain line |
| Typewriter scrolling (General › Editing) | Barely — "Keeps the current line centred" only shows while typing a long note | Mini viewport preview on the row: three lines, current line centred vs at top, toggling with the switch |

**Outline preview (the ask).** On the row, right of the switch's column: a
~150 × 72 px miniature drawn with tokens only — a page fragment (H1, H2,
two body lines in serif) with the heading rail beside it (H1/H2 entries in
sans 11). Toggling the switch shows/hides the rail in the miniature at
once; the real sample page on the right gains the same rail so the two
never disagree. At rest the miniature is static (no animation, no frame
requests). Copy: row stays "Outline"; help becomes "Headings listed beside
the page. A note without headings has nothing to list." Phone: same
miniature, rail drawn as the sheet hint ("On a phone it opens from ⋯ ›
Outline") only in the mockup caption, not as extra row copy. The inverted
pref (`hide_outline`) stays internal; the switch keeps drawing on=shown.

Acceptance (Appearance): every row above either changes something visible
on the page/sample at once, or carries a static preview that changes with
the control; held rows (Dark style in light, Titles travel without
Playful, Motion under Paper mode) look held and say why in place;
previews draw in light and dark with existing tokens and cost no frames
at rest.

## 8. Slices when approved (no code now)

1. Master row + in-place download states on the Graph page; Delu AI ›
   More row mirrors it; factory default flip for new saves (Option A).
2. Waiting/held treatments, editable folder chips, status-as-state,
   frontmatter help demotion, preview strip.
3. Appearance previews, built 14 Dec 2026 as its own commits (owner
   approved ahead of the Connections pick): Outline and Dim row minis in
   `settings.rs::appearance_page` that follow their switches at draw
   time (`pref-outline-preview`, `pref-fog-preview` debug selectors).
   The sample page itself is unchanged; swatch pairs, the Motion strip
   and the Typewriter mini stay in the mockup as the pattern for their
   rows if the owner wants them next.
Each slice: `cargo clippy -p delu-pad --all-targets -- -D warnings`,
`cargo test -p delu-pad` render tests for both pages, web build checked
in the Orca browser.

## 9. Bundling spike (14 Dec 2026): ship the model inside the app?

Owner question: "can we not just include this in the app itself?" Measured
on the pinned files (`model.safetensors` SHA-256 verified against
`delu_sync/embed.rs` pins, 14 Dec 2026), spike scripts in
`target/tmp/potion-spike/` (throwaway, deleted with the spike).

| Variant | Raw bytes | gzip / brotli | Quality vs f32 8M |
|---|---|---|---|
| potion-base-8M f32 (today) | 30,236,760 + vocab 219,690 | 28,155,916 / 27,953,443 (+ vocab ~108k) | — (MTEB avg 51.32, model card) |
| Same weights, f16 | 15,118,336 | 14,069,432 | self-cosine 1.0000 on probe |
| Same weights, int8 per-row symmetric (+ f32 scales 118,112) | 7,559,168 | 6,790,668 (+ vocab ≈ 6.9 MB total) | self-cos min 1.0000 (12-sentence probe); pairwise cosine drift mean 0.0001, max 0.0004; top-3 neighbour agreement 36/36 |
| Same weights, int4 per-row symmetric, packed | 3,779,584 | 2,844,466 (+ scales ≈ 3.1 MB total) | self-cos mean 0.9899, min 0.9871; top-3 agreement 33/36 — rejected |
| potion-base-4M f32 (smaller sibling) | 15,118,424 | ~14 MB (est.) | MTEB avg 50.01 (−1.31 vs 8M) |
| potion-base-2M f32 (smaller sibling) | 7,559,256 | ~7 MB (est.) | MTEB avg 47.55 (−3.77 vs 8M) |

F32 weights barely compress (brotli saves 7.6%), so every bundled byte is
paid compressed almost in full. Int8 is near-lossless for mean-pooled
static embeddings (quantisation error averages out over tokens; the 0.4
similarity gate and 0.9 dedupe threshold move by ≤0.0004, far below
eval noise) and keeps the loader wasm32-clean: `delu-embed` stays pure
Rust, per-row scales, dequantise per token while pooling. Smaller
siblings lose real MTEB points to save less than int8-8M does, so the
shrink to make is quantisation, not a smaller model.

Artifact deltas (current measured sizes from `cicd/budgets.json` /
Constitution Article 1; Flatpak has no gate or measurement in the repo,
its delta is the same compressed asset bytes):

| Artifact | Today | + f32 bundle (~28.1 MB) | + int8 bundle (~6.9 MB) | Budget |
|---|---|---|---|---|
| macOS .dmg | ~18 MB (owner figure; gate proposed) | ~46 MB | ~25 MB | <30 MB proposed |
| Release binary | 65,806,832 B (measured) | unchanged if asset is a file, +30.2 MB if `include_bytes!` | unchanged as file | ≤75 MB guardrail |
| Android release APK | 23.5 MB (measured) | ~51.6 MB | ~30.4 MB | <60 MB |
| Web folder (raw / brotli compressed) | 30,666,266 B / 9.7 MB | 61.1 MB / ~37.8 MB | 38.6 MB / ~16.6 MB | ≤35 MB raw guardrail; ≤16 MB compressed |
| Web first load | 28.3 MB raw | ~58.8 MB raw for everyone | ~36.2 MB raw for everyone | same ceilings |

Web therefore never bundles: first load is paid by every visitor,
including those who never open the Graph. Web lazy-loads the same int8
asset from the app's own origin on the in-place tap (Cache Storage /
OPFS, same pins shown in the row), which also removes the huggingface.co
dependency and its allowlist row for this feature.

Licence: `minishlab/potion-base-8M` card data says `license: mit`
(Hugging Face API `cardData.license`, read 14 Dec 2026); its teacher
`BAAI/bge-base-en-v1.5` is likewise MIT. MIT permits redistribution
inside an MIT app with the copyright and permission notice kept; the
quantised asset is a modification, noted as such. Action on approval:
add MinishLab / Model2Vec MIT notice to `THIRD_PARTY.md`, name the
int8 derivation, keep the SHA-256 pins in code for the asset.

Memory/power: bundling changes disk, not RAM. The asset loads only when
the feature is on (`LazyEmbedder`, first use), so off stays 0 MB / 0 %
(Constitution Article 1 budget already states this shape). Keeping the
table int8-resident (dequantise per token) cuts resident model RAM from
~30 MB to ~7.7 MB; at 20,000 notes the on-state total becomes ~34 MB
instead of ~57 MB. Updates: a bundled model changes with the app
release; the graph embedder id (`EMBED_ID`) already versions the index,
so a new asset rebuilds the index once in the background, and a deleted
cache repopulates offline from the bundle instead of re-downloading.

**Owner decision, 14 Dec 2026: keep the standalone download.** "30 MB is
ok, we can leave it as a standalone download, but add it as another screen
in getting started (so the user even knows it's an option)." Bundling is
dropped; the spike's one-line finding stands as a future option only:
int8-8M is near-lossless at 6.9 MB compressed (licence MIT, confirmed),
so the download could shrink to 7.9 MB raw if the loader grows an int8
path — not now. Settings ship as Option A (§3–§6, in-place tap, never at
install), plus the new Getting started screen in §11.

### 5.1 Similar notes vs suggested relations (owner confusion, 14 Dec)

The two groups answer different questions, and the page now names them by
what they give, with the preview showing both line styles side by side:

| | Notes about the same thing | How notes relate |
|---|---|---|
| Group title | Notes about the same thing | How notes relate |
| Master/row | Find notes about the same thing (similar + same question) | Suggest how notes relate |
| Who finds it | This device, by meaning. No network, no model call | Delu, with your model. Sends two short passages per pair |
| Line on the Graph | Dotted (similar), “?” tile (same question) | Dashed proposed, then arrow / plum ≠ when confirmed |
| What you get | Neighbours that mean the same thing | A verdict-shaped link you confirm: backs up, expands on, pulls against |

One sentence, said once under the second group: "Delu only checks pairs
that are already similar, so this needs the group above." That is literal
in code today: relation-check candidates are the Similar and Same-question
edges (`delu_graph/checks.rs::candidates`), so suggested relations depend
on earlier-note search exactly as their previews do. Graph legend and
Connections panel keep the fixed short names (Similar, Same question,
Backs up, Expands on, Pulls against; DESIGN.md §2) — the settings group
names describe the benefit, the preview puts the legend name beside its
line so the two vocabularies meet.

## 10. Every row, read as a first-time user (14 Dec, owner clarity pass)

For each row: what the label alone suggests, what it really does, and the
final label + one plain line (none where the preview or the control itself
says it). Banned in UI copy: "model", "embedding", "frontmatter", "cap",
"relation" unexplained. Costs and privacy appear once per page, with
numbers. Names match the Graph legend and Connections panel short names
(Similar, Same question, Backs up, Expands on, Pulls against) wherever a
line style is shown.

### Connections and graph

| Row | First-time read | Really | Final label + line |
|---|---|---|---|
| State line | A health check | Derived counts (notes, areas, held state) | No label. "Ready · 2,014 notes · 41 areas" as state text |
| Master | Finds duplicate notes | Finds similar meaning + repeated questions on this device | "Find notes about the same thing" + "Notes that mean something similar, and questions you asked twice. Found here, no network." |
| Similar | Exact copies of a note | Closest notes by meaning, dotted line, top few per note | "Similar" + "A dotted line on the Graph, and a group in Connections." |
| Same question | Word-for-word repeated questions | Sentences ending in ?, matched by meaning | "Same question" + "Sentences ending in ?, compared by meaning." |
| How many | How many notes I may write | Cap shown per note, 3–10 | "How many similar notes per note" + none (stepper bounds are the message) |
| Folders left out | Notes deleted from the Graph | Left out of same-thing only; links still count | "Folders left out" + "These notes still join by links. They are left out here." |
| Suggest | Links notes automatically | Delu proposes backs up / expands on / pulls against; only on your confirm | "Suggest how notes relate" + "Delu proposes: backs up, expands on, pulls against. It only checks pairs that are already similar. You confirm; nothing is added until you do." |
| Checks per hour | Grades my writing hourly | Most paid pair-checks Delu may run each hour, inside the daily money limit | "Checks per hour" + "The cost counts toward Delu’s daily limit in Settings › Delu AI." |
| Check whole library | Starts a scan now | One paid pass you start, price shown first | "Check the whole library" + "About 1,240 checks, up to $0.31. It never starts on its own." |
| Count in top bar | Shows a number somewhere | “12 connections · 1 tension” chip in the top bar | "Show connections count in the top bar" + the quoted sample (today's line, kept) |
| First lines zoomed | Previews every note | First two lines under Graph labels, close zoom only, on this device | "First lines when zoomed in" + "The first two lines of a note under its label, close up. Read on this device." |
| Battery layout | Arranges the window on battery | Re-tidies Graph positions; off means new notes sit by neighbours until Tidy | **Fix:** "Tidy the graph on battery power" + "Off: new notes appear beside their neighbours until you press Tidy." |
| Rebuild | Deletes my notes | Deletes the rebuilt-able cache only | "Rebuild the graph" + "Deletes the cache and rebuilds it. Your notes and decisions are kept." |
| Footer fact | Fine print to skip | The one privacy sentence for the page | "Links, tags, sources, areas, layout and paths are worked out on this device with no network." |

Gaps fixed by this pass: "Lay out" → "Tidy … on battery power"; Rebuild line
now says notes are kept; Similar/Same question rows carry the Graph
legend names exactly, with the benefit explained in their lines and the
group title.

### Appearance (and Typewriter scrolling in General › Editing)

| Row | First-time read | Really | Final label + line |
|---|---|---|---|
| Appearance | Changes the app icon | System/Light/Dark look, flips at once | "Appearance" + none (words + instant flip say it) |
| Dark style | A colour choice | Warm dark vs fully black pages; only in dark look | "Dark style" + "Black turns the page fully black. On an OLED screen that saves a little power." Held in light: "Used when the look is dark." |
| Motion | Video smoothness | How much the interface animates | "Motion" + "Off: nothing moves. Gentle: short fades. Playful: springs, and Delu reacts." Preview strip shows each once |
| Paper mode | A paper texture | Still screen, black on white, page-by-page scroll | "Paper mode" + "Still screen, black on white. Auto: stops moving things when the device saves power or runs hot." |
| Titles travel | The note title moves house | Title slides from list to page on open; needs Motion: Playful | **Fix:** "Title glides in" + "When you open a note, its title slides from the list to the page." Held line stays: "Needs Motion set to Playful." |
| Interface font | Changes my writing font | Buttons and menus only | **Fix:** "Interface font" + "Buttons and menus. Your writing keeps its own font." |
| Interface size | Changes my writing size | Buttons and menus bigger/smaller, at once | "Interface size" + none (instant change says it) |
| Dim other paragraphs | Blurs old writing forever | Fades every paragraph except the one being written | "Dim other paragraphs" + none (row miniature says it; built) |
| Document font | Changes everything incl. code | Body and headings; code keeps its own face | "Document font" + "Body text and headings use it; code keeps the theme's monospace face." (today's line, kept) |
| Document theme | Colours only | Whole page look (faces, sizes, colours); sample page is the preview | "Document theme" + none |
| Text size | Zoom for the whole app | Body text size only, caption shows pt | "Text size" + none |
| Outline | An AI summary of the note | The note's own headings listed beside the page; hidden in focus mode, sheet on phones | "Outline" + "Headings listed beside the page. A note without headings has nothing to list." (built, with miniature) |
| Typewriter scrolling | Typewriter sounds or font | Keeps the line being written in the middle of the note | **Fix:** "Keep my line in the middle" + "The line you are writing stays centred as you type." Miniature in mockup frame 7 |

Cold read: a fresh subagent with only the mockup screenshots (no spec, no
code) explains every option; its answers and any fixes are recorded in the
proposal message.

## 11. Getting started: the download offer as its own screen

Owner, 14 Dec 2026: offer earlier-note search in the first-run flow "so the
user even knows it's an option". One new screen in
[`getting-started.md`](getting-started.md)'s flow, same card, same motion
(§12 there: exit-then-enter step change, card-height morph, still footer;
Back slot reserved and inert on the first screen only).

**Position: new screen 5 of 7 — after the Graph screen (4), before Add AI
(was 5, becomes 6; How it looks becomes 7).** Reason: screen 4 just showed
notes connected by links; this screen adds the dotted "same thing" lines
to that same picture, so the preview teaches by addition. It also keeps
the two network asks apart: this screen is on-device (one download, then
offline), the next is connecting an AI account (consent-gated sends) —
two different promises, back to back, never blended.

| Element | Copy / behaviour |
|---|---|
| Eyebrow | "5 of 7" (mono, as today) |
| Title | Notes about the same thing |
| Line (13 words, within the §3 budget) | "Finds notes that mean something similar, on this device. Offline after one download." |
| Preview | Screen 4's graph drawing with dotted Similar lines and a "?" Same-question line added; labels "similar" / "same question" beside their lines (legend names). Settles once on first entry at Playful, painted settled otherwise — the screen-4 rule, no loop |
| Fact line (mono) | "30 MB once · stays on this device · works offline after that" |
| Primary | "Download" — starts the same pinned download as Settings (existing phases: downloading %, checking, loading, ready/failed). Progress replaces the fact line inline ("Downloading · 42%") and updates at most once a second; Continue stays enabled while it runs and the download finishes in the background |
| Secondary | "Not now" (ghost) — advances like Skip; Settings › Connections and graph keeps the master switch, said once under the buttons: "Settings › Connections and graph keeps the switch." |
| Footer | Back (returns to the Graph screen, no settle replay), dots (7), Skip (advances, as on every screen), Continue (advances; primary label Download only until tapped, then Continue is the footer primary and Download's progress line remains) |
| Failure | Inline "Try again", keyword search stays on (existing fallback); flow never blocks |
| Consent | The download sends no note text (`network.md` row); no consent sheet here. Turning it on via Download writes `meaning_search` exactly as the Settings switch does |
| Phone | Bottom sheet card (§12 heights), 48 px Download / Not now, same words |

Acceptance: flow reaches the screen from Graph by Continue/Skip and leaves
by Continue/Skip/Not now/Back/Esc exactly as neighbouring screens; no
preference is written until Download is tapped; tapping writes the same
pref as Settings and starts the same download; leaving mid-download does
not cancel it; reduced motion / Gentle / Off draw the preview settled;
light and dark verified in the Orca browser at 1440 and 390×844.
Renumbering screens 5–7 touches `getting-started.md` §1/§3/§5.4–§5.6 and
the render tests; that edit rides the build slice after owner approval,
with this section as its spec.

## 12. Leaving Settings: one exit, inside the page (non-blocking add-on)

Owner, 14 Dec: the title-bar ✕ reads as closing the window, and Settings
already has "← Back to note" — two exits. Research, briefly:

- Apple HIG (Toolbars): use the standard Back and Close buttons — Back
  retraces a hierarchy, Close closes a modal view; symbols carry distinct
  meanings, so an unlabeled ✕ in window chrome borrows the window's own
  close meaning. HIG Settings: a dedicated settings interface is its own
  scene/window on macOS, whose traffic-light close belongs to the window,
  not the page.
  <https://developer.apple.com/design/human-interface-guidelines/toolbars>,
  <https://developer.apple.com/design/human-interface-guidelines/settings>
- VS Code: Settings is an editor tab inside the main window, closed by the
  tab's ✕ or ⌘W — the close affordance belongs to the page/tab, never the
  window chrome. <https://code.visualstudio.com/docs/configure/settings>
- Notion, Linear, Bear, Things, Obsidian: settings open as an in-window
  page or modal with an in-page back/close affordance (labelled, or a
  chevron), used consistently with the app's other pages; none puts a
  lone ✕ in the OS title bar for an in-window page.

Delupad's Settings is an in-window page (DESIGN.md §7 "Leaving Settings",
decided 4 Dec, amended 5 Dec), so it follows the VS Code / in-window-page
shape, not the macOS separate-window shape:

- Remove the title-bar ✕. The title bar keeps only window controls.
- One labelled exit in the page header: "‹ Back to note" at the left
  (named after the origin, as today) and a "Done" button at the right —
  same action, Esc on desktop. The sidebar's first row becomes the same
  control in the same words, or is dropped in favour of the header one;
  either way there is one visible way out per layout, and it is labelled.
- Phone: sheet grabber dismisses; "Done" sits top-right in the sheet
  header; system Back does the same. No ✕-in-chrome anywhere.

Mockup frame 9 shows before/after, desktop and phone. Build rides the
Connections build slice after approval; DESIGN.md §7 "Leaving Settings"
is updated then to match.

## 13. Cold read (14 Dec): what a fresh reader got wrong, and fixes applied

A subagent with only the mockup screenshots (no spec, no code) explained
every row. Its three likely misunderstandings, all fixed in the mockup
and §10 copy above:

1. **The two groups blur together.** Fixed: group 2's line now opens
   "First, notes must be about the same thing (left group). Then Delu
   proposes…", and the preview caption separates the groups by name.
2. **The legend misreads** ("plum ≠ pulls against" reads as negation;
   "?" did double duty). Fixed: caption now reads "purple double line =
   pulls against · dashed line = proposed, not yet confirmed", the "?"
   tile sits on the solid Same-question line in both previews, and the
   Getting started preview gains the same legend line.
3. **On / Ready / waiting reads as broken.** Fixed: state line in the
   waiting state reads "Waiting for one download · …"; the four repeated
   "Waiting for the download above" suffixes became one sentence under
   the master ("The three settings below turn on when it arrives").

Further fixes from the read, applied to mockup copy and §10: intro no
longer claims "never writes in your notes" (it now says Delu suggests and
never writes your words, matching the header-line fact); "Checks" became
"Pairs compared" (button "Check pairs"); "cache" became "saved working
copy"; footer shortened to defined nouns only; Similar/Same-question
lines now distinguish topic vs repeated question with examples in
different words; GS "keeps the switch" became "You can turn this on later
in Settings › Connections and graph"; GS phone frame gained the preview
and footer. Kept deliberately: "tension" in the top-bar sample (app-wide
fixed vocabulary, DESIGN.md §2; the Graph's Tensions view defines it) and
"areas" in the state line (Graph status-strip term, defined where the
Graph draws areas). The reader's Appearance-board comments were based on
an illegible tall-board capture; the built Dim/Outline minis were
verified separately in the Orca browser (proposal 1 screenshots).
