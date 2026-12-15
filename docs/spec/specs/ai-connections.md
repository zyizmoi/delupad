# Delu AI, Connections and Graph as one thing

Status: proposal for owner approval, 15 Dec 2026. Design only, no app code.
Not part of beta.3; the build starts after beta.3 is cut.
Mockup: [`design/mockup-ai-connections.html`](../../../design/mockup-ai-connections.html),
PNGs rendered to `target/mock/ai-connections-*.png` during review.

Owner, 15 Dec 2026: "combine connections, graphs, and delu ai together?
there are so many similar sounding options and also some of the graph
stuff uses ai right? streamline everything".

Yes, some graph work uses the provider. Three kinds of work, today spread
over two settings pages, one hidden switch, four status lines and at
least sixteen near-synonyms:

| Kind | Runs | Leaves the device | Examples |
|---|---|---|---|
| A. Your links | this device, no model | nothing | links, tags, cites, your frontmatter keys |
| B. Meaning on this device | the 30 MB download, then local | nothing while searching; matched passages may ride along on the next Delu read (kind C) | Similar, Same question, Near this paragraph, areas, earlier passages for contradiction checks |
| C. Your provider | the model you connect | passages named per feature | margin questions (Check me), Suggest how notes relate, contradiction passages |

This spec merges the two pages into one **Delu AI** page (§4), gives every
idea one word (§2), one status vocabulary (§5), scoped consent (§6),
migration that loses nobody's choice (§7), costs before and after (§8),
and build slices (§10). Mockup frames are cited as F1, F2 and so on.

## 0. Earlier owner decisions that stay

Everything below keeps these; where this spec departs, it says so.

| Decision | Source | Status here |
|---|---|---|
| Page name "Delu AI"; persona stays Delu in sentences | delu-ai-settings §0.1 | Kept. The merged page is Delu AI. |
| Three shown providers (ChatGPT, OpenAI, Anthropic, OpenCode Zen, OpenCode Go after the 14 Dec restore), everything else hidden, keys in keychain, saved key never readable | delu-ai-settings §1, §4 | Kept unchanged; the provider list is outside the control budget (§4). |
| Consent asked once ever, caps stay, per-model privacy notes stay | delu-ai-settings §0.3 | Kept in shape; consent becomes scoped per kind of send (§6). This narrows, never widens, what one yes covers. Departure from "once ever, full stop", because one yes today silently covers pair passages some users never turned on. |
| "Find notes about the same thing": master defaults on for new saves, 30 MB downloads only on an explicit tap, never bundled | connections-settings §3 Option A, §9 | Kept. The master moves page (§4), the rule does not change. |
| Similar and Same question keep their own switches under the master | connections-settings §4 | Kept (§4, device card). |
| Suggest how notes relate stays off until a person turns it on; checks only pairs already Similar or Same question; Confirm writes one frontmatter key, undoable, never Delu's words | connections-settings §5.1, idea-visualisation §8.4, §11 | Kept. Off default, candidate rule and Confirm write unchanged. |
| Graph legend short names (Similar, Same question, Backs up, Expands on, Pulls against) match settings | connections-settings §5.1, §10 | Kept, and extended to the margin kind (§2). |
| Linking vocabulary ("Link to a note", "Linked here", `@` or `[[`) | linking-discoverable | Kept. §2 reuses it; nothing renames the link action. |
| Getting started: screen 4 teaches the Graph plus the same-thing switch, screen 5 Add AI saves a credential only, consent still gates the first send | getting-started §1, §5.4, §5.5 | Kept. Screen 4's switch writes the same master (§4); screen 5 stays connect-only. |
| One daily dollar cap shared by reads and pair checks; automatic runs 12/hour spaced 90 s; output caps per Constitution Article 3 | BRIEF §5.2, §10; runtime ledger | Kept. The visible pairs-per-hour cap goes (§4); the dollars were already shared. |
| AI never writes the user's text; no API returns replacement text | Constitution Article 5 | Kept. Confirm still writes only the relation key plus wikilink. |
| Nothing leaves the device unless turned on; the 30 MB download sends no note text | Constitution Article 6; connections-settings §2 | Kept. Download still waits for its tap. |

## 1. Inventory: everything about the three kinds, today

Read in code 15 Dec 2026. Kinds: A links, B device meaning, C provider.
"Cost" is tokens or dollars for C, one-off device cost for B.

### 1.1 Settings › Delu AI (`delu_settings.rs::reader_page`, :2941)

| Control or line | Pref, default | Does | Kind | Leaves device | Cost | Depends on |
|---|---|---|---|---|---|---|
| Provider list, key field, model picker, ChatGPT sign-in | `ReaderPrefs.provider/model` | choose who reads | C | key only, until consent | none | keychain |
| "When it reads": After each paragraph / Every 5 minutes / Only when I ask (`when_it_reads` :4787, `Cadence::label` :693) | `cadence`, Paragraph | when automatic reads run | C | the paragraphs read | per run, §8 | provider, consent |
| "Also check on manual saves" (:4905) | `on_save_check`, off | read on explicit save | C | paragraphs of saved note | per save-read | cadence gates |
| Daily line "4 runs today · $… of $1.00 · cache hit …" (`daily_line` :5086) | derived | today's spend against cap | C | nothing | none | shared ledger |
| Daily limit stepper, behind More (`daily_limit`, step 25c) | `daily_cap_cents` 100, range 0 to 5000 | automatic spend stops at cap; Check me bypasses | C | nothing | the cap itself | shared with pair checks |
| Kinds list, five switches with samples, behind More (`what_it_looks_for` :5233) | `kinds[5]`, all on | which margin notes may appear | C | nothing by itself | none | provider |
| Contradiction kind sub-line (:5270) | same | names the earlier-passage send when on | C+B | up to 5 passages of 800 chars with the draft | inside the read | B retrieval, consent |
| "At most notes per read" stepper, behind More (:5045) | `max_notes` 3, 1 to 6 | cap notes per read | C | nothing | bounds output | none |
| "On battery, Delu reads only when I ask" switch, behind More | `battery_on_ask`, on | battery gate | C | nothing | none | none |
| "Never mid-sentence · always on" locked row | none (a rule) | reads start at boundaries only | C | nothing | none | none |
| "Earlier-note search" row, behind More (`delu_sync/ui.rs::sync_search_row` :648) | `SyncPrefs.meaning_search`, on for new saves (delu-sync.json) | the B master, second home | B | one 30 MB download from huggingface.co, no note text | 30 MB once, then 0 MB RAM-side when off | tap to download |
| Privacy line and "What leaves this device" block, Forget consent (`privacy_line` :3190, `privacy_block` :3250) | `consent_once` | what is sent, per provider | C | nothing | none | provider |
| Consent sheet (`delu_consent.rs`, `what_is_sent` :1101) | `consent_once/consent_declined` | one yes covers reads, contradiction passages and pair passages | C | nothing until Turn on Delu | none | first send |

### 1.2 Settings › Connections and graph (`delu_graph/page.rs::graph_page` :112, `prefs.rs`)

| Control or line | Pref, default | Does | Kind | Leaves device | Cost | Depends on |
|---|---|---|---|---|---|---|
| State line "Ready · n notes · areas · m proposed" | derived | graph health as text | A+B+C | nothing | none | all |
| Master "Find notes about the same thing" + Download/Turn on/Try again states | `meaning_search` (in delu-sync.json) | B on/off and the download | B | 30 MB once | §8 of connections-settings | explicit tap |
| "Similar" switch | `similar`, on | dotted edges, Similar group | B | nothing | local | master |
| "Same question" switch | `same_question`, on | "?" tiles, Same question group | B | nothing | local | master |
| "How many similar notes per note" stepper 3 to 10 | `per_note` 5 | cap shown per note | B | nothing | local | master |
| "Folders left out" chips, default Journal | `ignore_folders` | notes still join by links, no B lines | B | nothing | none | master for effect |
| Preview "What it looks like" legend | none | shows the four line styles | A+B+C | nothing | none | the switches above |
| "Suggest how notes relate" switch | `ai_relations`, **off** | Delu proposes backs up/expands on/pulls against/same question between pairs | C | two passages of up to 600 chars per pair (`checks.rs` :28), 5 pairs per call | per call, §8 | provider, consent, B candidates |
| "Pairs compared per hour" stepper 1 to 12 | `checks_per_hour` 6 (`DEFAULT_HOURLY_CAP`, crates/delu-graph/tools.rs:580) | own hourly throttle; dollars share the daily cap | C | nothing | bounds C | switch above |
| "Check the whole library" button + estimate | on demand | one pass over candidate pairs, price first | C | same passages, in bulk | estimate shown, e.g. about $0.31 | switch above |
| Confirm fact paragraph | none (a rule) | Confirm writes one header line, undoable | C then A | nothing | none | none |
| "Show connections count in the top bar" | `show_count`, on | top-bar chip | derived | nothing | none | none |
| "First lines when zoomed in" | `excerpts`, on | first two lines under Graph labels, close zoom | A (device read) | nothing | local reads | none |
| "Ideas in the Graph" | `idea_nodes`, on | idea discs inside opened notes | A+B | nothing | local | none |
| "Tidy the graph on battery power" | `layout_on_battery`, off | re-layout on battery, 3 s cap | A | nothing | local CPU | none |
| "Rebuild the graph" button | action | delete cache, rebuild; decisions kept | A+B derived | nothing | local rebuild | none |
| Footer fact | none | links/tags/areas/layout are local | A+B | nothing | none | none |

### 1.3 In the app: buttons, states, notices, palette

| Surface | Today (file) | Kind | Problem |
|---|---|---|---|
| Top bar status, count first then state word: waiting, reading, nothing new, stopped, failure (zyizmoi/rootcause-reads-enter, `delu_reader/state.rs`, `delu_shell.rs`) | C | Says the reader's state; the Connections panel says its own words for the same provider wait |
| Top bar connections chip "12 connections · 1 tension" | A+B+C counts | "Tension" here, "Pulls against" in the panel group, "Contradicts an earlier note" in the margin: one thing, three names |
| Connections panel (`panel.rs`; footer on zyizmoi/connections-panel-fix `gx_panel_foot`) | A+B+C | Footer: "Looking for tensions…", "Tension checks are off", "Indexing your notes on this device · n/N", "Up to date · updated …", "Paused · …". True, but a second status dialect beside the bar's |
| Panel group "Near this paragraph" (live passage query, `panel.rs` slice D) | B | A fourth name for B beside Similar and earlier-note search; it is B applied to the caret paragraph |
| Margin contradiction note, kind label "Contradicts an earlier note" (plum double underline) | C with B retrieval | See §3: can duplicate a pair check; label matches neither "Pulls against" nor "Tensions" |
| Tensions view in the Graph (idea-visualisation §6.12) | C outputs | "Tensions" again; sources are margin notes (full plum at once) and confirmed pair checks (dashed until Confirm), stated in the spec but not in the UI |
| Proposed group and proposal cards; Confirm / Not related | C | "Proposed" for the state, "Suggested" nowhere; settings say "Suggest", palette says "Proposed relations" |
| Graph notice strip when B is off: "Similar notes and same questions need earlier-note search (30 MB, on this device). [Turn on]" | B | Names the hidden switch by its internal name; dismissible, per §6.5 |
| Graph status strip "n notes · areas · connections shown · on this device; Reading notes for meaning · n of N" | A+B | "Reading notes for meaning" is B's indexing state in a third dialect |
| Palette: Graph, Connections of this note, Tensions in Graph, Proposed relations, Loose notes (`delu_palette.rs` :308) | A+B+C | Two names (Graph, Connections) for views of one place, no shared filter words |
| Palette cadence commands: Read after each paragraph / every 5 minutes / only when I ask (:208) | C | Mirrors settings; kept (§5) |
| Button "Links" (phone top bar tooltip, linking-discoverable §9 answer 4: now "Connections") and sidebar "Graph" row, "Linked here" | A | Button, panel and Graph side panel share no one name today |
| Getting started screen 4 switch and screen 5 Add AI | B, C connect | Screen 4's switch is the B master before the user has met the word; kept, retitled (§4.6) |
| Check me (pear button, Cmd+Enter) | C | One name everywhere already. Kept. |

Desktop and phone draw the same strings from the same code
(`graph_page` and `reader_page` branch only on width class), so the
inventory above holds for both; phone adds the Connections sheet and
the end-of-note section with the same group names.

## 2. One vocabulary

One word per idea, used in settings, panel, Graph, palette, margin and
getting started. Benefit headlines may describe the gain once ("Find
notes that agree or disagree"); the short word beside the line sample
is the fixed name.

| Idea | The word | Sentence form | Replaces |
|---|---|---|---|
| The reader persona | Delu | "Delu asks questions" | (kept) |
| Ask for a read now | Check me | "press Check me" | (kept) |
| Margin questions from your provider | (no new name; kinds keep their labels) | | "reader", "automatic runs" in user copy |
| Notes about the same topic, found by meaning | Similar | "a similar note" | "Notes about the same topic", "found by meaning", "earlier-note search" as a feature name |
| Asked again in different words | Same question | "asks the same question" | "Same-question detection" |
| Passage near the caret paragraph | Near this paragraph | group heading only | (kept, defined once under Similar in the panel help) |
| Two passages that cannot both stand | Pulls against | "pulls against an earlier note" | "Contradicts an earlier note" (margin kind label becomes "Pulls against"), "Tensions", "tension checks", "contradiction" in user copy |
| The list of pulls-against pairs | Pulls against | palette: "Pulls against in Graph" | "Tensions", "Tensions in Graph" |
| A relation Delu proposes, not yet confirmed | Suggested | "suggested, not yet confirmed" | "Proposed", "Proposal", "relation checks" in user copy |
| Confirming a suggestion | Confirm | "Confirm writes one line to the note's header" | (kept actions: Confirm, Not related, Open) |
| How notes relate | Backs up · Expands on · Pulls against · Same question | settings headline: "Find how notes relate" | "relations", "Suggest how notes relate" as the switch name (kept as the benefit line under the switch) |
| Work on the 30 MB model | (sign, not a word) "On this device" | "On this device · no network" | "earlier-note search", "search model", "meaning search", "local embeddings" in user copy |
| Work sent to your provider | (sign, not a word) "To your provider" | "To {host} · counts toward today's limit" | "with your model", "your model" unnamed |
| The place for one note's connections | Connections | panel, button and Graph side panel all say Connections | "Links" (phone tooltip, already changed), "Proposed" as a place name |
| The map of the whole library | Graph | "Open in the Graph" | (kept; DESIGN.md: never "Map") |
| When Delu works on its own | When it reads (kept control name) | "One choice covers questions and how notes relate" | "cadence" in user copy (internal only), a second switch for pairs |
| The pairs throttle | (gone) | "Counts toward today's limit" | "Pairs compared per hour", "Checks per hour", "relation checks: 2 of 6 this hour" |

Internal names (pref keys, crate types, `EdgeType::PullsAgainst`,
`Kind::Contradiction`) do not change in this step; only user-visible
strings do. A later rename slice may align internals, never required
for the vocabulary to hold.

## 3. Two contradiction paths, stated exactly

There are two ways Delu can find that two passages pull against each
other. They differ in trigger, input, output state and consent scope:

| | While reading (margin) | Pair check (Graph) |
|---|---|---|
| Trigger | A read of the open note (cadence or Check me) | The hourly-budgeted checker over candidate pairs; or Check the whole library |
| Candidates | Up to 5 earlier blocks retrieved for the paragraphs under review: by meaning when B is ready, by keywords otherwise (`delu-reader/session.rs::related`, `retrieve.rs` MAX_EARLIER 5, MAX_CHARS 800) | Only pairs already linked by Similar or Same question, not ignored-folder, not already related or decided (`checks.rs::candidates` :254) |
| Sent | The note plus those earlier blocks, in one read | Two passages of up to 600 chars per pair, 5 pairs per call (`checks.rs` :26) |
| Output | A margin note, kind Contradiction, plum double underline; a plum Pulls against edge exists in the Graph at once | A Suggested relation (dashed); plum only after Confirm, which writes `pulls_against:` |
| Needs | Provider, reader consent, Contradiction kind on | Provider, relations consent (new, §6), Suggest switch on, B ready |
| Cost | Inside the read's tokens | Its own call, shared daily cap |

Can they find the same thing twice? Yes, in one ordering. If the pair
check proposes first (dashed) and a later read finds the same two
passages, the margin note and the Suggested card coexist until the
person acts on one. In the other ordering the check skips the pair,
because candidates exclude pairs already related (`already_related`).
Confirming both would write the same `pulls_against:` key twice (the
second write is a no-op splice of an existing key, but the person
sees two decisions for one disagreement).

Rule for the build (§10 slice 4): one disagreement per passage pair.
The pair key is the two passage hashes the checker already mints
(`Checked::key`). A margin contradiction and a Suggested pulls-against
with the same pair key merge into one record: the plum edge and margin
note stand, the Suggested card is withdrawn with its reason line
counted as seen. The person does not need both paths explained; the
UI shows one Pulls against, with one small source line, "found while
reading" or "suggested by Delu". No other surface changes.

## 4. One settings page: Delu AI

The Connections and graph page closes. Its groups move as §4.3 says.
The Delu AI page gains the device card and loses the hidden second
home for the B switch. Two structures were mocked (F1, F2); F1 is
recommended (§4.1).

### 4.1 Page structure (recommended: F1, cards in one column)

Desktop keeps the two-column Delu AI shape (216 section list, 300 +
rest): left column Connect (provider rows, privacy line), right column
in order:

1. **What Delu does for you** (provider sign on the group):
   - "Ask questions as I write": preview sample (a dashed underline and
     one question, drawn) plus the When it reads segmented control
     (kept three segments, kept labels) and "Also check on manual
     saves" switch under it.
   - "Find how notes relate": preview sample (dashed line, Confirm
     button) plus one switch, label "Suggest how notes relate", help:
     "Delu proposes backs up, expands on, pulls against or same
     question, for pairs that already mean something similar. You
     confirm; nothing is added until you do." Off by default. This
     switch is the §6 relations consent gate.
   - One line: "One choice of when Delu works on its own covers both:
     When it reads." (The pair checker runs inside cadence; Check the
     whole library stays a button in the Graph, §4.4.)
   - "Today" line: spend against the one daily limit, then the Daily
     limit stepper (moved out of More; it is the one limit now).
2. **What stays on this device** (device sign on the group):
   - Master "Find notes about the same thing" switch with its download
     states in place (§0 kept rule), help: "Notes that mean something
     similar, and questions you asked twice. Found here, no network."
   - "Similar" and "Same question" switches, each with its line sample
     (kept from today's page).
   - "Folders left out" editable chips (kept).
   - Legend preview (kept, retitled by §2 words).
3. **More** disclosure (unchanged contents, closed): kinds, "At most
   notes per read" deleted (§4.3), battery switch, never-mid-sentence
   fact, full "What leaves this device" block, Forget consent.

Visible controls besides the provider list: cadence segmented (1),
also-on-save (2), suggest switch (3), daily stepper (4), device master
(5), Similar (6), Same question (7), folders (8). Eight. The model
picker, where one exists, stays beside Connect as today and is not
counted, per the brief.

### 4.2 Rejected structure (F2, two columns of cards)

Left column What Delu does, right column What stays on this device, at
1440. Rejected: at 390 it collapses to the same one column as F1 with
worse order (provider work interleaved with device work), and at
desktop widths the 1086 px of row space (§1.2 page is 560 + 470) makes
the provider column crowd the Connect list. F1's single column reads
top-down on phone unchanged, which is the established Delupad pattern
(settings pages stack; DESIGN.md §7). If the owner prefers F2's
at-a-glance split, it costs nothing at 1440 and more at 390; mockup
shows both so the cost is visible.

### 4.3 Every old setting: keep, merge, move, remove

| Old setting | Verdict | Reason |
|---|---|---|
| Provider, key, model, ChatGPT sign-in | Keep | §0. Outside the budget. |
| When it reads (3 segments) | Keep, one choice for both provider jobs | It is the privacy and spend throttle; pair checks join it (§4.1). |
| Also check on manual saves | Keep | A real, separate trigger people chose; one switch under When it reads. |
| Daily limit stepper + line | Keep, promoted out of More | Now the only visible limit; was already shared. |
| Kinds (5 switches) | Keep behind More | Per-kind taste is real; samples already teach. Contradiction row renamed per §2, sub-line kept. |
| "At most notes per read" stepper | Remove, fixed at 3 | Nobody can judge 2 vs 4 from a settings page; 3 is the evalled default (BRIEF §5.3). Kinds still bound output. One fewer unjudgeable number. |
| "On battery, Delu reads only when I ask" | Keep behind More | Power gate, rarely touched. |
| "Never mid-sentence · always on" | Keep as one help line in More | A rule, not a control (connections-settings fault 2). |
| Earlier-note search row (Delu AI › More) | Merge into device card master | One home for B; the second home is how the owner got stranded (§1.2 audit). |
| Find notes about the same thing master + download | Keep, moves page | §0 rule unchanged. |
| Similar, Same question switches | Keep | §0; a person may want one without the other. |
| How many similar per note (3 to 10) | Remove, fixed at 5 | Unjudgeable from settings; 5 is today's default and the panel folds the rest behind "show more". |
| Folders left out | Keep | Real exclusion, now editable in its only home. |
| Suggest how notes relate | Keep, gains consent gate | §0 off-default rule; §6 scope. |
| Pairs compared per hour | Remove as a setting | Replaced by the one daily limit (brief). Internal safety throttle stays invisible at 6 pairs/hour of scripted pairs, so a stuck candidate list cannot burn the day in a minute; it is not a user choice and never shown. Numbers nobody can judge go away. |
| Check the whole library | Move to the Graph (button beside Suggested count, estimate first) | It acts on the Graph's pairs; its estimate belongs beside them. Settings keeps no bulk-send button. |
| Show connections count in top bar | Move to Graph menu | It describes the top bar and Graph, not provider or device meaning. |
| First lines when zoomed in | Move to Graph menu | A Graph label setting. |
| Ideas in the Graph | Move to Graph menu | A Graph drawing setting. |
| Tidy the graph on battery power | Move to Graph menu | Beside Tidy itself; the Graph status strip already names battery layout. |
| Rebuild the graph | Move to Settings › General › Troubleshooting | A repair action, not a preference (brief). General gains one group "Troubleshooting" with this one row; About stays as is. |
| Graph state line, confirm fact, footer fact | Keep as text, once each | State under the Graph heading in-app; confirm fact under the suggest switch; footer fact becomes the device card's one line. |

Graph menu (new, in the Graph's overflow beside filters): Show
connections count, First lines when zoomed in, Ideas in the Graph, Tidy
on battery. Four switches, same prefs, no migration of values.

### 4.4 Signs: provider or device, on every choice

Each group and each provider-backed row carries a small sign at its
right, mono 11: "To {host}" for kind C rows (host omitted when not
connected: "To your provider"), "On this device" for kind B rows. The
sign is text, never colour alone. Without a provider connected, the
page opens with one plain line under the Connect group: "Nothing is
connected. Questions and suggestions are off. Notes about the same
thing still work on this device." The device card draws fully live in
that state (F4); the provider card draws held with "Connect Delu AI
first" in place of dead switches, as today's Suggest row already does.

### 4.5 Final copy (ships verbatim or returns through this spec)

| Where | Copy |
|---|---|
| Heading | Delu AI (intro kept from delu-ai-settings §3) |
| Group 1 | What Delu does for you |
| Row | Ask questions as I write + sample. Segments kept: After each paragraph · Every 5 minutes · Only when I ask |
| Row | Also check on manual saves (kept) |
| Row | Find how notes relate + sample. Switch label: Suggest how notes relate. Help: "Delu proposes backs up, expands on, pulls against or same question, for pairs that already mean something similar. You confirm; nothing is added until you do." |
| Line | One choice of when Delu works on its own covers both. |
| Line | Today $0.0021 of $1.00 · 4 runs (kept daily line shape) |
| Row | Daily limit, stepper 25c steps (kept) |
| Group 2 | What stays on this device |
| Master | Find notes about the same thing. Help: "Notes that mean something similar, and questions you asked twice. Found here, no network." Providers connected adds: "Matched passages can go with a Delu read to {host}." |
| Rows | Similar · A dotted line on the Graph, and a group in Connections. / Same question · Sentences ending in ?, compared by meaning. |
| Rows | Folders left out · These notes still join by links. They are left out here. |
| No provider line | Nothing is connected. Questions and suggestions are off. Notes about the same thing still work on this device. |
| Kinds row (More) | Pulls against (was Contradicts an earlier note) |

### 4.6 Getting started touch

Screen 4 keeps its picture and switch; the switch label becomes the
master's words ("Find notes about the same thing") and its small line
keeps "30 MB once · works offline after that" (connections-settings
§11). Screen 5 Add AI unchanged (§0).

## 5. One idea in the app: Connections place, one status

**One place, two views.** Connections (list) and Graph (map) are two
views of one place, as the panel already half-does with its List ·
Graph segmented control (idea-visualisation §6.2). The build makes it
exact:

- One name for the panel, its button (top-bar chip, phone sheet,
  end-of-note section) and the Graph's side panel: **Connections**.
- The Graph view keeps the name Graph (DESIGN.md §2) and is the Map
  view of the same place at full width: sidebar Graph row and palette
  "Graph" open it; "Open in the Graph" from Connections switches view,
  not place.
- One filter set: the relation chips (Links, Similar, Same question,
  Cites, Tags, Backs up, Expands on, Pulls against) are one saved
  preference object read by both views; toggling in one toggles in the
  other, and each view's status line names what is hidden with the way
  back (idea-visualisation §6.8, kept). Suggested is not a filter; it
  is a count at the head of the list in both views.
- Palette: "Connections of this note", "Graph", "Pulls against in
  Graph", "Suggested relations", "Loose notes" (§2 words).

**One status vocabulary.** The bar (rootcause-reads-enter) and the
panel footer (connections-panel-fix) converge on the reader's words,
which are the plainer set:

| State | Bar (short) | Panel footer (same words) | Replaces in panel |
|---|---|---|---|
| Nothing to do | (count only) | Up to date · updated 2 min ago | kept |
| Waiting to run | waiting | Waiting · {reason: next paragraph, you finish, window unfocused} | "Looking for tensions…", "Waiting to update", "Paused · …" |
| Reading now | reading | Reading · {n} so far | "Indexing your notes…" stays for B's one-off index only, as its own line |
| Nothing new found | nothing new | Nothing new | "Tension checks are off" becomes group-level text, not a status |
| Stopped at a limit | stopped | Stopped · {one plain reason} (plan limit, daily limit) | "Held: …", "no provider ready" spellings |
| Failed | failure's own words | same words, Try again | kept mechanism |
| B indexing (device) | (not the reader's) | Reading notes for meaning · n of N | kept, B only, clearly device-signed |

The panel footer additionally signs each line: device lines end "· on
this device", provider lines name the host or "your provider". The
bar's tooltip carries the long form; the panel is the long form. No
surface invents its own verbs (indexing/looking/checking collapse to
reading/waiting).

## 6. Consent: one sheet, two scopes

One consent sheet, asked before the first send of each kind. Scopes:

- **Questions** (reads incl. Check me, manual saves, and up to five
  earlier passages of 800 chars for Pulls against when that kind is
  on). This is today's scope.
- **How notes relate** (two passages of up to 600 chars per pair,
  5 pairs per call). New scope.

Rules:
1. Nobody who agreed to less sends more without being asked again.
   Turning Suggest on with only Questions granted opens the sheet
   variant naming pair passages, with Turn on / Not now; Not now
   leaves the switch off. With neither granted, the first sheet (from
   connecting or Check me) asks Questions only; Suggest stays off and
   its switch, when turned on, asks then.
2. The sheet says both scopes in one place when both are asked at
   once (first-ever connect with Suggest already on from a migrated
   pref, §7): two fact rows, one Turn on Delu button. It never asks
   twice in one sitting.
3. "Not now" per scope: declining How notes relate never blocks
   Questions, and vice versa. Forget consent clears both.
4. The relation suggestions stay off until a person turns them on,
   consent or not. Consent alone never enables a feature here.
5. Sheet copy (final): Questions row: "The paragraphs Delu reads, with
   the note's title. For pulls against: up to five passages from
   earlier notes, 800 characters each." Relate row: "Pairs of passages
   from your notes, 600 characters each, to suggest how notes relate.
   Nothing is added until you confirm." Footnote kept, scoped words:
   "Asked once per kind of send: a new provider or note does not ask
   again."

Migration of consent is §7. Provider switching keeps today's rule
(never re-asks): scopes are per library, not per provider, because
the host is named in the sheet and the privacy block per provider
(delu-ai-settings §6). A provider change to a training-on-terms model
is already excluded by the picker rules, not by consent.

## 7. Moving over: migration

All prefs keep their files and keys; new values default as tabled.
Old builds reading new files ignore unknown fields (`#[serde(default)]`
already the pattern); new builds reading old files fill defaults.
Synced libraries are unaffected: relation decisions and frontmatter
live in `.delu/` and notes, formats unchanged. Graph prefs are local
(`delu-sync.json`, preferences), not synced note content.

| Old | New | Rule |
|---|---|---|
| `meaning_search` | device master | Value kept verbatim, incl. explicit off. Download state untouched. |
| `similar`, `same_question` | same switches, device card | Values kept. |
| `per_note` | removed | Value dropped; fixed 5. A saved 8 or 3 is not preserved (unjudgeable number, §4.3); the panel's show-more still reaches every match. |
| `ignore_folders` | same chips | Kept. |
| `checks_per_hour` | removed | Dropped; internal throttle 6/hour. The daily cap was always the binding dollar limit. |
| `ai_relations` | Suggest switch | Value kept (on stays on, off stays off; nothing turns on silently). If on, relations scope starts ungranted: the first automatic pair check pauses in the §5 Waiting state and asks once (§6 rule 1). Check the whole library likewise asks before sending. |
| `show_count`, `excerpts`, `idea_nodes`, `layout_on_battery` | Graph menu switches | Same prefs, new home. |
| Rebuild action | General › Troubleshooting | Same action. |
| `daily_cap_cents`, cadence, on_save, kinds, battery | same | Kept. `max_notes` value dropped, fixed 3. |
| `consent_once: true` | Questions scope granted | Relate scope not granted, even though the old sheet text named pair passages: those passages only ever flowed when Suggest was separately on, and §6 rule 1 governs. Users with Suggest on are asked once, in place, never silently sent. |
| `consent_declined` | both scopes declined | Kept per scope as declined; only the person's own action reopens. |
| `onboarded`, library state | same | Kept. |

## 8. Cost before and after

Prices: Constitution Article 3 measured (light tier median $0.00028,
p95 $0.00052 per read; BRIEF stated Haiku about $0.001). Pair call
today: rules prefix (cached) + 5 pairs × 2 × 600 chars ≈ 6,000 chars
≈ 1,500 tokens in, at most 800 out, thinking off; light-tier priced
at deepseek-low rates this is about $0.0004 to $0.0008 per call.
Assumptions stated; the build slice re-measures with evals before
shipping any prompt change (Article 3 rule).

Per 10 minutes of writing (After each paragraph, 90 s spacing):

| | Before | After |
|---|---|---|
| Questions | at most 6 reads (90 s spacing), realistically 2 to 4 settled paragraphs; about $0.0006 to $0.004 | identical (cadence unchanged) |
| How notes relate, if on | at most 6 pairs/hour throttle: about 1 pair per 10 min, in a 5-pair call whenever candidates exist; about $0.0001 to $0.0002 amortised | same expected rate (internal throttle kept), now governed visibly only by the daily cap; worst case bounded by $1.00/day shared, as before |
| Device meaning | 0 tokens; queries sub-ms | identical |
| Total typical | under $0.005 per 10 min | identical |

Per 150-note library, one Check the whole library pass: candidates are
Similar plus Same question pairs (at 150 notes, a handful to a few
dozen pairs; the button shows the exact count and dollars before
running, kept). At 5 pairs per call and about $0.0004 to $0.0008 per
call, 25 pairs cost about $0.002 to $0.004, well inside the daily cap.
Before and after are the same calls; after, they draw on the one
visible limit only. The pass never starts on its own (§0).

One shared queue: reads and pair checks already share the daily
ledger (`runtime.rs` Spend). They do not share a prompt prefix (rules
and schemas differ; merging would invalidate both caches, Article 3),
so one queue saves no tokens by merging calls. It saves sends by
dedupe (§3 pair key): a pair already judged inside a read is not
resent as a pair check. Expected saving: the duplicate-path pairs
only, small but free. Recommendation: one queue, two prompt shapes,
dedupe by pair key. No idle cost either way (Article 2): both stay
event-driven.

Memory and power (Articles 1, 2): unchanged. B off or idle stays
0 MB and 0 % (LazyEmbedder); removing two steppers removes no work;
the Graph menu switches are the same prefs.

## 9. How others do it

Established practice, sources accessed 15 Dec 2026. Departures named.

| App | Practice | Source | Taken / refused |
|---|---|---|---|
| Obsidian + Smart Connections | Local embeddings by default, no API key; Connections view beside the note; index and exclusions set once in Smart Environment and reused by Lookup/Graph; cloud embeddings only by explicit provider choice | smartconnections.app/smart-connections; docs.smartconnections.app | Taken: device meaning separate from provider work, one exclusions home (our Folders left out), suggested-links-until-you-keep-it. Refused: their score-first list UI; ours groups by named relation (idea-visualisation §1 research). |
| Obsidian core Graph | Graph settings live in the Graph view's own gear menu (filters, forces), not in app Settings | obsidian.md/help/plugins/graph | Taken: Graph look settings move to the Graph menu (§4.3), exactly this split. |
| Capacities | AI fully opt-in; per-space AI enablement; per-feature table of what each feature sends; one budget display in Settings › AI Assistant | docs.capacities.io/more/ai-privacy | Taken: scoped consent per kind of send (§6), the what-sends-where table shape (§1). Refused: per-space AI toggles; Delupad has one library folder, Folders left out is the exclusion unit. |
| Notion AI settings | One AI Command Center: controls, credits, usage in tabs; limits pause agents automatically at zero | notion.com/help/notion-ai-settings-overview | Taken: one page, one limit, spend line beside the control. Refused: workspace/admin roles and credit types (single-user BYOK here). |
| Apple Intelligence | On-device first; server (Private Cloud Compute) only by need, explained in one privacy/support surface; features toggled where they are used | support.apple.com/guide/iphone/apple-intelligence-and-privacy (series) | Taken: sign every row device/provider (§4.4), status words shared (§5). Refused: OS-level toggle; Delupad has no OS surface. |
| Reflect | End-to-end encrypted notes; graph/backlinks local to the encrypted vault | reflect.academy/security-and-encryption | Taken: nothing about connections needs a server. Refused: E2E account model (Delupad is files you own, Constitution Article 6). |

Departure from Smart Connections: their Connections view leads with a
similarity score; ours leads with named relations and shows scores
only inside Similar rows (kept from idea-visualisation §6.2, research
there). Departure from Notion: no credits, one dollar limit in the
user's own provider currency terms (cents of their key's billing via
the existing price table).

## 10. Build slices

Each slice: `cargo clippy -p delu-pad --all-targets -- -D warnings`,
`cargo test -p delu-pad` (scoped suites named), web build in the Orca
browser at 1440 and 390. No slice changes file formats.

1. **Vocabulary strings.** §2 renames in margin kind label, palette,
   panel groups, Graph strip, settings copy; wait/reading/stopped
   convergence (§5) between bar and panel footer. Tests: render tests
   asserting old strings updated; `rg` guard for banned synonyms in
   user copy (Tensions as graph view, Contradicts an earlier note,
   earlier-note search, Pairs compared) returns nothing outside tests
   and history docs. Pictures: F5 panel and Graph frames.
2. **One page.** Delu AI page per §4.1 (device card in, More contents
   fixed, steppers out), Connections and graph section removed,
   Graph menu with the four look switches, Rebuild to General ›
   Troubleshooting, Check the whole library button to the Graph.
   Prefs: `per_note`, `checks_per_hour`, `max_notes` stop being read
   (fields stay for one release, ignored, then removed). Tests:
   settings render tests for both old pages replaced; migration test
   (§7 table) in prefs tests. Pictures: F1 to F4, F6.
3. **Consent scopes.** Two-scope consent state, sheet variant, Suggest
   switch gate, library-pass gate, migrated-on Suggest pauses at
   Waiting (§6, §7). Tests: consent unit tests per scope (decline one,
   grant other; forget clears both; migrated `consent_once` grants
   Questions only). Pictures: F3 sheets.
4. **One disagreement per pair.** Pair-key dedupe across margin and
   Suggested (§3), shared queue ordering, internal pair throttle
   replacing the setting. Tests: crates tests in delu-graph checks +
   delu-reader session (same pair both orders, one record; second
   Confirm is no-op). Pictures: F5 tension card with source line.
5. **Shared filters, one place.** One filter pref object for
   Connections list and Graph; status lines name hidden types in both.
   Tests: filter persistence across views; strip text tests. Pictures:
   F5.

Slices 1 to 3 are independently shippable; 4 needs 3's consent gate;
5 is independent. Getting started screen 4/5 copy rides slice 1.

## 11. Mockup and Hallmark component check

`design/mockup-ai-connections.html`, Delupad tokens (design-notes §3),
DESIGN.md §7 settings rows and §11 phone metrics. Frames: F1
recommended page desktop 1440 light; F2 rejected two-column desktop;
F1 phone 390; F1 dark; F3 states (nothing connected, connected, model
not downloaded, stopped at limit, all off); F4 device card working
without provider; F5 Connections panel and Graph with shared filters;
F6 before/after with control and word counts. One line each:

- Default: flat rows, hairline dividers, no cards around groups (§7); the two preview samples are the only framed surfaces.
- Hover: paper-3 at 60% on rows, 90 ms, transform-free (DESIGN §7 states table).
- Focus-visible: 2 px `--focus` ring at once; switch and stepper keep shared focus path.
- Active: 1 px press shift on buttons only; rows unchanged.
- Disabled/held: ink-4 text, held reason in place (waiting for download, connect first, consent scope), never a bare grey control.
- Loading: download and indexing states are text with mono percent or counts, at most one update per second; no spinners (Constitution Article 2).
- Error: failed download offers Try again in place; stopped-at-limit line names the limit and the helping button.
- Success: ink check plus words, never green; "Ready · search runs on this device" form kept.
- Contrast: ink/paper 16.5:1, ink-3 5.7:1 per design-notes §3 measurement; plum only as line, tile and label, never fill behind prose.
- Touch: 48 px rows and switch on phone frame; segmented stacks full-width as today.
- Type: serif only for the writer's sampled words; sans for Delu and chrome; mono for counts, hosts and limits. No italic headings.
- Motion: none at rest; samples draw static; hover 90 ms only.

## 12. Questions for the owner

1. **Page name.** Keep "Delu AI" for the merged page (recommended:
   §0 decision, persona already named Delu in sentences), or rename to
   "Delu and connections"? Recommendation: keep Delu AI. Reason: the
   13 Dec decision is recent, and the device card is labelled as its
   own group, so the name no longer hides it.
2. **Pairs throttle.** Remove the visible pairs-per-hour stepper and
   govern pair checks by the daily limit alone, keeping an invisible
   internal 6/hour safety throttle (recommended), or keep a visible
   hourly cap? Recommendation: remove the setting. Reason: two limits
   for one spend is the confusion being fixed; the daily dollar cap
   already bound every pair check.
3. **Unjudgeable numbers.** Fix "how many similar per note" at 5 and
   "notes per read" at 3, deleting both steppers (recommended), or
   keep one of them? Recommendation: delete both. Reason: nobody can
   pick 5 vs 7 blind; the panel's show-more and kind switches give the
   real controls.
4. **Tensions rename.** Rename the view and margin kind to "Pulls
   against" everywhere (recommended), or keep "Tensions" for the
   Graph view only? Recommendation: rename everywhere. Reason: one
   word per idea is the point of the exercise; "Pulls against" is
   already the legend and panel word.
5. **One place.** Make Connections list and Graph one place with
   shared filters (recommended), or keep them as separate views that
   merely share names? Recommendation: one place, two views. Reason:
   the panel already has List · Graph; shared filters end the
   "hidden in one, shown in the other" class of bug, and the capacity
   is one pref object.

## 13. Acceptance criteria

1. Settings shows one Delu AI page; no Connections and graph section;
   at most 8 visible controls besides the provider list (§4.1 count).
2. `rg` for the replaced user strings (§2 table, right column) in
   `apps/delu-pad/src` returns nothing outside tests, comments naming
   internals, and history docs.
3. B works with no provider connected, page says so (§4.4); Suggest
   cannot send before its consent scope (§6), tested per scope.
4. Migration: sweep of old pref files loads with §7 outcomes; explicit
   offs stay off; nothing gains a send without an ask.
5. One disagreement per passage pair in both orders (§3), tested.
6. Bar and panel footer use only §5 status words; B indexing line
   signed as device work.
7. Costs re-measured with evals before any prompt-touching slice
   ships (Article 3); §8 numbers updated or confirmed.
8. Web build checked in Orca browser at 1440, 390 and dark; idle CPU
   spot check unchanged (no new timers).
