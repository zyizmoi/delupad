# Delu AI, Connections and Graph as one thing

Status: proposal for owner approval, 15 Dec 2026, revised same day after
the mockup review. Design only, no app code. Not part of beta.3.
Mockup: [`design/mockup-ai-connections.html`](../../../design/mockup-ai-connections.html),
PNGs in `target/mock/ai2-*.png`, every frame rendered and viewed.

Owner, 15 Dec 2026: "combine connections, graphs, and delu ai together?
there are so many similar sounding options and also some of the graph
stuff uses ai right? streamline everything".

The first draft stapled the two old pages together and kept five names
for the same-thing work. This revision replaces the design (§2, §4, §5,
§12) and keeps what the review confirmed: the inventory (§1), the two
findings (§3, §6), the migration rules (§7), costs (§8) and research (§9).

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

Chosen: **Tensions** everywhere. It is the only candidate that works as
the countable noun the bar and filter need; on cards and lines the two
quoted passages carry the meaning, with the ≠ glyph. "Pulls against"
wins on card and line but fails the two counted places, and one word
must hold in all four. This also matches the landing panel's filter
row, so only the card kind row changes (Pulls against → Tension), and
the margin kind label becomes "Tension with an earlier note" shortened
on the card to "Tension" with the earlier quote under it.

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
source line ("found while reading" / "suggested by Delu"). Whether the
agree/disagree row also gates margin tensions is owner question Q4;
recommended: it does not (migration, §4.3).

## 4. Two real structures

Both answer, in order: your AI, what Delu does, when, the limit,
skipped folders, More. Both draw at 1440 and 390 (`a1440`, `b1440`,
`a390`, `b390` PNGs). The Connections and graph settings page closes in
both; its groups' destinations are §4.3.

### 4.1 A · Three things Delu can do (recommended)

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
     one backs the other up, it says so." Default off.
   - *Find similar notes* (This device): "Notes about the same thing,
     and questions you asked twice. Found on this device."
     Similar and Same question are one thing to a person; their
     separate switches move to More as single features.
3. **When**: After each paragraph / Every 5 minutes / Only when I ask.
   One choice for both kinds of AI work. Line under it: "One choice for
   questions and for agreeing or disagreeing notes. Check me always
   works."
4. **Daily limit**: today's use as a bar ("$0.21 of $1.00 today ·
   resets at midnight", sample) plus the stepper. No cache-hit figure;
   nobody can judge it.
5. **Folders Delu skips**: one chip list (Journal today) + Add folder.
6. **More** (closed): single features (Similar, Same question apart;
   Also check on manual saves; kinds incl. Tension; battery), what
   leaves this device, Forget consent.

Visible controls as drawn: Change (1), three switches (3), When (1),
daily stepper (1), Add folder (1), More (1) = 8. Folder remove × on a
chip is part of the folders control. Nothing else is visible; the
number is the picture's, counted, not a claim.

### 4.2 B · One choice: how much Delu does

Three large picture cards: *Only on this device* ("Similar notes,
found here. Nothing is sent."), *When I ask* ("Questions, and notes
that agree or disagree, after you press Check me."), *As I write*
("The same, on its own while you write."). Under it only: Your AI
line, Daily limit bar, Folders Delu skips, More (single features can
be turned off there: the three rows' switches, kinds, on-save).

### 4.3 Recommendation: A, because B cannot carry old choices without sending more or less

Mapping every old combination (provider connected assumed; cadence C,
agree/disagree pair checks R = `ai_relations`, Similar on/off S):

| Old combination | A maps to | B maps to |
|---|---|---|
| C=Paragraph, R off (the common default) | Questions on, When=Paragraph, agree row off. Identical sends. | As I write would turn pair checks on (more sends: forbidden). When I ask would make questions manual (different). No level preserves it. |
| C=Paragraph, R on | Identical. | As I write ✓ |
| C=Every 5 minutes, R on | Identical. | As I write raises frequency (more sends) or When I ask lowers it. Neither preserves. |
| C=Every 5 minutes, R off | Identical. | Same fork as row 1. |
| C=Only when I ask, R on | Pair checks become manual-only (§4.4 When rule); questions identical | When I ask ✓ (same rule) |
| C=Only when I ask, R off | Identical | When I ask ✓ |
| Any C, Similar off (`meaning_search` off) | Similar row off; download not started | Only-on-this-device level would need Similar on; level independent single feature in More carries it off. Workable, but the level name then lies. |
| `on_save_check` on | Preserved in More, unchanged | Preserved in More; at When I ask it is a third trigger the level copy does not mention |

A is a pure rearrangement plus grouping: every pref keeps its value
and meaning (§7), new row switches are views over existing prefs
(Questions row = new `questions_enabled` default true, preserving
cadence underneath; turning it off stops automatic questions and
Check me answers "Delu is off" in the bar; Similar row = §4.1 rule in
§7). B needs either a lossy default or a one-time choice prompt for
the most common old combination. Choose B only if the owner prefers
one dial and accepts that prompt.

### 4.4 Every old setting: keep, merge, move, remove (both structures unless noted)

| Old setting | Verdict | Reason |
|---|---|---|
| Provider/key/model/sign-in | Keep, behind Your AI line (A) / Change (B) | §0. Once connected, one line says provider · model · Works. |
| When it reads | Keep as When, governing both AI kinds in A and B | Today pair checks run on their own hourly gate, independent of cadence. New rule: automatic pair checks run inside When (Paragraph: pairs touching the settled note; Every 5 minutes: pairs in scope each window; Only when I ask: pair checks only from Check the whole library). The internal 6/hour safety throttle still applies. Sends never increase: the only old combination that changes is cadence=Only when I ask with the agree row on, whose pair checks become manual (fewer sends). |
| Also check on manual saves | Move to More | A single feature; page shows three things only. |
| Daily limit stepper + line | Keep, promoted; line becomes the bar, cache figure deleted | One limit for all provider spend. |
| Five kinds | Keep in More; Contradiction renamed Tension | Per-kind taste is real. |
| At most notes per read | Remove setting, fixed 3 | Unjudgeable number (§0 rules; not re-asked). |
| On battery switch; Never mid-sentence | Keep in More (switch; fact line) | Power gate; a rule, not a control. |
| Earlier-note search row (More) + master (other page) | Merge into Similar row; individual Similar/Same question switches to More | One home (§1 fault). |
| How many similar per note | Remove, fixed 5 | Unjudgeable (§0). |
| Folders left out | Keep as Folders Delu skips; scope is Q3 | Today: similar only. |
| Suggest how notes relate | Becomes agree/disagree row (A) / part of level (B) | Off default kept; consent §6. |
| Pairs compared per hour | Remove setting | Daily limit replaces it; internal 6/hour safety throttle invisible. |
| Check the whole library | Move to Graph, by the Suggested count, estimate first | Acts on Graph pairs; no bulk send button in Settings. |
| Count in top bar · First lines · Ideas · Tidy on battery | Move to Graph menu | They describe the Graph, not Delu. Same prefs. |
| Rebuild the graph | Move to General › Troubleshooting | Repair action, not a preference. |
| Legend, state lines, footer facts | Delete from Settings | Pictures on rows and in the Graph say it (DESIGN §1). |

### 4.5 States as pages (structure A)

`s-none`: provider list shown (nothing connected), Questions and
agree rows held with "Connect your AI above", Similar row live.
`s-nodl`: Similar row's picture becomes the Download button (30 MB,
once); everything else normal. `s-stopped`: notice strip ("Stopped.
Daily limit reached. Delu reads again tomorrow. Check me still
works." + Raise the limit), full bar, When held. `s-off`: all three
rows off, bar empty, copy says Delu sends nothing and links still
work. Dark: `a1440-dark`, labelled dark.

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

## 6. Consent: one sheet, two scopes (kept finding)

Scopes: **Questions** (reads incl. Check me, manual saves, earlier
passages ≤800 chars for the Tension kind) and **Agree or disagree**
(two passages ≤600 chars per pair). Turning the agree row on without
that scope opens the sheet variant naming pair passages; Not now
leaves the row off. Declining one scope never blocks the other.
Forget consent clears both. The agree row stays off until a person
turns it on, consent or not. Sheet rows (final): Questions: "The
paragraphs Delu reads, with the note's title. For tensions: up to five
passages from earlier notes, 800 characters each." Agree: "Pairs of
passages from your notes, 600 characters each, to point out notes that
agree or disagree. Nothing is added until you confirm."

## 7. Moving over (kept, extended for A/B row switches)

Old files keep loading (`#[serde(default)]`); unknown fields ignored by
old builds; `.delu/` relation decisions and frontmatter formats
unchanged, so synced libraries are unaffected.

| Old | A | B |
|---|---|---|
| `cadence`, `on_save_check`, kinds, battery, `daily_cap_cents` | unchanged prefs; When reads cadence; on-save/kinds/battery in More | unchanged prefs under More; level derives triggers per §4.3 table (lossy cases listed there) |
| (none) Questions row | new `questions_enabled`, migration: true for every existing save (today's automatic questions exist iff kinds/cadence allow; the row off is a new stronger off, chosen only by the person) | derived from level (As I write / When I ask) |
| `ai_relations` | agree row switch, value kept. If on, agree consent scope starts ungranted: first automatic pair check pauses at Waiting and asks once (§6) | level must include it; Para+off is unmapped (§4.3) |
| `meaning_search`, `similar`, `same_question` | Similar row on iff `meaning_search && (similar \|\| same_question)`; individual values preserved in More. Row turned on with meaning off starts the tap-gated download. Row turned off writes `meaning_search=false` (same as today) | Similar carried as More single feature, level-independent |
| `per_note`, `checks_per_hour`, `max_notes` | dropped, fixed 5 / internal 6-hour / 3 | same |
| `ignore_folders` | Folders Delu skips chips, value kept (scope per Q3) | same |
| `show_count`, `excerpts`, `idea_nodes`, `layout_on_battery` | Graph menu, same prefs | same |
| `consent_once` true | Questions scope granted; agree scope not granted, even though old sheet text named pair passages: pairs only flowed with the separate switch on | same |
| `consent_declined` | both scopes declined | same |

Nothing turns on silently under A: every send that existed before
exists after with the same pref; the only new capability is the
Questions row's stronger off.

## 8. Cost before and after (kept)

Measured light-tier read median $0.00028, p95 $0.00052 (Constitution
Article 3); pair call about $0.0004 to $0.0008 (5 pairs, ≤600 chars
each side, cached rules). Per 10 minutes of writing at After each
paragraph: at most 6 reads by the 90 s spacing, realistically 2 to 4,
about $0.0006 to $0.004; pair checks if on, about 1 pair per 10 min
under the internal throttle, about $0.0001; Similar, 0 tokens. A
changes none of this (same triggers, same throttle invisible). B caps
the same spend by level but changes triggers per §4.3. Per 150-note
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

## 10. Build slices

Each: clippy + scoped tests + Orca browser at 1440/390/dark, pictures
checked against §4/§5 frames.

1. Words (§2) in margin kind, panel card, palette, bar; §5 status
   convergence on the landing panel. Guard: banned synonyms absent
   from user copy.
2. Structure A page (or B if owner picks it): Your AI line + Change,
   three rows or levels, When, daily bar, folders, More contents;
   Connections settings page removal; Graph menu; Rebuild move.
   Migration tests per §7 table.
3. Consent scopes (§6) + agree-row gate + library-pass gate.
4. Pair-key dedupe (§3) + shared queue ordering.
5. Shared filter pref between panel and Graph (§5).

## 11. Hallmark component check (run on the drawn components)

Tokens: DESIGN.md wins; every colour below is a token, no raw values.
One line per component per state that applies; "n/a" where it does not.

**Feature row (picture, title, sentence, switch, sign).**
Default: flat row, hairline under, picture tile well fill. Hover:
paper-3 at 60% on the row, 90 ms. Focus: 2 px --focus ring on the
switch at once. Active: switch thumb moves 160 ms, no row shift.
Disabled/held: ink-4 text, held reason in the sentence, switch at 45%.
Loading: not applicable (static row; download state replaces the
picture, §4.5). Error: failed download puts Try again in the picture.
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
fill is full and the Stopped notice appears (§4.5).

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

**Level card (B only).** Default: raised border rule-2. Selected: ink
border + note shadow + filled radio. Hover: paper-3 at 60% on picture.
Focus: ring outside card. Active: 1 px press. Disabled: n/a. Loading/
error: n/a (states page-level). Success: selected card is the only
ringed card; exactly one selection always.

Contrast: ink on paper 16.5:1, ink-3 5.7:1 (design-notes §3). Plum
only as line, glyph and label. Serif only for the writer's words.
Nothing animates at rest; hover 90 ms only.

## 12. Questions for the owner (answerable from the pictures)

1. **A or B?** A: three switches with pictures (`a1440`). B: one dial
   with three picture cards (`b1440`). Recommendation: A. Reason: B
   cannot map the commonest old combination (tracking on, pair checks
   off) without sending more or less (§4.3 table). B wins only if one
   dial matters more than preserving choices.
2. **Words.** Tensions, or Pulls against, in bar, filter, card and
   line (`words` frame)? And Agrees, or Backs up? Recommendation:
   Tensions and Agrees (marked chosen in the frame). Reason: only
   Tensions is a countable noun for bar and filter; Agrees needs no
   parsing and the arrow keeps direction.
3. **Folders Delu skips: what scope?** Today Journal is left out of
   similar notes only. Options: (a) similar notes and pair candidates
   skip the folder, but a note opened there is still read and its
   passages can still be sent for a Tension (recommended: matches
   "skips" as "does not go looking there"); (b) today only, similar
   notes; (c) Delu never reads notes in the folder at all.
4. **Agree row scope.** Recommendation: the row governs pair
   comparisons only; margin Tensions from reading stay with the
   Questions row and their kind switch in More. Alternative: the row
   governs both, which at migration would turn pair checks on for
   everyone with the Tension kind on (the default) unless pair checks
   keep a separate hidden flag.
5. **Suggested word.** Keep the small grey "Suggested" on unconfirmed
   cards (landing panel does; recommended), or dashed line only with
   no word?

## 13. Acceptance criteria

1. One Delu AI settings page in the chosen structure; the picture's
   control count is the real count (A: 8 as drawn).
2. Banned synonyms (§2 right column) absent from user copy outside
   tests/comments/history.
3. §3 dedupe both orders tested; §6 consent per scope tested; §7
   migration sweep tested, explicit offs preserved, nothing new sends.
4. Panel and Graph share one filter pref and §5 status words; B
   indexing line signed as device work.
5. Costs re-measured with evals before prompt-touching slices ship.
6. Web build in Orca at 1440, 390, dark; idle spot check unchanged.
