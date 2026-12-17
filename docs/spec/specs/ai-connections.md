# Delu AI, Connections and Graph as one thing

Status: approved by the owner 15 Dec 2026 (structure A, words, folder
scope, agree-row scope, When default). Design only, no app code.
Building starts after beta.3 and a separate OK. Not part of beta.3.
Mockup: [`design/mockup-ai-connections.html`](../../../design/mockup-ai-connections.html),
PNGs in `target/mock/ai3-*.png`, every frame rendered and viewed.
Approved by the owner 16 Dec: a small menu on every note (§5.1), Turn on
right in the list, everything on after one yes (§6), the download inside
that yes (§6.1), what Delu finds counts without a Confirm (§5.1), a link stays neutral and
the menu says where a card comes from (§5.5), one word above each title,
the same from both notes (§5.1). Clickable:
[`design/mockup-agree-yourself.html`](../../../design/mockup-agree-yourself.html).

Owner, 15 Dec 2026: "combine connections, graphs, and delu ai together?
there are so many similar sounding options and also some of the graph
stuff uses ai right? streamline everything".

The first draft stapled the two old pages together and kept five names
for the same-thing work. The approved design (§2, §4, §5) replaces it.
Kept from the drafts: the inventory (§1), the two findings (§3, §6),
the migration rules (§7), costs (§8) and research (§9). Structure B
(one dial for how much Delu does) lost because it cannot map the
commonest old combination, questions on with pair checks off, without
sending more or less (§4.3).

Three kinds of work, in user words:

| Kind | Runs | Leaves the device |
|---|---|---|
| Your links | this device, no model | nothing |
| Similar notes | this device, after one 30 MB download | nothing while searching |
| Your AI | the provider you connect | passages, per feature (§1) |

## 0. Earlier owner decisions that stay

| Decision | Source | Status here |
|---|---|---|
| Page name "Delu AI"; persona stays Delu in sentences | delu-ai-settings §0.1 | Kept. Settled, not re-asked (§12). |
| Shown providers (ChatGPT, OpenAI, Anthropic, OpenCode Zen, OpenCode Go), keys in keychain, saved key never readable | delu-ai-settings §1, §4 | Kept. In structure A the list hides behind Change once connected. |
| Consent, caps, per-model privacy notes stay | delu-ai-settings §0.3 | Kept. One sheet, one yes, naming every kind of send (§6). |
| "Find notes about the same thing": master defaults on for new saves, 30 MB downloads only on a tap, never bundled | connections-settings §3 Option A, §9 | Changed 16 Dec: the one yes names the 30 MB and starts it (§6.1). Without that yes it still waits for a tap. Never bundled. |
| Suggest directions stay off until a person turns them on; candidates are already-similar pairs; Confirm writes one frontmatter key, undoable, never Delu's words | idea-visualisation §8.4, §11 | Changed 16 Dec: on by default after the one yes (§6). Off stays off. Confirm goes: what Delu finds counts at once and lives in `.delu/` (§5.1). Only the person's own pick in the menu writes the key, undoable. Candidates and "never Delu's words" are kept. |
| Linking vocabulary ("Link to a note", "Linked here", `@` or `[[`) | linking-discoverable | Kept. |
| Getting started screen 4 (Graph + similar switch), screen 5 Add AI saves a credential only | getting-started §1, §5.4, §5.5 | Kept; screen 4's switch writes the Similar row's device switch. |
| One daily dollar cap shared by reads and pair checks; automatic runs 12/hour spaced 90 s | BRIEF §5.2, §10 | Kept. The visible pairs-per-hour cap goes (§4.3). |
| AI never writes the user's text | Constitution Article 5 | Kept. |
| Nothing leaves the device unless turned on | Constitution Article 6 | Kept whole (6.3, 6.5). "On by default" means on after the yes: before it no note text leaves and nothing is downloaded. |

## 1. Inventory: everything about the three kinds, today

Read in code 15 Dec 2026. Kinds: A links, B device meaning, C provider.

### 1.1 Settings › Delu AI (`delu_settings.rs::reader_page` :2941)

| Control or line | Pref, default | Does | Kind | Leaves device | Cost | Depends on |
|---|---|---|---|---|---|---|
| Provider list, key field, model picker, ChatGPT sign-in | `provider/model` | choose who reads | C | key only, until consent | none | keychain |
| "When it reads": After each paragraph / Every 5 minutes / Only when I ask (`when_it_reads` :4787) | `cadence`, Paragraph | when automatic reads run | C | paragraphs read | per run, §8 | provider, consent |
| "Also check on manual saves" | `on_save_check`, off | read on explicit save | C | paragraphs of saved note | per save-read | cadence gates |
| Daily line "4 runs today · $… · cache hit 82%" (`daily_line` :5086) | derived | spend vs cap | C | nothing | none | shared ledger |
| Daily limit stepper behind More | `daily_cap_cents` 100 | automatic spend stops at cap; Check me bypasses | C | nothing | the cap | shared with pair checks |
| Five kind switches behind More (`what_it_looks_for` :5233) | `kinds[5]`, all on | which margin notes may appear; Contradiction row names the earlier-passage send | C (+B retrieval) | up to 5 passages of 800 chars with the draft, when that kind is on | inside the read | provider, consent |
| "At most notes per read" stepper behind More | `max_notes` 3 | cap notes per read | C | nothing | bounds output | none |
| "On battery, Delu reads only when I ask" behind More | `battery_on_ask`, on | battery gate | C | nothing | none | none |
| "Never mid-sentence · always on" locked row | none (rule) | reads start at boundaries | C | nothing | none | none |
| "Earlier-note search" row behind More (`delu_sync/ui.rs` :648) | `meaning_search`, on for new saves | the B master, second home | B | one 30 MB download, no note text | 30 MB once, 0 when off | tap |
| Privacy line, "What leaves this device", Forget consent | `consent_once` | what is sent, per provider | C | nothing | none | provider |
| Consent sheet (`delu_consent.rs`, `what_is_sent` :1101) | `consent_once/declined` | one yes covers reads, contradiction passages and pair passages | C | nothing until Turn on Delu | none | first send |

### 1.2 Settings › Connections and graph (`delu_graph/page.rs::graph_page` :112)

| Control or line | Pref, default | Does | Kind | Leaves | Cost | Depends on |
|---|---|---|---|---|---|---|
| State line "Ready · n notes · areas · m proposed" | derived | graph health as text | all | nothing | none | all |
| Master "Find notes about the same thing" + Download states | `meaning_search` | B on/off, download | B | 30 MB once | §8 | tap |
| "Similar" switch | `similar`, on | dotted edges, Similar group | B | nothing | local | master |
| "Same question" switch | `same_question`, on | "?" tiles, Same question group | B | nothing | local | master |
| "How many similar notes per note" 3 to 10 | `per_note` 5 | cap per note | B | nothing | local | master |
| "Folders left out" chips, default Journal | `ignore_folders` | join by links only, no B lines | B | nothing | none | master for effect |
| Legend preview "What it looks like" | none | four line styles | all | nothing | none | switches |
| "Suggest how notes relate" switch | `ai_relations`, **off** | proposes backs up/expands on/pulls against/same question | C | 2 passages ≤600 chars per pair, 5 pairs/call (`checks.rs` :26) | per call, §8 | provider, consent, B candidates |
| "Pairs compared per hour" 1 to 12 | `checks_per_hour` 6 | own hourly throttle; dollars share daily cap | C | nothing | bounds C | switch |
| "Check the whole library" + estimate | on demand | one pass, price first | C | same passages in bulk | shown estimate | switch |
| Confirm fact paragraph | none (rule) | Confirm writes one header line, undoable | C then A | nothing | none | none |
| "Show connections count in the top bar" | `show_count`, on | top-bar chip | derived | nothing | none | none |
| "First lines when zoomed in" | `excerpts`, on | first two lines under labels | A | nothing | local | none |
| "Ideas in the Graph" | `idea_nodes`, on | idea discs in opened notes | A+B | nothing | local | none |
| "Tidy the graph on battery power" | `layout_on_battery`, off | re-layout on battery, 3 s cap | A | nothing | local CPU | none |
| "Rebuild the graph" | action | delete cache, rebuild; decisions kept | A+B | nothing | local | none |
| Footer fact | none | links/tags/areas/layout are local | A+B | nothing | none | none |

### 1.3 In the app

| Surface | Today (file) | Kind | Problem |
|---|---|---|---|
| Top bar status: waiting, reading, nothing new, stopped (zyizmoi/rootcause-reads-enter) | C | Plain words; panel footer has its own dialect for the same wait |
| Top bar chip "12 connections · 1 tension" | counts | Tension here, Pulls against on the card, Contradicts an earlier note in the margin |
| Connections panel as landing (zyizmoi/connections-panel-fix; gallery `connections.html`): header count, one filter row All/Tensions/Related/Links, groups, tension card kind row "Pulls against" + em "Suggested", footer "Up to date" / "Looking for tensions…" / "Plan limit used up until 22 Dec" + Change model | A+B+C | Anatomy kept (§5). Filter says Tensions, card says Pulls against: two words, one thing |
| Panel group "Near this paragraph" (live passage query) | B | B again under a fourth name; to a person it is similar notes near the caret. Kept as a group heading only; the feature is Similar (§2) |
| Margin contradiction note "Contradicts an earlier note", plum | C with B retrieval | Third name for the tension; can duplicate a pair check (§3) |
| Tensions view; Proposed group/cards; Confirm / Not related | C | "Proposed" names a state as if a kind (§2) |
| Graph notice when B off: "Similar notes and same questions need earlier-note search (30 MB…). [Turn on]" | B | Internal name; the Similar row on the new page is the one home |
| Graph strip "Reading notes for meaning · n of N" | B | B's indexing state, device-signed in §5 |
| Palette: Graph, Connections of this note, Tensions in Graph, Proposed relations, Loose notes; cadence commands (`delu_palette.rs` :208, :308) | all | Words fixed by §2; cadence commands kept |
| Getting started screen 4 switch, screen 5 Add AI | B, C connect | Kept (§0) |
| Check me | C | One name already. Kept |

Desktop and phone draw the same strings from the same code; phone adds
the Connections sheet with the same groups.

## 2. Words: one word per idea, tested in place

The word frame (`words` PNG) puts each candidate in the top bar, a
filter, a card and a Graph line. Findings:

| Place | Disagrees | Tensions | Pulls against |
|---|---|---|---|
| Top bar | "1 disagrees" (verb where a count noun belongs) | "1 tension" ✓ | "1 pulls against" ✗ |
| Filter | "Disagrees · 1" (odd as a category) | "Tensions · 1" ✓ | "Pulls against · 1" (long, verb phrase) |
| Card | "≠ Disagrees with this note" ✓ | "≠ Tension" ✓ (quotes below say the rest) | "≠ Pulls against this note" ✓ clearest here |
| Graph line | "disagrees" ✓ | "tension" ✓ | "pulls against" ✓ clearest here |

Decided 15 Dec: **Tensions** everywhere it is counted. Decided 16 Dec: the
card and the Graph line say **Disagrees** and **Agrees**, without "this
note" or "it", because the owner found such sentences confusing (§5.1). Since 16 Dec there is no word for an unconfirmed
state, because there is no such state (§5.1). Same words in the top bar, filters, cards, the
Graph, Settings and Getting started. (Reason recorded: Tensions is the
only candidate that works as the countable noun the bar and filter
need; "1 disagrees" and "1 pulls against" fail there.)

| Idea | The word | Replaces |
|---|---|---|
| Provider persona / connection | Your AI; Delu in sentences | "your model", provider unnamed in feature copy |
| Ask for a read now | Check me | (kept) |
| Margin questions | (kind labels kept, except below) | "reader", "automatic runs" in user copy |
| Disagreeing passages | Tensions where it is counted (bar: "1 tension"; filter, group, view); Disagrees on the card, in the menu, on the Graph line, in its legend and table | This note disagrees with it, It disagrees with this note, Pulls against, Contradicts an earlier note, tension checks |
| Supporting passages | Agrees, everywhere (card, menu, Graph line, legend, table) | This note agrees with it, It agrees with this note, Agrees with this note, Backs up (the arrow keeps the `supports:` direction) |
| Developing a note | Expands on | (kept; no plainer word exists) |
| A relation Delu found | "Found by Delu", at the foot of the open menu, nowhere else | Proposed, Suggested, Confirm, "not yet confirmed", "counts only if you confirm it" |
| Same subject, found on the device | Similar (filter chip, group heading, Graph filter); Similar topic (card line, table); Find similar notes (Settings row, last line); similar notes (every other sentence) | Find notes on a similar topic, Similar, Similar passages, Similar while you write, Find notes about the same thing, earlier-note search, search model, by meaning; Near this paragraph as a feature name (group heading may stay) |
| Asked twice | Same question, only as the "?" line's legend word | (kept) |
| A link the person made | Linked (card, Graph line, legend, table); Just linked in the menu; Links where it is counted (filter, group) | You link to it, It links here, Linked here, Just a link; Similar topic on a linked note |
| Where a card comes from | One line at the foot of its open menu: Linked in this note / Linked in <title> / Found on this device, no AI / Found by Delu / Marked in <title> (§5.5) | From your link, a sign on the card, "found by meaning 0.62" |
| Agree/disagree pair work | Spot where notes agree or disagree (row) | Point out notes that agree or disagree, Suggest how notes relate, relation checks, pairs compared |
| Device work sign | This device | On this device · no network as a group banner over contradictory copy |
| Provider work sign | Your AI | To api.openai.com per row (host named once, on the Your AI line) |
| Skipped folders | Folders Delu skips | Folders left out |
| When work runs | When (After each paragraph / Every 5 minutes / Only when I ask) | cadence in user copy |

Rule that fixes the first draft's contradiction: a sign never sits over
text that sends. The row for similar notes says only device facts
("on this device without AI"); the one downstream fact, that matched
passages can ride along on a read, lives once in More's privacy block
and on the Tension kind's sub-line there, where the send belongs.

## 3. Two contradiction paths, stated exactly (kept finding)

| | While reading (margin) | Pair check (Graph) |
|---|---|---|
| Trigger | A read of the open note (When, or Check me) | Checker over candidate pairs; or Check the whole library |
| Candidates | Up to 5 earlier blocks for paragraphs under review: by meaning when the model is there, by keywords otherwise (`session.rs::related`, MAX_EARLIER 5, 800 chars); in the browser always by keywords (§5.5) | Only similar-topic and same-question pairs, linked notes among them (§5.5), not skipped folders, not already related or decided (`checks.rs::candidates` :254) |
| Sent | Note plus earlier blocks, one read | Two passages ≤600 chars per pair, 5 per call |
| Output | Margin note + Tension at once | The relation at once: card, count, full line. No note is written (§5.1) |
| Needs | Your AI, the one yes (§6), row on, Tension kind on | Your AI, the one yes (§6), row on, the model there |

Same pair twice: today yes, when a pair check comes first and a later
read finds the same passages. Build rule: **one thing, counted once.**

- The same passages (passage-pair hash, `Checked::key`) are one record,
  whichever path found them first.
- The same two notes with other passages stay one card, one line and one
  in the count. If one path says agrees and the other disagrees, the card
  shows the disagreement (DESIGN.md: tension first).
- The margin note and the card are two views of it. Dismiss on the margin
  note takes the relation away; a pick on the card that does so takes the
  margin note away. An answer holds for both paths: after Not related a
  later read does not bring the same pair back either.

**The threshold stays.** A pair check drops a low-confidence answer, a
quote that is not word for word in the note, and a reason that fails the
checks (`delu-graph/src/tools.rs::check_relation` :400). Automatic reads
need medium (`delu-ai/src/engine.rs` :80). One hole is closed: a read
by Check me also shows low-confidence notes, and today a low
contradiction among them becomes a Tension edge
(`delu-graph/src/tension.rs::add_tensions` :48). It may stay a margin
note, which the person asked for, but it is not a relation: no card, no
count, no line.

Decided
15 Dec: the "Spot where notes agree or disagree" row covers both
paths. Row off means neither margin tensions nor pair checks happen.
Both paths are on after the one yes (§6, 16 Dec). Migration is §7.

## 4. The approved page: three things Delu can do

Answers, in order: your AI, what Delu does, when, the limit, skipped
folders, More. Drawn at 1440 and 390 (`a1440`, `a390`, dark
`a1440-dark`). The Connections and graph settings page closes; the
full move table is §10.2.

Structure B (one dial: Only on this device / When I ask / As I write)
lost for one reason: it cannot map the commonest old combination,
questions on after each paragraph with pair checks off, without
changing it. A keeps every combination a person has set (§7).

### 4.1 The page

1. **Your AI**: one line once connected ("OpenAI · GPT 6.1 mini ·
   ✓ Works" + Change). The provider list (ChatGPT, OpenAI, Anthropic,
   OpenCode Zen, OpenCode Go, key sign-in field, model where a choice
   exists) shows only when nothing is connected or after Change.
2. **What Delu does**: exactly three rows. Each has a small picture of
   its result, a title, one to three short sentences, a switch, and a
   sign (Your AI / This device):
   - *Ask questions about my writing* (Your AI): "Delu underlines and
     asks about the paragraph you just wrote. It never writes."
   - *Find similar notes* (This device): "Finds notes on the same subject, on this
     device without AI." With the files missing, "One 30 MB download." comes
     next. While the row below is off or has no AI, it ends with "To see
     whether they agree, use the option below." The download never comes
     last: there it would seem to belong to the row below.
     While it runs: "Downloading 12 of 30 MB". While it waits: "Downloads 30 MB
     when you're on Wi-Fi." The bar or Download now stands in its picture
     (§6.1). Same question belongs to it; the two separate switches move to
     More as single features.
   - *Spot where notes agree or disagree* (Your AI): on or off, "Delu compares
     similar notes and says whether they agree. Uses your AI." No AI: "Delu
     compares similar notes and says whether they agree. Needs an AI." with a
     Set up button in the place of the switch; it scrolls up to the providers
     and puts the focus on the first one (§5.3).
     Similar notes off: "Turn on Find similar notes first."; the switch keeps its
     position, and the row it needs is the one above.
     Covers tensions found
     while reading and pair checks (§3). Off means neither. On
     by default, like every row (§6). The two halves are single
     features in More: the compare switch and the Tension kind.
     With the compare switch off in More the row stays on, because
     disagreements are still found while reading, and its sentence says
     so: "Delu checks the paragraph you write. Comparing notes is
     switched off in More." Switching the row off and on again turns
     both halves on.
     Until the download is there only margin tensions by keywords run (§3).
     This switch is the only way to turn it off again. Then what Delu
     found leaves the list, the counts and the Graph; what the person
     picked stays; the answer of a call already sent is dropped. The finds
     stay in `.delu/`: switched on again they are back at once, without a
     new call, except where a passage changed meanwhile. In More, the
     compare switch does this for pair checks, the Tension kind for
     tensions found while reading. Disconnecting the AI is not switching
     off: finds stay. The line in the list then offers
     Turn on (§5.2).

   Similar notes only spots likeness; it makes no judgement about how two
   notes relate. Agreeing and disagreeing is the second row, and the first
   sends people there as long as it is not on. On a phone the sentence has the
   full width, under title and switch: at most three lines at 390. Find similar notes comes first,
   because the other builds on it. The
   switch shows on or off, so no text says "Off.". Ask questions keeps its
   sentence when it is off, and with no AI it says "Needs an AI." with Set up too.

   All three are on once an AI is connected and the person has said yes
   (§6). With no AI, the two AI rows are held, not off.
3. **When**: After each paragraph / Every 5 minutes / Only when I ask.
   Default stays After each paragraph, as today. One choice for both
   kinds of AI work: automatic pair checks run inside When (today
   they run on their own hourly gate), so at Only when I ask pair checks run
   only from Check the whole library in the Graph (fewer sends for
   that one old combination, never more). Line under it: "One choice
   for questions and for agreeing or disagreeing notes. Check me
   always works."
   When, Also check on manual saves and the battery rule are timing,
   not features: "on by default" does not touch them.
4. **Daily limit**: today's use as a bar ("$0.21 of $1.00 today ·
   resets at midnight", sample) plus the stepper. No cache-hit figure.
5. **Folders Delu skips**: one chip list (Journal from the start) +
   Add folder. Semantics (§4.2).
6. **More** (closed): single features (Similar topic, Same question apart;
   compare notes switch; Also check on manual saves; kinds
   incl. Tension; battery), what leaves this device, Forget consent.

Visible controls as drawn: Change (1), three switches (3), When (1),
daily stepper (1), Add folder (1), More (1) = 8. The phone frame
shows the same controls incl. the limit stepper and folders.

### 4.2 Folders Delu skips: what it means, and the Journal notice

Decided 15 Dec. Delu never reads or sends a note in a skipped folder
by itself:

- no automatic reads while typing in such a note (Check me pressed
  inside it still works for that note, by hand);
- no similar-topic lines for or from it (links still join, as today);
- no pair checks involving it;
- no quotes from it sent in a check of another note (earlier-passage
  retrieval excludes skipped folders; keyword fallback too).

Today `ignore_folders` (default Journal) covers only similar notes,
so readers in Journal notes currently get automatic questions and
their passages can be sent for tensions. Migration consequence: on
first run after the update, a person with Journal notes (or any
skipped folder with notes) and questions on sees one line in the app,
once: "Delu no longer reads your Journal by itself. [OK] [Let Delu read
it]" (two folders are named, three or more are counted: "3 of your
folders"). Let Delu read it removes the chip (the way back); OK
dismisses. Remembered in a new pref (`skip_notice_seen`); never shown
twice, never blocks writing. Nobody's provider, consent or cadence
changes with it.

### 4.3 States as pages

All frames show the whole page (all three rows, When, limit, folders):
`s-none` (provider list open, AI rows and When held with "Needs an AI."
and Set up, limit held, similar notes live and naming the option below), `s-nodl` (download on
its way: bar and "12 of 30 MB" in the similar-topic picture, agree row on and
waiting), `s-wifi` (the same row on mobile data: Download now), `s-stopped` (notice,
full bar, When held), `s-off` (all rows off). Dark labelled dark.

## 5. In the app: the landing panel, one filter row, one status

Anatomy is the landing branch's (gallery `connections.html`), kept:
panel header "Connections" + count + graph/close buttons; one filter
row All / Tensions / Similar / Links with counts, selected on paper-3;
groups with right counts; one kind of card for every relation (§5.1);
Near this paragraph
cards; Links rows; footer dot + status, action button when stopped.
The Graph keeps its own row, one chip per line type, which is also its
legend. Both views share one set of hidden line types (kept while the app
runs, not on disk): the list's four chips are ready-made sets over it
(All: nothing hidden; Tensions: only Tensions; Links: only Links;
Similar: everything but Links and Tensions), a choice in one view shows in
the other, and a set made in the Graph that is none of the four leaves no
list chip chosen. While something is hidden, each view says which in its
status line ("Links and Tensions hidden", "Only Tensions shown"), and
"Show all" there brings everything back. Same words in both: Links,
Similar, Tensions. The Graph's side panel is this panel. Changes from
landing, words only:

- The raised tension card with its buttons goes; a tension is a card like
  every other, with the word "Disagrees" (§5.1).
- Bar chip: "12 connections · 1 tension" (already the landing form).
- Palette: "Proposed relations" goes; "Tensions in Graph" stays. The
  Graph's Proposed count, view and queue go (§5.4).
- One status vocabulary, bar + footer: waiting / reading / nothing
  new / stopped / up to date. Landing footer "Looking for tensions…"
  becomes "Reading · looking for tensions" drawn as "Reading"; "Plan
  limit used up until 22 Dec" becomes "Stopped · plan limit used up
  until 22 Dec" + Change model. B indexing keeps its own device line
  ("Reading notes for meaning · n of N") because it is not the
  provider reading. The download of §6.1 adds "Downloading 12 of 30 MB",
  "Waiting for Wi-Fi" and "Waiting for a connection" to the footer. No
  surface invents verbs.

### 5.1 Say it yourself: a small menu on every note

**Approved by the owner, 16 Dec 2026.** Only in the Connections list, not
after an `@` pick. Built after beta.3 with the rest of this spec (slice 6).
Mockup: [`design/mockup-agree-yourself.html`](../../../design/mockup-agree-yourself.html)
(clickable, every state). Marking uses no AI, no key, no consent, no cost.

**The menu.** The line above each title says in one or two words how the
two notes are related, with the Graph's line as sample. Two are neutral:
**Linked**, and **Similar topic** for what the device found (§5.5). Two say
how: **Agrees**, **Disagrees**. It is a button with a small arrow.

The owner, 16 Dec: *"'it links here' and 'you link to it' sounds a little
confusing to the user"*. Who is "it", where is "here"? So each word is the
same from both notes, and no word on a card, in the menu or in its foot is
"it" or "here" for a note. Which note holds the link or the mark stands in
the foot of the open menu (§5.5). Direction stays in the file
(`supports:` in one note) and in the Graph's arrow, which starts at the
note that holds the mark.

The menu writes only to the open note. So everything said in this note can
be taken back in this note, and no other file changes unseen. (Today
Confirm writes `supports:` into the note Delu found it in, also when that
is the other note: `confirm.rs::confirm_relation`. That changes.)

| Pick | What happens |
|---|---|
| Agrees | `supports:` gets `[[Card note]]` in the open note; the Graph draws the arrow towards the card note |
| Disagrees | `pulls_against:` gets it; double plum line with "≠"; the Tensions count rises |
| The other one | One edit: the link leaves one key and enters the other |
| Just a similar topic / Just linked | The mark leaves the key; the card is neutral again. A link in the text stays |
| Nothing | Nothing is written |

- **The message**: "Marked as agreeing" or "Marked as disagreeing", with
  Undo, 8 s, also ⌘Z. Taking a pick back says what it is now: "Marked as just a similar
  topic" or "Marked as just linked". No key
  name and no word about properties, here or in any other message.
- **A mark written in the other note** shows the same word. The menu ticks
  it, its three choices are disabled, the foot says "Marked in <title>.
  You can only change it in that note." and a last row, **Open that
  note**, goes there. Without this a pick would seem to do nothing: the
  other note's mark would still stand.
- **From the Graph** (its line cards and the Tensions page) the card is seen
  from the open note when it is one of the two. When neither is open, no
  note is written: the choices that would write are disabled, the foot names
  where the relation was picked, or says "Open &lt;title&gt; to change it.",
  and **Open that note** goes there.
- **Marks in both notes.** The same word: the menu works for the mark in
  this note, and the foot says "Also marked in <title>." Taken back, the
  card keeps the word, now as the other note's mark, and the message says
  "Removed from this note". Two different words: the card says
  Disagrees (tension first, §3), the tick stands on this note's word, and
  the foot says "Marked as agreeing in this note, as disagreeing in
  <title>."
- A failed write changes nothing and says "Could not save. Nothing
  changed." with Try again. A note that cannot be changed shows the words
  without the arrow, and no menu.
- A marked card keeps its place until the Undo message goes, so it never
  moves from under the pointer; then disagreeing notes stand under
  Tensions, and headings, counts and chips agree. Filter counts change at
  once.
- Motion: the menu opens in 160 ms; the new Graph line is drawn in
  240 ms, the old one fades in 120 ms, the "≠" tile lands with
  `--spring-pop`. Off and reduced motion: at once.
- Keyboard: ↑ ↓ between cards, Enter opens, ↑ ↓ in the menu, Enter picks,
  Esc closes; focus stays on the card's line. Disabled choices can be
  reached and are announced as such.
- Screen readers: the button's name is a whole sentence that starts with
  the word on it and names the open note: "Disagrees with Homes on car
  parks, change"; "Linked with ..., change"; "Similar topic to ...,
  change". For a mark of the other note the end is "marked in <title>"
  instead of "change"; for a note that cannot be changed it is left out.
  The card itself is named by its title.
- Phone: every target is 48
  high. Near the bottom of the list the menu opens upwards.

**What Delu finds simply counts.** The owner, 16 Dec, about Confirm on the
card: *"why is it still asking the user if AI is already connected and
switched on?"* Confirm existed only to write into the note, and nothing has
to be written into a note to show a relation.

- **The card is like every other**: the relation line in full colour with
  the same menu, the title that opens the note, the passage. It is counted
  under Tensions or Similar, and the Graph draws the full line, at once.
- **Delu's question stays** under the passage, as plain text: "Could the
  new homes keep a few spaces for people who cannot walk far?". Sans and
  ink, no button. It stays while the relation it asks about stands, also
  after the person picked the same relation.
- **The note file is not touched by a find**, not one byte. Find, question
  and passages live in `.delu/` (Constitution, Article 5, points 3 and 4).
- **Other kinds Delu finds** use their own words on the same card: "Expands
  on", "Same question". Such a relation stands as one more row, ticked, at
  the top of that card's menu. An agreement that runs the other way is
  simply "Agrees".

**The menu on a find** has one row more, and a foot:

| Pick on a find | What happens |
|---|---|
| The ticked relation | It becomes the person's: the key is written as in the table above, always in the open note, so it can be taken back there. If Delu found that the other note supports this one, the arrow now starts at this note. "Marked as disagreeing". Nothing on screen asks for this |
| The other one | The person's word replaces Delu's; the question goes |
| Just a similar topic / Just linked | The relation goes, the card stays. "Marked as just a similar topic" or "Marked as just linked" |
| Not related | The relation goes and the note leaves the list and this Graph; a note the text links to stays as a link. "Marked as not related" |

One pick, one Undo: it brings back exactly what was there, question and
margin note included. Only a pick of agrees or disagrees writes to a note;
the other two write one event to `.delu/`. Focus after Not related: the
next card's line, else the one before.

**Whose word it is** stands only in the open menu, at its foot: "Found by
Delu" and the two passages it rests on, up to two lines each, in the
same place where every other card says where it comes from (§5.5). The
card carries no sign. Checked on the drawn cards: a find is the only card with
a question under it, in Delu's sans and not the writer's serif, so it does
not read as the person's own mark; a second sign would say it twice. Screen
readers get the foot as the menu's description.

**The person's word stands.** A marked pair is never checked again
(`checks.rs::candidates`). After a mark is taken back, after Just a
similar topic or Just linked and after Not related, Delu does not bring
the pair back unless one of the two passages changes, as with today's Not related.

### 5.2 The last line of the list: one offer, six cases

The line follows two plain facts and nothing else. There is never more
than one.

| | Similar notes on | Similar notes off, or never fetched |
|---|---|---|
| **No AI** | Delu can spot where notes agree or disagree. Needs your own API key or a local model. **Set up** × | Find similar notes on this device, without AI. One 30 MB download. **Turn on** × |
| **AI on** | none: the list ends with its last card, with no line and no empty space | Find similar notes and where they agree or disagree. One 30 MB download. **Turn on** × |
| **AI switched off** | Delu can spot where notes agree or disagree. **Turn on** × | as AI on; the press switches both on, as the line says |

- **Similar notes come first**, because agreeing and disagreeing is found
  among them. They are free and need no AI, so nobody has to connect one to
  learn about them.
- **"One 30 MB download." only while the files are not on the device.**
  Switched off with the files there, that sentence goes, and the press works
  at once.
- In a build before 0.3.0, and on a device that cannot run a local model
  (phones), the Set up line says "Needs your own API key." The rest of the
  table is the same on phones.
- **The Graph's strip** says the same words with the same button and ×,
  and ×'s one stored choice covers both. A press there looks at no note.
  A build that cannot find similar notes keeps its own sentence there.
- **An empty list** ("Nothing here yet.") has the same line under it, in each
  of the six cases.

**What the two facts mean.**

- *AI switched off*: an AI is connected, and the agree row or its compare
  switch is off. The owner, 16 Dec: *"ALL AI features should be turned on by
  default if a provider is set up"* and *"if switched off and ai connected
  then yes there should be the panel to prompt to switch on"*. How it got off
  makes no difference: switched off, Not now, or an old file that says off.
- *Similar notes off*: their row is off, or the files are missing and
  nobody has started the download. With no AI these two are the same to a
  person, so they get one offer. With an AI and the yes given, the download
  starts by itself (§6.1), so there off means switched off. A download that
  runs or waits counts as on.
- Neither fact ever changes the other, except by a press on the line that
  names both.

The line is there from the start; nothing has to be marked first. It scrolls
with the list, so it never covers a card. A download that waits for Wi-Fi by
itself is no case of this table and has its own line (§6.1).

In short: similar notes says "without AI" and finds the same subject, agreeing
and disagreeing needs an AI and says whether two notes agree.

**Turn on works right there**, without a trip to Settings, and does what its
line says:

- *No AI*: switches similar notes on. No sheet, because nothing is sent to
  anyone: one file comes to the device. The line folds away, the foot says
  Downloading 12 of 30 MB, then the cards and the dotted Graph lines fade in
  where they belong (240 ms; reduced motion: at once).
- *Similar notes on, AI switched off*: switches on the agree row and its
  compare switch.
- *Similar notes off, with an AI*: switches on similar notes, and the agree
  row with its compare switch if they are off.
- If the one yes (§6) was never given, the sheet comes first whenever an AI
  is connected. Not now there changes nothing.
- The size is in the line, so the press is the answer to it: the download
  starts at once, also on mobile data.
- A Tension kind the person switched off in More stays off. Switching off
  again is done in Settings (§4.1); then the line that fits is there.

**The next offer waits.** After similar notes were switched on with no AI,
Set up does not follow in the same sitting. First the person sees what they
got. The line comes when a note is opened after a list was shown with the
files there, also if that list had no similar topic to show. Opening
the same note again counts, and so does coming back from Settings. It is kept
in memory only; a restart is a new sitting. While the download runs there is
no line either, because there is nothing to press.

**Never called a local model.** The 30 MB are "similar notes",
"this device" and "30 MB download", on every surface. "Local model" and "this
computer" are for the model a person runs themselves (Ollama, LM Studio),
which is an AI like any other in the list. The words to change are in §5.5.

After the press, with an AI:

1. Pressed, or back from Settings with an AI in use: the line folds away in 160 ms (reduced
   motion: at once). That Delu is at work shows only in the status at
   the foot of the panel: Reading, then Up to date.
2. A missing download comes first (§6.1). Finds from before are back at once
   (§4.1). Then one look at this
   note's pairs that were not compared yet: one call, at most 5 pairs,
   inside the daily limit (§8). It also runs at Only when I ask: the press is the ask.
3. What it finds shows where it belongs and counts at once (§5.1). The
   card's own word changes from Similar topic or Linked to Agrees or
   Disagrees, with Delu's question under the passage, and the card is lit where it stands
   for 1.2 s (paper-3; the light goes in 240 ms, reduced motion: at
   once). The count on Tensions goes up. The Graph draws its full line. No sentence announces it. If the
   card is out of view, the count is the sign: the list never scrolls by
   itself, and a card that grows above the view does not move what the
   person is looking at.
4. Nothing found: the status says Up to date. A refused key, no money,
   the daily limit or no network: the status at the foot, with its
   button, as for every read (§5). Never in this line.

**Focus and screen readers.** The pressed button is gone, so the focus
goes to the last card, on its relation line; in an empty list to the chosen
filter. The same after × and
Download now. A card that changes while it has the focus keeps it. A held Enter presses once, never the next
control that gets the focus. The status at the foot is the live region
(`role="status"`): it is read when its word changes, not at every MB.

**× hides the line for the present pair of facts**, also after a restart and
an update, and nothing else steps forward in its place. A change in either
fact ends that, and the line that fits is there. Going back from Settings with
no AI is no ×, and the line still says Set up. Not now on the consent sheet is
no × either, and the line says Turn on.

Stored: `agree_hint`, the pair × was pressed in (one of the five with a
line). It is cleared as soon as the pair is another one. Files there or
missing is no part of the pair. No counters, no note names.

### 5.3 Set up opens Settings, Delu AI

The owner, 16 Dec: there is one list of providers, in Settings. No sheet
repeats it.

- **From the last line of the list**, Set up opens Settings › Delu AI at the
  providers, with the focus on the first one and **Back to note** at the top,
  on phones too.
- **From the row in Settings**, the person is already on that page: it scrolls
  up to the providers (240 ms; reduced motion: at once) and the focus goes to
  the first one. Nothing opens over the page.
- Signing in or adding a key happens in the provider's own row, as always,
  with its check and its error there. Then comes the one yes (§6). Enter in
  the key field only connects: the sheet takes the focus itself, not its
  button, so no repeated Enter can say yes.
- **After the yes the page stays.** The person goes back with Back to note;
  nothing jumps. After the yes or Not now the focus is on Back to note.
- **Back at the note** the list is where it was, the line is gone and Delu
  starts with this note, as in §5.2. The focus goes to the last card, or to
  the line if one is there. With no AI connected nothing has changed and the
  line still says Set up. After Not now the AI is connected and switched off,
  and the line says Turn on.

Why an AI is needed stands in the line itself ("Needs your own API key or a
local model."), so the page needs no extra words for people who come from it.

### 5.4 What goes from the app

Every place with Confirm, Suggested or Proposed today, read in code 16 Dec
(`apps/delu-pad/src/`, names first, lines may move):

| Place | Today | After |
|---|---|---|
| List, proposal card (`delu_graph/ui/panel.rs::gx_proposal_card` :1093) | dashed card, "proposed · 2 min ago", Confirm (A), Not related (D), Open, "Confirm writes supports: in …" | gone; the card of §5.1 |
| List, group "Proposed · by Delu" and rows "… · proposed" (`panel.rs` :1400, :1437) | own group, outside the counts (`core.rs` :627) | gone; finds stand in Tensions and Similar, counted |
| Compare in the list (`panel.rs` :908) | "Keep both · link as Pulls against" | gone; the menu |
| Graph, Tensions view (`ui/lists.rs` :477 to :498) | Open both, Confirm, Dismiss tension | the two passages, Delu's line and Open both stay; Confirm and Dismiss become the menu |
| Graph, Proposed view (`ui/lists.rs::gx_proposed` :530, `Mode::Proposed` in `ui/mod.rs` :43) | queue with Confirm, Not related, Open both | gone |
| Graph top bar, phone chips and menu (`ui/graph_view.rs` :343, :408 to :416, :469, :1085, :2504, :2675) | "Proposed n" | gone |
| Graph canvas (`ui/scene.rs` :401 to :510, `ui/atoms.rs::sample` :136, `ui/compass.rs::style_of` :121, `ui/paint.rs`) | grey line, dashed tile, "+" tile | the relation's own full line and tile |
| Graph, first-open note (`ui/graph_view.rs` :2854) | "A dashed line is a relation Delu proposes; it counts only if you confirm it." | "Delu also finds notes that agree or disagree. Wrong? Change it on the line's card." (the card of a line carries the same relation menu) |
| Graph, table (`ui/lists.rs` :891, :941) | "… · proposed", grey sample | the relation's word and line |
| Graph keys A and D (`ui/mod.rs` :1252) | Confirm, Not related on the card in focus | gone; Enter opens the menu on a relation line |
| Top bar chip (`ui/mod.rs::gx_chip` :1118) | third count, "2 proposed" | two counts; finds are in them |
| Palette (`delu_palette.rs` :336) | "Proposed relations" | gone |
| Address and back list (`nav_history.rs` :51, :752, `#/graph/proposed`) | own place | an old address opens Tensions |
| Settings, Connections and graph (`delu_graph/page.rs` :176, :447, :452, :506, :531) | "n proposed", two legend lines, "You confirm; nothing is added until you do", the Confirm paragraph | gone with the page (§4) |
| Message after Confirm (`Confirmation::toast`, from `panel.rs::gx_confirm` :935, `gx_confirm_id` :963) | "Added supports to this note's frontmatter" | "Marked as …" (§5.1); the write itself (`core.rs` confirm, `glue.rs` :197) stays, for the menu |

Stays, because it is not about a find: Not related on a similar-topic note's
preview and line (`panel.rs` :653, :666, :3128, `graph_view.rs` :1851),
and Dismiss on a margin note (`delu_reader/margin.rs` :1349).

The stored status keeps its name: an event `proposed` in
`.delu/graph/relations.jsonl` now means "found by Delu". No format change.

Texts above this spec that say the opposite and change in the same commit
as slice 4: BRIEF Promise 3, §2 rule 3, §4.5, §5.7 and the risk row "Users
take an AI-proposed relation as fact"; DESIGN.md (words for a proposed
relation, the Confirm toast, the "Proposed, not confirmed" line, "Proposed
relations", "Confirm"); `design/design-notes.md` §12.7 and its line table.
Constitution Article 5 holds as a rule, but points 3 and 4 say "proposed
relation" and "confirming a relation"; only the owner changes those words.

**The risk taken**, and what holds it: Delu can be wrong with nobody in
between. The threshold of §3 stays, both passages are checked word for
word, Delu speaks in a question and not a verdict, one pick takes a find
away with Undo, and no find reaches a note.

### 5.5 Where a card comes from: a link, this device, Delu

The owner, 16 Dec: *"there should be a default neutral option that is not
'similar', since all we know is that the user linked those notes, but not
how they are linked right?"* So the neutral line says only what is known,
and the open menu says who knows it.

| The card is there because | Line on the card | Graph line | Foot of the open menu |
|---|---|---|---|
| The open note links to the card's note | Linked | thin, solid | Linked in this note, and the sentence with the link |
| The card's note links to the open note | Linked | thin, solid | Linked in <title of the card's note>, and the sentence in that note |
| Both link to each other | Linked | one line, thin, solid | both of the above, this note first |
| The device found the same subject | Similar topic | thin, dashed (2 3) | Found on this device, no AI |
| Delu found a relation | Agrees, Disagrees, Expands on, Same question | the relation's line | Found by Delu, and the two passages |
| The person marked it in this note | Agrees, Disagrees | the relation's line | none: the tick is their own word |
| The person marked it in the other note | Agrees, Disagrees | the relation's line, the arrow starting there | Marked in <title>. You can only change it in that note. |

**A link wins over what the device finds.** A note the person links to is
always "Linked", also when the device finds its topic similar or
the same question in it. One note, one card: it stands under Links, is
counted once and has one thin solid line, never a dashed one beside it.
Near this paragraph leaves linked notes out and fills its places with
others. Both notes link to each other: still one card, and the foot
shows both sentences. Embeds count as links. Several links from one note:
its first sentence, up to two lines, with the link drawn as in the note.
The foot writes out the title of the other note, never "it" or "here", in
ink-2 at weight 600 so that it reads as a name; a long title wraps.

- Only what is shown changes. The device keeps its own result, so a linked
  pair is still compared (`checks.rs::candidates`), and when the link is
  deleted the card becomes "Similar topic" at the next refresh.
- A mark or a find on a linked note takes its place on the card, as on
  every card. Taken back, the card is "Linked" again.
- The Graph and its table follow the card: two notes with a link or a relation
  (Agrees, Disagrees, Expands on, Same question) have no similar line, no
  Similar topic row and no count under Similar.
- Filters: Links counts every linked note, also a marked one. Similar
  (called Related until 16 Dec) holds similar notes, agreements, shared
  sources and tags, under one heading of the same word.
- The sentence is read from the open notes and the link index, when the
  menu opens. Nothing is stored and nothing is sent.
- "No AI" is meant literally: the 30 MB file is a fixed table of word
  values. It adds them up per passage and compares the sums on the device
  (`delu-embed::StaticModel`). Nothing is generated, no provider is asked.

**Today** (code, 16 Dec): a linked note with a similar topic stands in two
groups and counts twice, because the groups go by relation type
(`core.rs::connections`, `panel.rs::gx_groups`). The Graph already draws
one line, link before similar, but same question before link
(`scene.rs::rank`): a same question the device found moves behind the
link, one the person wrote stays before it.

**Without the download, or with the row off**, the list holds:

| | Links | What the person picked | Similar topic | What Delu finds |
|---|---|---|---|---|
| No AI | yes | yes | no; the line offers them, no AI needed (§5.2) | no |
| AI on, download not there yet | yes | yes | no | only tensions found while reading, from notes that share words (§3); earlier finds stay |
| AI on, similar notes switched off | yes | yes | no | the same; finds of pair checks go until it is on again; the line offers Turn on for both (§5.2) |
| AI switched off, similar notes off | yes | yes | no | no; one line, and Turn on switches both on (§5.2) |

Nothing stands in for the missing cards: no word comparison, no
placeholder. With no link and nothing picked the list says "Nothing here yet."
Marking works in every state. The page shows these states with its two rows,
Delu AI and Similar notes.

**The browser.** It has the same model and does not compare words for this
list. On the person's press it downloads the same 30 MB files into the
browser's private storage and runs them in the page, so cards, lines and
the foot "Found on this device, no AI" are the same and true there
(`delu_sync/stub.rs::load_web_model`, `graph_embedder`). Three things
differ today:

- **Reads pick earlier notes by shared words, always**, also with the
  model there (`stub.rs::sync_embed_attach` is empty). That decides which
  passages go along with a read, not what the list shows. It stays.
- **After a reload the kept files are not used** until the person switches
  the row on again (`stub.rs::web_embed_kick` waits for `embed_armed`,
  which a press sets). Until then the list has links and marks only. The
  desktop loads its kept files by itself. Build rule: the browser does too,
  when the row is on and the files are there; it never downloads for that.
- The browser may delete the files when space is short. Then the state is
  "not there yet" again, and a new download follows §6.1.

Two old sentences say otherwise and can no longer appear, they go:
"Compares shared words in the browser. The desktop app can compare by
meaning." (`delu_sync/capability.rs` :33) and "Off in this browser build."
(`graph_view.rs` :2757), with `MeaningSearch::DesktopOnly`.

**Words that change in the app** (`apps/delu-pad/src/`): "Similar" in
`scene.rs` :37 (chip, legend, table), "Similar passages · by meaning"
`panel.rs` :1686, "Similar passage" :3052, "Similar while you write" :3174
and `ui/mod.rs` :87 (heading becomes Near this paragraph), "You link to it
here" and "Linked here" `panel.rs` :1587 (both become Linked), "found by meaning 0.62"
`graph_view.rs` :1786, the notices :2757 to :2761, "Similar passages are off"
`embed.rs` :42, the rows of `page.rs` :196 to :479 (§4) and the switch in
`getting_started.rs` :3472. The switch in Getting started takes the title and
the texts of *Find similar notes* (§4.1). No surface says "mark" or "marks" for
what a person did: "what you picked". The message "Marked as …" stays.
DESIGN.md's word table (:97), the section label "Linked here"
(:217), the line table (:786) and the compass (:828, "Backs up") change in
the same commit.

**"Model" for the 30 MB.** From 0.3.0 people can choose a local model, so the
app may not call the download a model too. The mock-ups have no such mix-up
(Settings, Getting started and the sheets checked 16 Dec). The app never says
"local model" for it, but says "the model" or "the search model" here (read on
`main`, 16 Dec; lines may move):

| Place | Today | After |
|---|---|---|
| `getting_started.rs` :3885 to :3891 | Checking / Loading the model on this device… | Downloading 12 of 30 MB, and then the text of the row in §4.1 |
| `delu_sync/ui.rs` :677 to :713, `delu_sync/stub.rs` :571 to :591 | Downloads a 30 MB model from huggingface.co once; Checking / Loading the model | the texts of the row in §4.1 |
| `delu_sync/embed.rs` :42, :51 | the model didn't load; Could not download the search model | Similar notes are not ready. / The download did not finish. · Try again |
| `delu_graph/page.rs` :212 to :221 | Checking / Loading the model; The search model is not downloaded yet | gone with the page (§4) |
| `delu_graph/ui/panel.rs` :3185, :4033 | search model not downloaded; This browser build does not download the search model | the line of §5.2; the second is untrue since the browser has it |
| `delu_graph/ui/panel.rs` :4095 to :4191 | A 30 MB model downloads once; Downloading / Checking / Loading the search model; The search model isn't downloaded yet | the line of §5.2 and the foot: Downloading 12 of 30 MB |
| `trash.rs` :1395 | the downloaded search model | the 30 MB download for similar notes |

Where the download comes from (huggingface.co) is said once, in More › What
leaves this device. The app's name for the person's own model, "On this
computer", stays apart from "this device" in the same way.

## 6. Consent: one sheet, one yes

Approved by the owner, 16 Dec: *"ALL AI features should be turned on by
default if a provider is set up"*. This replaces the two scopes of 15 Dec.

**The rule.** An AI is connected **and** the person has said yes once: then
everything Delu does with AI is on. Questions, all five kinds, notes that
agree or disagree, and similar notes. Before the yes nothing
leaves the device: no paragraph, no passage, and no download starts by itself.
Similar notes need no AI and so no yes: their own press fetches the 30 MB and
sends nothing (§5.2). Constitution 6.3 ("Nothing
leaves the device unless the user turns it on") and 6.5 ("The user knows
what an AI call sends") stay whole; the yes is the turning on. The key
check sends the key and no note text, as today.

**The sheet** (final copy, OpenAI as example):

> **What Delu sends to OpenAI**
> **What you are writing.** The paragraphs Delu asks about, with the note's title.
> **Passages from your other notes.** A few short ones at a time, to see which agree and which disagree.
> Skips your Journal folder unless you press Check me there. Delu stops by itself at $1.00 a day.
> Downloads 30 MB once to find similar notes on this device.
> You can switch off any part in Settings.
> [Turn on Delu] [Not now]

- The skip line names the person's skipped folders ("Skips Journal and
  Work ..."; from three on, "Skips 4 folders ..."; none, no line). The
  amount is the set limit. A plan sign-in says "Counts toward your plan."
- The download line is left out when the files are there, and when similar
  topics were switched off by the person: then they stay off. It is the
  same sentence on mobile data; the row and the foot say that it waits for
  Wi-Fi. After Turn on in a line that named the size it does not wait.
- Exact sizes stay in More › What leaves this device: up to five passages
  of 800 characters with a read, pairs of 600 characters, five pairs a
  call. Voice sends keep their own line on the sheet when they are on.
- **Local model** (0.3.0): "Delu stays on this computer. It reads what
  you write and compares it with your other notes. Nothing is sent
  anywhere." Same two buttons, same download line, no amount.
- It opens right after connecting, in Settings, also when Set up in the list
  led there. Getting
  started only saves the sign-in or key, so there it opens before the
  first send, as today.

**Once.** A new provider, note or day does not ask again, as today; the row
that is picked names the new provider. One exception: a yes given for a
local model said "nothing is sent", so it does not cover a provider on the
internet. The first such provider opens the sheet.

**Not now** keeps everything off that needs the AI; similar notes stay as
they were. The sheet does not open by itself
again. Check me, Turn on in the list or a row's switch open it.

**Off stays off.** What a person switched off is never switched on by an
update, a new provider, a new key, a second yes or Forget consent. Only
their own press does it. Default and choice are stored apart (§7), so a
changed default can never override a choice.

**Forget consent** clears the yes. Nothing is sent until the next one; the
switches keep their positions.

**The daily limit bounds the cost**: reads and pair checks share it, and
pair checks Delu starts by itself keep their own 6 pairs an hour (§8).
Check the whole library is the person's own press: the hour neither holds it nor counts it,
only the daily limit does; its cost is named before the press and Stop ends it.

### 6.1 The 30 MB download

Agreeing and disagreeing notes are found among similar notes,
and finding those needs one download of about 30 MB. It is part of the same yes, with
its size on the sheet. It is never a second question. Without an AI, or after
it was switched off, it starts with a press that names the size: the last line
of the list (§5.2), the row in Settings or Getting started.

The table is for the download that starts by itself. A press on Turn on or on
the row fetches at once, on every connection.

| Connection | After the yes | Status at the foot | Last line of the list |
|---|---|---|---|
| Wi-Fi or cable | Starts at once, in the background | Downloading 12 of 30 MB | none |
| Mobile data, or marked as limited by the system | Waits for Wi-Fi, starts by itself then | Waiting for Wi-Fi | Finding similar notes needs a 30 MB download. · Download now |
| The system cannot tell (some browsers) | On a phone as mobile data, else as Wi-Fi | as above | as above |
| Offline or broken off | Goes on by itself when there is a connection | Waiting for a connection | none |

- **Until it is there**: questions work. Contradictions with earlier notes
  are still found while reading, by keywords (§3). The list shows links
  and the person's marks (§5.5). Similar notes and comparing wait; they
  start by themselves, and the status then goes on as in §5.2. Only
  mobile data leaves something to decide, so only there does the download
  have a line after the last card. It comes only while both facts of §5.2 are
  on, where that table has no line, so there are never two.
- The row for similar notes in Settings shows the same states in its
  picture (`s-nodl`, `s-wifi`).
- Limited connections: Android `ConnectivityManager.isActiveNetworkMetered`,
  macOS `NWPath.isExpensive` or `isConstrained`, Windows connection cost,
  web `navigator.connection` where it exists. The app has no such check
  yet; it is new work in slice 3.
- With no AI connected it waits for a press: Turn on in the list (§5.2), its
  row in Settings, or the switch in Getting started.
- The first index on battery or low power keeps today's rules
  (connections-settings §3). Switching that row off during the
  download stops it and frees what was fetched.

## 7. Moving over

Old files keep loading (`#[serde(default)]`); unknown fields ignored by
old builds; `.delu/` relation decisions and frontmatter formats
unchanged, so synced libraries are unaffected. The full setting-by-setting
table is §10.2; the rules that decide it:

- `cadence`, `on_save_check`, kinds, battery, `daily_cap_cents`:
  unchanged prefs and values. When reads cadence (default After each
  paragraph, as today); on-save/kinds/battery live in More.
- Questions row: new `questions_enabled`, migration true for every
  existing save. Row off is a new stronger off (no automatic questions,
  Check me answers that Delu is off), chosen only by the person.
- Agree row: new `tensions_row`, migration = Tension kind on today, so
  margin tensions continue exactly as today. Row off mutes margin tensions
  and pair checks; a press that switches the row on turns both on, each
  with its own switch in More.
- Compare switch: today's `ai_relations` defaults to off and is always
  saved, so an old file cannot tell "switched off" from "never touched".
  It becomes `compare`: unset (follows the default, on) / on / off.

  | Old file | New value | What the person sees |
  |---|---|---|
  | `ai_relations` true | on | nothing changes |
  | false, yes given (`consent_once`) | off | off, so the line with Turn on is there (§5.2) |
  | false, no yes yet | unset | on after the yes; the sheet names it |

  The second row is the careful reading: it may have been a choice, so it
  is kept off. It is off, so the line is there. Turn on there needs no
  second sheet: the old one named passages from pairs of notes. If the 30 MB
  are missing, the line names them and the press fetches them at once (§5.2).
  From then on every switch is saved only when a person presses it.
- Relations Delu had proposed and nobody answered: with the agree row on they
  count from the first start, from `.delu/`, without a call. With it off
  they are not shown (§4.1). Confirmed ones are in the notes and stay the
  person's; Not related ones stay away. An older Delupad on another
  device still shows the same events as proposed, with Confirm; both
  write the same key, so nothing is lost either way.
- Row for similar notes on iff `meaning_search && (similar || same_question)`;
  individual values preserved in More. Row off writes `meaning_search=false`.
  The default is on in new saves although nothing was fetched, so the row alone
  cannot say what the person sees. New `similar_started`: set by a press on
  Turn on or the row, by a yes whose sheet named the download, and when the
  files are there. Row on, files missing and not set means never fetched: the
  row and the line show it as off. An old yes did not name the download, so
  after an update nothing is fetched; the line offers it. A saved
  `meaning_search` false was a choice and stays off, also after a yes.
- `ignore_folders` value kept; semantics widen per §4.2, with the
  one-time Journal notice (`skip_notice_seen`, new).
- `consent_once` and `consent_declined`: values kept, one yes (§6). New
  `consent_local_only`, set by a yes on the local-model sheet.

Nothing turns on silently for someone who already uses Delu: every send
that existed before exists after under the same gates, except pair
checks at Only when I ask, which become manual (§4.1), and
skipped-folder notes, which stop automatic reads (§4.2, told in the app).
The new default reaches people at the yes that names it.

## 8. Cost before and after (kept)

Measured light-tier read median $0.00028, p95 $0.00052 (Constitution
Article 3); pair call about $0.0004 to $0.0008 (5 pairs, ≤600 chars
each side, cached rules). Per 10 minutes of writing at After each
paragraph: at most 6 reads by the 90 s spacing, realistically 2 to 4,
about $0.0006 to $0.004; pair checks, on by default since 16 Dec, about 1 pair per 10 min
under the internal throttle, about $0.0001; Similar, 0 tokens. The triggers and the throttle stay
the same; what is new is that a new person pays for pair checks too: at
most 6 pairs an hour (the old stepper's words; the limit counts pairs, is filled from the usage
log after a restart and counts failed calls), so at most 6 calls and under $0.005 an hour, inside
the daily limit.
The look after Turn on (§5.2) is one call. Per 150-note
library pass: candidate pairs (a handful to a few dozen) × about
$0.0005/5 pairs, exact estimate shown before running, inside the one
daily limit, before and after. One shared queue: reads and pair
checks already share the daily ledger; merged prompts would break
both caches, so the queue dedupes by pair key (§3) and saves duplicate
sends, not tokens per call. Memory/power unchanged (Article 1/2:
device work 0 MB at rest and off).

## 9. How others do it (kept research)

| App | Practice | Source | Taken / refused |
|---|---|---|---|
| Obsidian + Smart Connections | Local embeddings by default, no key; exclusions set once, reused everywhere; cloud only by explicit choice | smartconnections.app/smart-connections | Taken: device meaning separate, one exclusion list (Folders Delu skips). Refused: score-first list. |
| Obsidian core Graph | Graph settings in the Graph view's gear menu | obsidian.md/help/plugins/graph | Taken: look settings to Graph menu. |
| Capacities | AI fully opt-in; per-feature send table; one budget display | docs.capacities.io/more/ai-privacy | Taken: scoped consent, budget bar. Refused: per-space toggles (one folder here, exclusion list instead). |
| Notion AI settings | One AI page: controls, credits, usage; limits pause at zero | notion.com/help/notion-ai-settings-overview | Taken: one page, one limit, pause-at-limit copy. Refused: roles/credit types (single-user BYOK). |
| Apple Intelligence | On-device first, server by need, explained in one place | support.apple.com Apple Intelligence and privacy series | Taken: sign each row where it runs. |
| Reflect | E2E encrypted vault, connections local | reflect.academy/security-and-encryption | Taken: connections need no server. |

## 10. Build plan

Building starts after beta.3 and a separate OK. Each slice merges
alone: no slice needs a later one to keep the app correct, and every
slice leaves both old pages' remaining controls working. Order is
the recommended merge order; 3 and 4 may swap.

Dependencies on in-flight work (named, not hidden): the Connections
panel landing (`zyizmoi/connections-panel-fix`: filter row, cards,
footer) for slices 1 and 5; the reading states
(`zyizmoi/rootcause-reads-enter`: bar waiting/reading/stopped) for
slice 1's status words and slice 4's Waiting pause; Getting started
(`zyizmoi/getting-started`, screen 4 switch) for slice 2's retitle.
`main` was merged first (already an ancestor, 15 Dec check). If a
dependency has not landed, the slice lands its half on the current
surface and the rename follows in the dependency's own strings pass;
nothing here blocks on a branch by name.

### 10.1 Slices

Each slice: `cargo clippy -p delu-pad --all-targets -- -D warnings`,
scoped `cargo test -p <crate>`, web build in Orca at 1440/390/dark,
pictures checked against §4/§5 frames.

1. **Words and status (strings only).** §2 words in margin kind
   label, panel card kind row, palette, bar chip, Graph strip; §5
   status convergence (footer "Looking for tensions…" → Reading;
   stopped line). No pref or format change. Tests: render-string
   tests updated; guard grep for banned synonyms in user copy.
2. **The page.** §4 page: Your AI line + Change, three rows, When,
   daily bar, Folders Delu skips, More; Connections and graph page
   removed; Graph menu gains the four look switches; Rebuild to
   General › Troubleshooting; Check the whole library button to the
   Graph. Row gates wired to existing prefs per §7 (questions/tensions
   row prefs new). Tests: settings render tests; migration sweep
   (§10.2) over fixture pref files old→new; getting-started screen 4
   writes the same pref as the Settings row.
3. **One yes, download, folder skip.** §6 sheet and the on-by-default
   rule; §6.1 download inside the yes with the limited-connection check;
   §4.2 skip semantics in retrieval, reads, similar notes and pair candidates;
   Journal one-time notice. Needs slice 2. `docs/architecture/network.md`
   (what turns the download and pair checks on) changes in the same commit.
   Tests: no note text and no download before the yes, for every path; after
   it all features on; each switched-off feature stays off across update,
   new provider, new key, Forget and second yes; Not now sends nothing and
   does not reopen; local yes does not cover a remote provider; Enter in
   the key field cannot say yes; limited connection waits, Download now
   starts, regained connection resumes; skip tests (no automatic read in
   a skipped folder, Check me works, no quotes from skipped in another
   note's check, notice once only).
4. **What Delu finds counts, once.** §3 one thing per pair across margin
   and pair check; §5.1 finds as ordinary cards and lines with Delu's
   question; everything in the table of §5.4 goes, with the texts named
   there; pair checks inside When; internal 6/hour throttle replaces the
   setting. When stays usable while either of the two AI rows (ask
   questions, agree or disagree) is on: with pair checks inside it, it is
   no longer about questions alone. Merges together with the menu of slice 6: without it there is
   no way to say a find is wrong. Tests (delu-graph checks, delu-reader
   session, render):
   - **a low-confidence answer is not shown as a relation**: from a pair
     check, from an automatic read and from Check me; no card, no count,
     no line. Medium is shown. The threshold values are pinned;
   - a find leaves every note byte for byte as it was, and is in the
     list, the count, the chip and the Graph at once;
   - same pair by both paths, in both orders: one record, one card, one in
     the count; other passages of the same two notes: still one card;
   - no Confirm, Suggested, Proposed or dashed mark on any surface;
     `#/graph/proposed` opens Tensions;
   - switched off: finds leave list, counts and Graph, own marks stay;
     on again: they are back with no call; a find whose passage changed
     meanwhile is not;
   - old unanswered proposals show as finds after the update, no call.
5. **Shared filters.** One filter pref object for panel list and
   Graph; status lines name hidden types in both. Tests: persistence
   across views; strip text tests.
6. **Say it yourself and Turn on in the list (§5.1 to §5.3, approved
   16 Dec).** The menu on linked and similar-topic cards, writing the same
   frontmatter keys; the neutral lines and the foot of the menu (§5.5), with
   one card per note; Not related on a find; the new
   messages; the last line
   in its six cases, and the mobile-data line of §6.1; Set up to
   Settings and back (§5.3). Needs slice 3 for Turn on and Set up.
   Tests: write, switch, clear and undo round-trips; plain link
   unchanged when nothing is picked; a marked pair is never a candidate
   again; picking the relation Delu found writes the key once and the foot
   of the menu goes; Just a similar topic, Just linked and Not related
   write nothing to a note,
   and the pair comes back by neither path until a passage changes; one
   Undo after each of the four picks restores card, question, margin note,
   count and line; no key name in any message; Turn on sends nothing without the
   yes, then one call of at most 5 pairs; after Turn on, Set up and Download now
   no line and no space is left, the focus is on the last card, the
   status alone is announced; a find changes card, count
   and Graph without scrolling the list; switching the row off in Settings
   drops a late answer; a failure shows only in the footer.
   Where a card comes from (§5.5):
   - a note that is linked and has a similar topic is one card, "Linked",
     under Links, one in the count and in the top bar, one thin
     solid line and no dashed one; the same with a same question the
     device found, when the other note has the link, when both have it, and
     for an embed;
   - opened from either note, the card has the same word for a link, a
     similar topic, an agreement and a disagreement; "it links", "you link",
     "links here", "this note agrees" and "this note disagrees" are on no
     surface;
   - a mark in the other note: the word, the tick, three disabled choices,
     the foot with its title, Open that note; no pick changes a file; the
     arrow starts at that note;
   - marks in both notes, the same and different: the word, the tick and
     the foot as in §5.1; taking back changes only the open note's file;
   - picking an agreement Delu found in the other direction writes only to
     the open note;
   - the button's accessible name in each state (§5.1);
   - it is not in Near this paragraph, and is still a pair candidate;
   - link deleted: the card becomes "Similar topic"; link added: the
     reverse; a mark on it stays through both;
   - the foot is right for each source: "Linked in this note", "Linked in
     <title>" or both, each with its own sentence, "Found on this device, no AI", "Found by
     Delu" with both passages, none on the person's own mark; opening it
     writes and sends nothing;
   - without the model, and with the row off: links and marks only, no
     similar topic in list, counts or Graph; a tension found while reading
     by shared words is still shown;
   - browser: the same cards with the model there; after a reload with the
     files kept they come back with no press and no download; with the files
     gone nothing is fetched before a press;
   - "Similar" alone, "by meaning" and "shared words" are on no surface.
   The line (§5.2), one test per case of its table, each with cards, with an
   empty list, on a phone and after a restart:
   - No AI, similar notes off and never fetched: the same line, with the size
     only while the files are missing; No AI, similar notes on: Set up;
   - AI on and similar notes on: no line and no space (the mobile-data line
     of §6.1 apart); AI on or off with similar notes off: the line that names
     both; AI off with similar notes on: Turn on;
   - AI off gives the same line for each way to get there: the agree row, the
     compare switch, Not now on the consent sheet, an old file with
     `ai_relations` false and the yes given;
   - Set up in the line opens Settings › Delu AI with the focus on the first
     provider; Back to note returns to the same note, with nothing connected,
     after the yes (one look at the note, not before) and after Not now; no
     jump by itself; Set up in the row opens nothing and moves the focus up;
   - the sentence about the option below stands in the similar notes row
     exactly while the agree row is off or has no AI;
   - never two lines, also while the download runs, waits or fails;
   - Turn on with no AI: no sheet, no provider call, one fetch at once, also on
     mobile data; the AI stays unconnected; cards and dotted lines appear;
   - Set up does not come in the same sitting; it comes at the next opening
     after a list was shown with the files there, also with no similar topic in it;
   - files there: no size in the line, no fetch, cards at once;
   - Turn on with both off switches both on; with no yes yet the sheet comes
     first, and Not now leaves both off;
   - switching one fact in Settings never changes the other;
   - × hides it, also after a restart and an update, and no other line takes
     its place; a change in either fact brings the line that fits;
   - a press that named the size never waits for Wi-Fi; the automatic download does;
   - no surface calls the 30 MB a model or a local model (string guard);
   - the line never switches anything on by itself.

### 10.2 Full move table: old setting, new place, saved value

| Old setting (page) | New place | Saved value |
|---|---|---|
| Provider list, key field + Paste/Test/Remove, model picker, ChatGPT sign-in (Delu AI) | Behind **Change** on Your AI line; list shown when unconnected | unchanged (`provider`, `model`, keychain) |
| When it reads (Delu AI) | **When** segmented | unchanged (`cadence`); default After each paragraph |
| Also check on manual saves (Delu AI) | More | unchanged (`on_save_check`) |
| Daily line with cache % (Delu AI) | **Daily limit** bar, cache figure deleted | derived only |
| Daily limit stepper (Delu AI › More) | **Daily limit** stepper beside bar | unchanged (`daily_cap_cents`) |
| Five kind switches (Delu AI › More) | More; Contradiction kind renamed Tension | unchanged (`kinds`); row gate per §7 |
| At most notes per read (Delu AI › More) | removed, fixed 3 | dropped |
| On battery switch (Delu AI › More) | More | unchanged (`battery_on_ask`) |
| Never mid-sentence row (Delu AI › More) | More, one fact line | n/a (rule) |
| Earlier-note search row (Delu AI › More) | merged into **Find similar notes** row | unchanged (`meaning_search`, §7 rule) |
| Privacy block, What leaves, Forget consent (Delu AI) | More; sheet copy per §6 | unchanged (§7) |
| Consent sheet yes/no (first send) | one sheet, one yes (§6) | unchanged (`consent_once`, `consent_declined`); new `consent_local_only` |
| State line Ready… (Graph page) | deleted; Graph strip in-app keeps counts | derived |
| Find notes about the same thing master + Download (Graph page) | **Find similar notes** row; download by the one yes (§6.1) or its row | unchanged (§7 rule) |
| Similar switch (Graph page) | More single feature | unchanged (`similar`) |
| Same question switch (Graph page) | More single feature | unchanged (`same_question`) |
| How many similar per note (Graph page) | removed; 5 in a new library | a chosen number keeps working (`per_note`, up to 10) |
| Folders left out chips (Graph page) | **Folders Delu skips** | unchanged value (`ignore_folders`); wider semantics §4.2 |
| Legend preview (Graph page) | deleted (row pictures + Graph legend say it) | n/a |
| Suggest how notes relate (Graph page) | More compare switch, on by default | `ai_relations` → `compare` unset/on/off (§7) |
| Pairs compared per hour (Graph page) | removed; internal throttle, 6/hour in a new library | a chosen number keeps working (`checks_per_hour`, up to 12) |
| Check the whole library (Graph page) | Graph, beside the Tensions count | action unchanged |
| Confirm fact paragraph (Graph page) | deleted; nothing to confirm (§5.1) | n/a |
| Proposed view, count and palette entry (Graph) | deleted; finds count under Tensions and Similar (§5.4) | unchanged events in `.delu/` |
| Show connections count (Graph page) | Graph menu | unchanged (`show_count`) |
| First lines when zoomed in (Graph page) | Graph menu | unchanged (`excerpts`) |
| Ideas in the Graph (Graph page) | Graph menu | unchanged (`idea_nodes`) |
| Tidy the graph on battery (Graph page) | Graph menu | unchanged (`layout_on_battery`) |
| Rebuild the graph (Graph page) | General › Troubleshooting | action unchanged |
| Footer fact (Graph page) | device sign + More privacy block | n/a |
| (new) Questions row | — | `questions_enabled`, migration true |
| (new) Agree row master | — | `tensions_row`, migration = Tension kind on |
| (new) Last line of the list | Connections list (§5.2) | `agree_hint`: the pair of facts × was pressed in; missing = line shown; cleared when the pair changes |
| (new) Similar notes started | — | `similar_started` (§7) |
| (new) Journal notice | in-app one-time line | `skip_notice_seen` |

Old builds ignore the new fields; new builds default them as tabled.
Frontmatter keys (`supports:`, `pulls_against:`, `same_question:`) and
`.delu/` decisions do not change, so synced libraries keep working.

## 11. Hallmark component check (run on the drawn components)

Tokens: DESIGN.md wins; every colour below is a token, no raw values.
One line per component per state that applies; "n/a" where it does not.

**Feature row (picture, title, sentence, switch, sign).**
Default: flat row, hairline under, picture tile well fill. Hover:
paper-3 at 60% on the row, 90 ms. Focus: 2 px --focus ring on the
switch at once. Active: switch thumb moves 160 ms, no row shift.
Disabled/held: ink-4 text, held reason in the sentence, switch at 45%.
Loading: not applicable (static row; download state replaces the
picture, §4.3). Error: failed download puts Try again in the picture.
Success: switch on = ink track, paper thumb; never pear or green.

**Segmented control (When).** Default: paper-2 track, rule-2 border,
raised selected segment with note shadow. Hover: ink-2 to ink text.
Focus: ring on the control. Active: segment swaps at once, no slide.
Disabled: 50% with reason line under it (stopped state). Loading:
n/a. Error: n/a. Success: selected segment ink 650.

**Daily stepper + bar.** Default: rule-2 border, mono value, keys
ink-2. Hover: paper-3 keys. Focus: ring. Active: 1 px press on keys.
Disabled: n/a (limit editable even at cap; raising is the recovery).
Loading: n/a. Error: store failure keeps old value, line says so.
Success: bar fill ink, width = today/limit, label in mono; at cap the
fill is full and the Stopped notice appears (§4.3).

**Result pictures.** Default: well fill, rule-2 border, radius 10,
writer's words serif, Delu's question sans, pair quotes mono-small.
Hover: none (pictures are samples, not controls; turning picture
hover into action is the row switch's job). Focus/active/disabled:
picture dims with a held row. Loading: download button in picture.
Error: Try again in picture. Success: static, never animated at rest.

**Switch.** Default off: paper track, rule-3 border, raised thumb.
On: ink track. Touch: 44×26 track (§11 frames). Focus ring 2 px.
Disabled: 45% + reason. No loading state; the download lives in the
picture, so the switch never spins.

**Panel filter chip (landing).** Default: transparent, ink-2, mono
count. Selected: paper-3 fill, ink 650. Hover: paper-3 at 60%. Focus:
ring. Disabled: n/a (empty filter shows its own empty state, gallery
"Nothing here"). Loading: footer dot pulses only while work runs and
motion allows (landing behaviour, kept). Error: footer names the
plain failure + action button. Success: footer "Up to date".

**Relation line and menu (§5.1).** Default: line sample, words, small
arrow, no box. Hover: paper-3 at 60%, 90 ms. Focus: ring at once. Open:
paper-3, menu raised with pop shadow, tick on the current one; on a find
Not related as a fourth row. Foot under a hairline, sans ink-3, the
writer's sentences serif: Linked in this note, Linked in <title>, Found on
this device, no AI, Found by Delu, or Marked in <title>; none on a mark
made in this note. A mark of the other note: choices at 45%, the ticked one
at full strength, Open that note below them. Active:
1 px press. Disabled: words without arrow. Loading: n/a (written at
once). Error: toast with Try again. Success: the words themselves, plum
for disagrees, ink for agrees, plus the toast.

**Card of a find (§5.1).** Default: as every card, plus Delu's question in
sans ink under the passage. Just arrived: paper-3 for 1.2 s. Hover, focus,
active: those of its line and its title; the card itself is no control.
Disabled (note cannot be changed): words without the arrow. Loading,
error, success: n/a; work and failures stand in the footer.

**Last line of the list (§5.2).** Default: hairline above, ink-2 text, one
outlined button, ×. Hover, focus, active: as every
button. Wraps, never cut; "30 MB" stays together. Under "Nothing here
yet." it is the same. Pressed: it folds away in 160 ms and leaves no
space. Disabled, loading, error, success: n/a; those show in the footer
and on the card.

**Consent sheet (§6).** Default: raised, radius 14, pop
shadow; bottom sheet on phones. Focus: kept inside, starts on the sheet;
Esc is Not now. One primary button. Loading, error: n/a; the key is checked before, in its
row in Settings. Success: the sheet closes, the page behind it stays.

Contrast: ink on paper 16.5:1, ink-3 5.7:1 (design-notes §3). Plum
only as line, glyph and label. Serif only for the writer's words.
Nothing animates at rest; hover 90 ms only.

## 12. Decisions recorded, 15 Dec 2026

- Page: **A**, three things Delu can do (§4). B removed; one line on
  why it lost is in §4.
- Words: **Tensions**, **Agrees with this note** (§2; since 16 Dec the card
  says Agrees and Disagrees), same in bar,
  filters, cards, Graph, Settings and Getting started. "Suggested" as a
  state word was decided here too and dropped on 16 Dec.
- **Folders Delu skips**: Delu never reads or sends a skipped note by
  itself; Check me inside one still works; Journal included from the
  start; one-time in-app notice with a way off the list (§4.2).
- **Agree row covers both** margin tensions and pair checks; off means
  neither (§3).
- **When default** stays After each paragraph; no setting a
  person made changes by the move (§4.1, §7).

Approved by the owner, 16 Dec 2026:

- **One word, the same from both notes** (§5.1): "'it links here' and 'you
  link to it' sounds a little confusing to the user". Linked, Similar
  topic, Agrees, Disagrees. Which note holds the link or the mark stands
  in the foot of the open menu, by title.
- **A link is neutral and stays a link** (§5.5): "there should be a default
  neutral option that is not 'similar', since all we know is that the user
  linked those notes, but not how they are linked right?" "Linked"
  wins over what the device finds; "Similar" becomes "Similar topic"; the
  open menu says where a card comes from. The filter Related stays (called Similar since 16 Dec).
- **What Delu finds simply counts** (§5.1): "why is it still asking the
  user if AI is already connected and switched on?" No Suggested, no
  dashed card, no Confirm. Nothing is written into a note by a find; the
  menu corrects it, with Not related and one Undo. Replaces "Confirm
  writes one key" of idea-visualisation §8.4 and BRIEF §4.5.
- **The threshold is not lowered** for it (§3), and a low-confidence
  answer is never a relation, also not after Check me.
- **A small menu on every note** to say it yourself, cards in the list
  only, not after `@` (§5.1). The buttons on one card at a time
  (direction A) are dropped; git keeps them.
- **Turn on right in the line**: "why not just allow users to toggle it on
  right here" (§5.2).
- **Two facts, one line, one kind of off** (§5.2): "there should also be
  options for if the user didnt enable the local model". Meant is the 30 MB
  that find similar notes on the device. The line follows the AI (none, on,
  off) and similar notes (on, off); similar notes come first. How something
  got off makes no difference ("whats the diff between 'comparing off' and
  'off in settings'?" None). × lasts as long as the pair of facts. Replaces
  the three states of earlier that day, and "similar notes off counts as AI
  switched off".
- **One offer at a sitting** (§5.2): after similar notes are switched on
  without an AI, Set up waits until a note is opened again.
- **The 30 MB are never called a model** (§5.2, §5.5).
- **Short texts for the two switches** (§4.1, §5.2): "Off. The list shows
  links and your own marks. 30 MB, once.' this is bad. also make clear the
  distinction between the 2 options without overexplaining". Find similar
  notes runs on the device, Spot where notes agree or disagree uses the AI.
  Replaces "Find notes on a similar topic" and "Point out notes that agree or
  disagree"; a card still says Similar topic.
- **The line is there only when there is something to do** (§5.2): not while
  Delu works, not for what it found. Results show on the card, in the
  count and in the Graph; switching off lives only in Settings (§4.1).
- **Everything on by default** once a provider is set up and the person
  has said yes once (§6). Replaces "pair checks only after their own yes"
  and "two scopes" of 15 Dec. Off stays off.
- **The 30 MB is part of that yes** (§6.1); there mobile data waits for Wi-Fi.
  A press on a line that names the size fetches at once.
- **Set up opens Settings, Delu AI** (§5.3), with Back to note. Replaces the
  sheet with a second list of providers over the note.
- **Similar notes only spots likeness** (§4.1): "make clear it only spot
  similarities but can't make any judgement of their relationship, and that
  they should toggle the 'agree or disagree' option if they want that".
  Replaces the shorter row texts of earlier that day.
- **"Marked as agreeing" / "Marked as disagreeing"** with Undo.
- When, manual saves and battery are timing; their defaults stay.

No open questions.

## 13. Acceptance criteria

1. One Delu AI settings page (§4); the picture's control count is the
   real count (8 as drawn, phone included).
2. Banned synonyms (§2 right column) absent from user copy outside
   tests/comments/history.
3. §3 one thing per pair tested in both orders; a low-confidence answer is
   never a relation; no find changes a note file; none of §5.4's left
   column is on any surface; a linked note is one card and never "Similar
   topic" (§5.5); §6 nothing leaves
   before the yes, everything on after it, tested per path; §7
   migration sweep tested, offs preserved, nothing new sends without a press.
4. Panel and Graph share one filter pref and §5 status words; B
   indexing line signed as device work.
5. Costs re-measured with evals before prompt-touching slices ship.
6. Web build in Orca at 1440, 390, dark; idle spot check unchanged.
