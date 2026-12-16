# Delu AI, Connections and Graph as one thing

Status: approved by the owner 15 Dec 2026 (structure A, words, folder
scope, agree-row scope, When default). Design only, no app code.
Building starts after beta.3 and a separate OK. Not part of beta.3.
Mockup: [`design/mockup-ai-connections.html`](../../../design/mockup-ai-connections.html),
PNGs in `target/mock/ai3-*.png`, every frame rendered and viewed.
Saying it yourself (§5.1) is wanted by the owner, 16 Dec; its design is
waiting for the owner's choice.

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
| Consent, caps, per-model privacy notes stay | delu-ai-settings §0.3 | Kept in shape; consent scoped per kind of send (§6). |
| "Find notes about the same thing": master defaults on for new saves, 30 MB downloads only on a tap, never bundled | connections-settings §3 Option A, §9 | Kept as the Similar row's device work (§4). |
| Suggest directions stay off until a person turns them on; candidates are already-similar pairs; Confirm writes one frontmatter key, undoable, never Delu's words | idea-visualisation §8.4, §11 | Kept. The agree/disagree row is that switch (§4). |
| Linking vocabulary ("Link to a note", "Linked here", `@` or `[[`) | linking-discoverable | Kept. |
| Getting started screen 4 (Graph + similar switch), screen 5 Add AI saves a credential only | getting-started §1, §5.4, §5.5 | Kept; screen 4's switch writes the Similar row's device switch. |
| One daily dollar cap shared by reads and pair checks; automatic runs 12/hour spaced 90 s | BRIEF §5.2, §10 | Kept. The visible pairs-per-hour cap goes (§4.3). |
| AI never writes the user's text | Constitution Article 5 | Kept. |
| Nothing leaves the device unless turned on | Constitution Article 6 | Kept. The download waits for its tap; §7 maps every old combination without sending more. |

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

Decided 15 Dec: **Tensions** everywhere, **Agrees with this note** for a
supporting relation, **Suggested** only as the small state word on an
unconfirmed card. Same words in the top bar, filters, cards, the
Graph, Settings and Getting started. (Reason recorded: Tensions is the
only candidate that works as the countable noun the bar and filter
need; "1 disagrees" and "1 pulls against" fail there.)

| Idea | The word | Replaces |
|---|---|---|
| Provider persona / connection | Your AI; Delu in sentences | "your model", provider unnamed in feature copy |
| Ask for a read now | Check me | (kept) |
| Margin questions | (kind labels kept, except below) | "reader", "automatic runs" in user copy |
| Disagreeing passages | Tensions (bar: "1 tension"; card: "≠ Tension"; line legend: tension) | Pulls against, Contradicts an earlier note, tension checks |
| Supporting passages | Agrees (card: "→ Agrees with this note"; arrow shows direction; filter: Agrees) | Backs up (arrow keeps the supports: direction that Confirm writes) |
| Developing a note | Expands on | (kept; no plainer word exists) |
| Unconfirmed state | Suggested, small grey word on the card only, with dashed line | Proposed as a group, filter or view name. Suggested is a state, not a kind |
| Similar meaning incl. asked-twice | Similar notes (row); Same question only as the "?" line's legend word | Find notes about the same thing, earlier-note search, search model, Near this paragraph as a feature name (group heading may stay) |
| Agree/disagree pair work | Point out notes that agree or disagree (row) | Suggest how notes relate, relation checks, pairs compared |
| Device work sign | This device | On this device · no network as a group banner over contradictory copy |
| Provider work sign | Your AI | To api.openai.com per row (host named once, on the Your AI line) |
| Skipped folders | Folders Delu skips | Folders left out |
| When work runs | When (After each paragraph / Every 5 minutes / Only when I ask) | cadence in user copy |

Rule that fixes the first draft's contradiction: a sign never sits over
text that sends. The Similar row's sentence says only device facts
("Found on this device"); the one downstream fact, that matched
passages can ride along on a read, lives once in More's privacy block
and on the Tension kind's sub-line there, where the send belongs.

## 3. Two contradiction paths, stated exactly (kept finding)

| | While reading (margin) | Pair check (Graph) |
|---|---|---|
| Trigger | A read of the open note (When, or Check me) | Checker over candidate pairs; or Check the whole library |
| Candidates | Up to 5 earlier blocks for paragraphs under review: by meaning when Similar is ready, by keywords otherwise (`session.rs::related`, MAX_EARLIER 5, 800 chars) | Only Similar/Same-question pairs, not skipped folders, not already related or decided (`checks.rs::candidates` :254) |
| Sent | Note plus earlier blocks, one read | Two passages ≤600 chars per pair, 5 per call |
| Output | Margin note + plum Tension edge at once | Suggested card (dashed); plum Tension after Confirm writes `pulls_against:` |
| Needs | Your AI, Questions consent, Tension kind on | Your AI, agree/disagree consent, row on, Similar ready |

Same pair twice: yes, when a pair check proposes first and a later read
finds the same passages; margin note and Suggested card then coexist,
and confirming both writes the same key twice. The other order is
already safe (candidates skip related pairs). Build rule: one tension
per passage-pair hash (`Checked::key`); a margin tension withdraws the
Suggested card for the same pair. The person sees one Tension with one
source line ("found while reading" / "suggested by Delu"). Decided
15 Dec: the "Point out notes that agree or disagree" row covers both
paths. Row off means neither margin tensions nor pair checks happen.
Migration (§7): anyone with the Tension kind on today keeps margin
tensions (row starts on); pair checks start only after a yes, because
they additionally need the compare switch (today's `ai_relations`,
value kept) and the agree/disagree consent scope (§6).

## 4. The approved page: three things Delu can do

Answers, in order: your AI, what Delu does, when, the limit, skipped
folders, More. Drawn at 1440 and 390 (`a1440`, `a390`, dark
`a1440-dark`). The Connections and graph settings page closes; the
full move table is §10.2.

Structure B (one dial: Only on this device / When I ask / As I write)
lost for one reason: it cannot map the commonest old combination,
questions on after each paragraph with pair checks off, without
sending more (pair checks on at As I write) or less (questions manual
at When I ask). A preserves every old combination (§7).

### 4.1 The page

1. **Your AI**: one line once connected ("OpenAI · GPT 6.1 mini ·
   ✓ Works" + Change). The provider list (ChatGPT, OpenAI, Anthropic,
   OpenCode Zen, OpenCode Go, key sign-in field, model where a choice
   exists) shows only when nothing is connected or after Change.
2. **What Delu does**: exactly three rows. Each has a small picture of
   its result, a title, at most one plain sentence, a switch, and a
   sign (Your AI / This device):
   - *Ask questions about my writing* (Your AI): "Delu underlines and
     asks about the paragraph you just wrote. It never writes."
   - *Point out notes that agree or disagree* (Your AI): "When two of
     your notes say opposite things, Delu puts them side by side. When
     one agrees with the other, it says so." Covers tensions found
     while reading and pair checks (§3). Off means neither. Pair
     checks additionally need the More compare switch and consent
     (§6, §7); margin tensions need the Tension kind in More.
   - *Find similar notes* (This device): "Notes about the same thing,
     and questions you asked twice. Found on this device."
     Similar and Same question are one thing to a person; their
     separate switches move to More as single features.
3. **When**: After each paragraph / Every 5 minutes / Only when I ask.
   Default stays After each paragraph, as today. One choice for both
   kinds of AI work: automatic pair checks run inside When (today
   they run on their own hourly gate), so at Only when I ask pair checks run
   only from Check the whole library in the Graph (fewer sends for
   that one old combination, never more). Line under it: "One choice
   for questions and for agreeing or disagreeing notes. Check me
   always works."
4. **Daily limit**: today's use as a bar ("$0.21 of $1.00 today ·
   resets at midnight", sample) plus the stepper. No cache-hit figure.
5. **Folders Delu skips**: one chip list (Journal from the start) +
   Add folder. Semantics (§4.2).
6. **More** (closed): single features (Similar, Same question apart;
   compare similar notes switch; Also check on manual saves; kinds
   incl. Tension; battery), what leaves this device, Forget consent.

Visible controls as drawn: Change (1), three switches (3), When (1),
daily stepper (1), Add folder (1), More (1) = 8. The phone frame
shows the same controls incl. the limit stepper and folders.

### 4.2 Folders Delu skips: what it means, and the Journal notice

Decided 15 Dec. Delu never reads or sends a note in a skipped folder
by itself:

- no automatic reads while typing in such a note (Check me pressed
  inside it still works for that note, by hand);
- no similar-notes lines for or from it (links still join, as today);
- no pair checks involving it;
- no quotes from it sent in a check of another note (earlier-passage
  retrieval excludes skipped folders; keyword fallback too).

Today `ignore_folders` (default Journal) covers only similar notes,
so readers in Journal notes currently get automatic questions and
their passages can be sent for tensions. Migration consequence: on
first run after the update, a person with Journal notes (or any
skipped folder with notes) and questions on sees one line in the app,
once: "Delu now skips Journal completely, as you set. It will not read
those notes on its own. [Keep the skip] [Let Delu read Journal]".
Let Delu read Journal removes the Journal chip (the way back); Keep
dismisses. Remembered in a new pref (`skip_notice_seen`); never shown
twice, never blocks writing. Nobody's provider, consent or cadence
changes with it.

### 4.3 States as pages

All frames show the whole page (all three rows, When, limit, folders):
`s-none` (provider list open, AI rows and When held with "Connect
your AI above", limit held, Similar live), `s-nodl` (Download button
in the Similar picture, everything else live), `s-stopped` (notice,
full bar, When held), `s-off` (all rows off). Dark labelled dark.

## 5. In the app: the landing panel, one filter row, one status

Anatomy is the landing branch's (gallery `connections.html`), kept:
panel header "Connections" + count + graph/close buttons; one filter
row All / Tensions / Related / Links with counts, selected on paper-3;
groups with right counts; the tension card (raised, ≠ kind row, serif
passages, ask line, Confirm / Not related / Open); Near this paragraph
cards; Links rows; footer dot + status, action button when stopped.
The Graph view uses the same filter row (same pref object, counts in
both) and the same words; its side panel is this panel. Changes from
landing, words only:

- Card kind row: "Pulls against" → "Tension"; em state stays
  "Suggested" (state, not kind, §2).
- Bar chip: "12 connections · 1 tension" (already the landing form).
- Palette: "Proposed relations" → "Suggested relations" is wrong per
  §2 rule; palette command becomes "Tensions in Graph" and Suggested
  items are reached by the Tensions filter with the Suggested word on
  cards. Graph top-bar count button reads "Suggested 1" as a state
  count, not a view name.
- One status vocabulary, bar + footer: waiting / reading / nothing
  new / stopped / up to date. Landing footer "Looking for tensions…"
  becomes "Reading · looking for tensions" drawn as "Reading"; "Plan
  limit used up until 22 Dec" becomes "Stopped · plan limit used up
  until 22 Dec" + Change model. B indexing keeps its own device line
  ("Reading notes for meaning · n of N") because it is not the
  provider reading. No surface invents verbs.

### 5.1 Say it yourself: Agrees or Disagrees

Status: wanted by the owner (16 Dec 2026), **direction A below is
waiting for the owner's choice**. Buttons in the Connections list only;
the line under the text after an `@` pick is dropped. Built after
beta.3 with the rest of this spec (slice 6).
Mockup: [`design/mockup-agree-yourself.html`](../../../design/mockup-agree-yourself.html)
(clickable, directions A and B, every state). B, a small menu on every
card with the reminder always last in the list, is kept there for
comparison; it costs two presses and hides the choice behind a word
that looks like a label.

Today a person can only write `supports:` or `pulls_against:` by hand.
This adds no AI, no key, no consent and no cost.

**The choice.** One card at a time shows it: the card under the pointer,
with keyboard focus, or last tapped; the first card when the list opens.
Its last line changes from the relation ("Similar", "You link to it",
with the Graph's line as sample) to a sentence: "This note
[Agrees | Disagrees] with it", and Open at the right. Both lines have
the same height, so no card moves. "This note" is the open note, "it"
the note on the card. The other cards only say how they are related.

| Step | What happens |
|---|---|
| Press Agrees | `supports:` gets `[[Card note]]` in the open note; the Graph line becomes the confirmed one (§11 of DESIGN.md, arrow towards the card note) |
| Press Disagrees | `pulls_against:` gets it; double plum line with "≠"; the Tensions count rises |
| Press the other word | One edit: the link leaves one key and enters the other |
| Press the chosen word again | The link leaves the key; back to Similar or Link |
| Undo (8 s, ⌘Z) | The last step only, through the Confirm toast: "Added `supports` to this note's properties · Undo" |
| Not choosing | Nothing is written |

- At rest a marked card reads "→ This note agrees with it" or
  "This note disagrees with it" (plum, double line). A card whose own
  note says it about this one reads "It agrees with this note" or
  "It disagrees with this note"; its choice still writes only to the
  open note. Suggested cards use the same sentences, so the direction is
  never left to a label. The group, filter and bar word stays Tensions (§2).
- A marked card keeps its place until the list is next opened; then
  disagreeing notes stand under Tensions. Filter counts change at once.
- Motion: the new line is drawn in 240 ms, the old one fades in 120 ms,
  the "≠" tile lands with `--spring-pop`. Off and reduced motion: at once.
- Keyboard: ↑ ↓ between cards, Tab to the choice, ← → between the words,
  Enter or Space presses. Focus stays on the word after pressing.
- Phone: a tap on a card shows the choice, targets are 48 high. The
  last line is 48 plus padding on every card, so a tap moves nothing.
  "with it" is dropped only below a 358 wide list.
- A note that cannot be changed shows both words disabled. A failed
  write changes nothing and says so, with Try again.

**Whose word.** Solid is the person's, dashed with Suggested (grey
line in the Graph) is Delu's and waits. Confirm makes it the person's,
so it then looks the same. Confirm, Not related and Open stay as they
are; after Not related the card is an ordinary one with the choice.

**The person's word stands.** Marking a pair withdraws an open
suggestion for it, and `checks.rs::candidates` skips the pair from then
on, as it skips related and decided pairs today. Taking the mark back
does not make Delu ask about that pair again. A contradiction found
while reading does not add a second record for a marked pair (§3).

**The reminder.** One line at the foot of the list, above the status:

| State | Line | Button |
|---|---|---|
| No AI, from 0.3.0 | Delu can spot these for you, with your own API key or a local model. | Set up |
| No AI, builds without local models | Delu can spot these for you, with your own API key. | Set up |
| AI connected, comparing off | Delu can spot these for you. Comparing notes is switched off. | Show switch |
| Comparing on | none | |

- It comes when a person has marked their second pair: the first may be
  a try, the second shows they want this, and the saving is plain then.
  Changing one's mind about the same pair does not count. Ignored, it
  goes when the list closes and comes back once, at the tenth pair.
- The cross puts it away for good, in every state. It stays away if AI
  is later disconnected. It is never on a card and never covers one.
- The button opens Settings › Delu AI, at the provider list or at the
  "Point out notes that agree or disagree" row. Nothing is sent and
  nothing is switched on by pressing it; consent is §6, unchanged.
- "Comparing off" means the row or the More compare switch is off (§4.1);
  the button leads to whichever is off.
- Stored: `agree_hint` { pairs marked (stops at 10), put away }. It is a
  count, no note names.

## 6. Consent: one sheet, two scopes (kept finding)

Scopes: **Questions** (reads incl. Check me, manual saves, earlier
passages ≤800 chars for the Tension kind) and **Agree or disagree**
(two passages ≤600 chars per pair). Turning the compare switch (More)
on without that scope opens the sheet variant naming pair passages;
Not now leaves the switch off. Declining one scope never blocks the
other. Forget consent clears both. The compare switch stays off
until a person turns it on, consent or not; the agree row itself
needs no consent (margin tensions ride on Questions, as today).
Sheet rows (final): Questions: "The
paragraphs Delu reads, with the note's title. For tensions: up to five
passages from earlier notes, 800 characters each." Agree: "Pairs of
passages from your notes, 600 characters each, to point out notes that
agree or disagree. Nothing is added until you confirm."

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
- Agree row vs today: new `tensions_row`, migration = Tension kind on
  today (default on, so margin tensions continue exactly as today).
  Row off mutes margin tensions and pair checks; row on restores both
  subject to their own gates (Tension kind in More; compare switch
  below). Pair checks start only after a yes: `ai_relations` becomes
  the More compare switch, value kept, and its agree/disagree consent
  scope starts ungranted even if the switch was on (first automatic
  pair check pauses at Waiting and asks once, §6).
- Similar row on iff `meaning_search && (similar || same_question)`;
  individual values preserved in More. Row on with meaning off starts
  the tap-gated download. Row off writes `meaning_search=false`.
- `ignore_folders` value kept; semantics widen per §4.2, with the
  one-time Journal notice (`skip_notice_seen`, new).
- `consent_once` true grants Questions only; `consent_declined`
  declines both scopes.

Nothing turns on silently: every send that existed before exists
after under the same gates, except pair checks at Only when I ask,
which become manual (§4.1), and skipped-folder notes, which stop
automatic reads (§4.2, told in the app).

## 8. Cost before and after (kept)

Measured light-tier read median $0.00028, p95 $0.00052 (Constitution
Article 3); pair call about $0.0004 to $0.0008 (5 pairs, ≤600 chars
each side, cached rules). Per 10 minutes of writing at After each
paragraph: at most 6 reads by the 90 s spacing, realistically 2 to 4,
about $0.0006 to $0.004; pair checks if on, about 1 pair per 10 min
under the internal throttle, about $0.0001; Similar, 0 tokens. The
move changes none of this (same triggers, same throttle invisible;
pair checks follow When per §4.1). Per 150-note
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
   writes the Similar row's pref.
3. **Consent scopes and folder skip.** §6 two scopes + compare-switch
   gate + library-pass gate; §4.2 skip semantics in retrieval, reads,
   similar and pair candidates; Journal one-time notice. Tests:
   consent per-scope unit tests (decline one, grant other; forget
   clears both; migrated `consent_once` grants Questions only);
   skip tests (no automatic read in skipped folder, Check me works,
   no quotes from skipped in another note's check, notice once only).
4. **One tension per pair.** §3 pair-key dedupe across margin and
   Suggested; pair checks inside When; internal 6/hour throttle
   replaces the setting. Tests: delu-graph checks + delu-reader
   session (same pair both orders, one record; second Confirm no-op).
5. **Shared filters.** One filter pref object for panel list and
   Graph; status lines name hidden types in both. Tests: persistence
   across views; strip text tests.
6. **Say it yourself (§5.1; design waiting for the owner's choice).**
   Agrees/Disagrees on linked and similar cards, writing the same
   frontmatter keys, and the reminder line. Tests: write, switch, clear
   and undo round-trips; plain link unchanged when nothing is chosen; a
   marked pair is never a candidate again; the reminder at the second
   and tenth pair only, never after the cross, never with comparing on;
   the button sends nothing.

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
| Privacy block, What leaves, Forget consent (Delu AI) | More; sheet copy per §6 | unchanged scopes migrated per §7 |
| Consent sheet yes/no (first send) | same sheet, two scopes (§6) | `consent_once`→Questions; declined→both declined |
| State line Ready… (Graph page) | deleted; Graph strip in-app keeps counts | derived |
| Find notes about the same thing master + Download (Graph page) | **Find similar notes** row + picture download | unchanged (§7 rule) |
| Similar switch (Graph page) | More single feature | unchanged (`similar`) |
| Same question switch (Graph page) | More single feature | unchanged (`same_question`) |
| How many similar per note (Graph page) | removed, fixed 5 | dropped |
| Folders left out chips (Graph page) | **Folders Delu skips** | unchanged value (`ignore_folders`); wider semantics §4.2 |
| Legend preview (Graph page) | deleted (row pictures + Graph legend say it) | n/a |
| Suggest how notes relate (Graph page) | More compare switch | unchanged (`ai_relations`); consent per §6 |
| Pairs compared per hour (Graph page) | removed; internal throttle 6/hour | dropped |
| Check the whole library (Graph page) | Graph, beside Suggested count | action unchanged |
| Confirm fact paragraph (Graph page) | under compare switch in More, one line | n/a (rule) |
| Show connections count (Graph page) | Graph menu | unchanged (`show_count`) |
| First lines when zoomed in (Graph page) | Graph menu | unchanged (`excerpts`) |
| Ideas in the Graph (Graph page) | Graph menu | unchanged (`idea_nodes`) |
| Tidy the graph on battery (Graph page) | Graph menu | unchanged (`layout_on_battery`) |
| Rebuild the graph (Graph page) | General › Troubleshooting | action unchanged |
| Footer fact (Graph page) | device sign + More privacy block | n/a |
| (new) Questions row | — | `questions_enabled`, migration true |
| (new) Agree row master | — | `tensions_row`, migration = Tension kind on |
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

Contrast: ink on paper 16.5:1, ink-3 5.7:1 (design-notes §3). Plum
only as line, glyph and label. Serif only for the writer's words.
Nothing animates at rest; hover 90 ms only.

## 12. Decisions recorded, 15 Dec 2026

- Page: **A**, three things Delu can do (§4). B removed; one line on
  why it lost is in §4.
- Words: **Tensions**, **Agrees with this note**, **Suggested** as the
  small state word (§2), same in bar, filters, cards, Graph, Settings
  and Getting started.
- **Folders Delu skips**: Delu never reads or sends a skipped note by
  itself; Check me inside one still works; Journal included from the
  start; one-time in-app notice with a way off the list (§4.2).
- **Agree row covers both** margin tensions and pair checks; off means
  neither; pair checks only after a yes (§3, §7).
- **When default** stays After each paragraph; no setting changes by
  the move; nobody sends more than before (§4.1, §7).

Decided 16 Dec: manual Agrees / Disagrees only on the cards in the
list, not after `@`, with a reminder that Delu can do it with an API
key or a local model (§5.1, slice 6).

Still open, one question: direction A (recommended) or B for §5.1?

## 13. Acceptance criteria

1. One Delu AI settings page (§4); the picture's control count is the
   real count (8 as drawn, phone included).
2. Banned synonyms (§2 right column) absent from user copy outside
   tests/comments/history.
3. §3 dedupe both orders tested; §6 consent per scope tested; §7
   migration sweep tested, explicit offs preserved, nothing new sends.
4. Panel and Graph share one filter pref and §5 status words; B
   indexing line signed as device work.
5. Costs re-measured with evals before prompt-touching slices ship.
6. Web build in Orca at 1440, 390, dark; idle spot check unchanged.
