# Delu AI settings: the ways to connect

Status: spec for owner approval, 13 Dec 2026. No app code changes in
this step. Mockup:
[`design/mockup-delu-ai-settings.html`](../../../design/mockup-delu-ai-settings.html).
The Getting started flow gains a matching step the same day:
[`getting-started.md`](getting-started.md) §3 (screen 4 of 5).
Same-day owner update: one OpenCode option (decision 2 below).
Update, 14 Dec 2026 (owner): the one OpenCode option becomes two rows
— OpenCode Zen (pay as you go) and OpenCode Go (your Go plan) — and
Anthropic returns (§4.4). Both OpenCode rows take the same `oc_sk_…`
key type; the workspace's plan decides what it can use, and the
shared key check reports a refusal with an offer to switch rows.
The alpha built-in form moves to the Go row, with the load-time
migration in §4.3.

Owner decisions, 13 Dec 2026:

1. The Settings section that holds the reader's connection is renamed
   from "Delu" to **"Delu AI"** everywhere it appears as a section name
   (sidebar, headings, palette-adjacent labels, docs). The reader
   persona keeps the name Delu in sentences ("Delu asks questions",
   Check me); only the section name changes. See §7 for the exact
   surfaces and the deliberate exclusions.
2. The screen shows three ways to connect: ChatGPT sign-in, OpenAI
   with the user's own API key, and one **OpenCode** option with the
   user's own Console API key (`oc_sk_…`): Delupad reads the key's
   model list, so pay-as-you-go models appear, plus Go-plan models
   when the key's workspace has Go — used only for decision calls
   until OpenCode confirms note-critique use (same-day owner update;
   Raycast's single API Key field is the precedent,
   `provider-terms.md` §7). Users never need the words Zen or Go.
   In internal alpha builds only, OpenCode instead shows connected
   with the owner's built-in Go key (Muse Ember 1.1 Free at high
   effort over the Responses API) and no key field; beta and release
   builds never have the built-in form. The OpenCode model picker
   offers the free models alongside the paid ones, each with its
   real terms beside it (§4.3). Every other provider is hidden from
   the UI for now; its code stays, compiles and is tested. §5
   records the hidden list and how to bring each back.
3. The consent sheet, the spend caps, the per-model privacy notes
   (`docs/research/provider-terms.md` §8) and the key-in-keychain
   behaviour stay as they are. §2 inventories today's screen element
   by element and says where each cut element goes.

Update, 16 Dec 2026 (owner, beta.3): direction A is built, with the
owner's changes: the provider list is always open (no button opens or
closes it; a row's detail opens under the row), and the provider in
the sentence is plain bold text — no menu, no box, no arrow; only the
model has a menu. Copy is reduced: a line shows only what the page
does not already show. This update replaces §3's layout paragraph and
copy table and §4's state copy where they differ.
Mockup: [`design/mockup-delu-ai-settings.html`](../../../design/mockup-delu-ai-settings.html)
(beta.3 states at 1280/900/800/390, light and dark).

Behaviour: looking at a row never changes what is in use; **Use**
switches, with Undo in the toast ("Now using OpenAI"). Exactly one
provider is in use or none is; its row says "In use" with a tick and
its tile is dark. A key is saved for and checked with the provider on
screen: with nothing connected in use an accepted key or sign-in
comes into use; with something in use, "Connect and use" is the
deliberate choice and switches once the key is accepted; a refused
key changes nothing in use. One model is remembered per provider
(the single saved model moves to the provider in use at load). A
missing model is never replaced ("<name> · not found"). Removing
the key in use leaves nothing in use; Delu never picks another by
itself. "Nothing sent today", "What leaves this device" and the
limit follow the provider in use. The consent sheet and OpenCode
Go's terms step stay as they are. Pointing at the Delu mark in the
header says "Delu uses Anthropic with Claude Sonnet 5.5"; a message
that Delu has stopped names provider and model, on a phone too.
Meet Delu shares these rows, words and rules in its own layout.

| Where | Copy |
|---|---|
| Intro | Delu asks questions about your writing. It never writes for you. |
| Sentence | Delu uses **Anthropic** with [Claude Sonnet 5.5]. Local: **Ollama**, **LM Studio**, or **your own server** for another address. Nothing in use: heading "Delu isn't connected yet" |
| Line under the sentence, cloud fine | Only the link "What leaves this device" |
| Line, local fine | It sends the paragraphs it checks to Ollama, on this computer. |
| Line, key refused | Anthropic refused your key · [Replace key] |
| Line, server not running | Ollama isn't running · [Look again] |
| Line, model missing | No line; the model menu reads "qwen3:4b · not found", the mark is worried · [Look again] |
| Line, offline | You're offline |
| Row ChatGPT | Sign in with your ChatGPT plan; connected: Connected · GPT-6.1 Terra; right: Sign in / Use / In use |
| Row OpenAI, Anthropic | Your own API key; connected: Connected · <model>; right: Add key / Use / In use |
| Row OpenCode Zen | Your own key, pay as you go; connected as above |
| Row OpenCode Go | Your Go plan; connected as above |
| Row On this computer | Ollama or LM Studio; found: Ollama · qwen3:4b (nothing in use: Ollama is ready); right: Look again / Use / In use |
| Detail, no key | Field "Paste your OpenAI key", [Connect and use], key line "Lives in the macOS Keychain. It goes only to api.openai.com." (session only: "Kept for this session only, never in the keychain or your notes. Goes only to api.openai.com."; web: "Kept in this tab's memory, never in your notes. Goes only to api.openai.com.") |
| Detail, ChatGPT | [Sign in and use] only; while waiting the button says "Waiting for your browser…" |
| Detail, connected | Key hint, [Replace], [Remove]; no line |
| Detail, refused | OpenAI refused this key (at the field) |
| Detail, remove confirm | In use: "Remove your Anthropic key? Delu stops until you choose another provider." Not in use: "Remove your Anthropic key?" |
| Detail, local not found | Ollama or LM Studio isn't running · [Look again] · Use another address |
| After a switch | Sentence changes; toast "Now using OpenAI" with Undo; screen reader hears the whole sentence |
| Check section label + segments | When Delu checks · After each paragraph · Every 5 minutes · Only when I ask |
| Also check | Also check when I save |
| Day line | "4 checks today · $0.21 of $1.00"; local "7 checks today"; none "Nothing sent today"; limit reached: "Limit reached · Check me still works" |
| More: battery | On battery, check only when I ask |
| More: daily limit | Daily limit + stepper, no line under it |
| More: comments | At most 3 comments per check, one per paragraph |
| What leaves this device (cloud) | The note you are writing, and up to five short passages from earlier notes, go to Anthropic (api.anthropic.com). When you Argue back, your reply and Delu's note go too. Graph checks send passages from the two notes being compared. Your key goes only to Anthropic. <per-provider facts: who bills, training, log retention> Your own comments, highlights, search index and graph stay on this device. |
| What leaves this device (local) | The paragraphs Delu checks go to Ollama, on this computer. |

Verified against the code (16 Dec 2026): a critique run sends the
whole note, not only the paragraphs under review
(`crates/delu-reader/src/session.rs` snapshot), plus up to five
earlier passages of at most 800 characters, cloud only
(`crates/delu-reader/src/retrieve.rs`); Argue back sends the note's
title and body with the author's reply; Graph relation checks send
passages from the two notes compared. A custom local address is
loopback-only at use, so it is never called "on this computer"
unless it resolves there.

Design read: redesign-preserve. Existing Delupad tokens win
(`design/design-notes.md` §3, `DESIGN.md` §7 "Settings rows", §9
motion); this spec adds no new visual language. Mockup frames reuse
the board pattern of `design/mockup-getting-started.html`.

## 1. The decision in one page

Settings › **Delu AI** answers one question for a first-time user:
which account pays for the questions, and where do my words go? The
screen therefore shows three connect choices, the connection control
for the chosen one, when it reads, today's spend against the daily
cap, and one privacy line. Everything else sits behind one **More**
disclosure (today's "Advanced", renamed: "More" is the plainer word
and the one a first-time user expects).

| Row in Connect list | How the user connects | Where the words go | Builds |
|---|---|---|---|
| ChatGPT | "Continue with ChatGPT" sign-in (SIWC plan usage: Go, Plus, Pro, Business plans; Free signs in but has no plan usage) | OpenAI (`api.openai.com`), under the user's ChatGPT data-controls setting | Desktop and Android; hidden on web (§4.1) |
| OpenAI | The user's own API key, pasted or typed | OpenAI (`api.openai.com`), API terms: no training, abuse logs up to 30 days by default | Everywhere |
| OpenCode | The user's own Console API key (`oc_sk_…`), pasted or typed; Delupad reads the key's model list. In internal alpha builds it arrives connected with the build's own key instead (§4.3) | OpenCode (`opencode.ai`), then the model maker's terms per model | Everywhere the web build can call it (CORS checked in the dev slice, §4.3); the built-in form only in internal alpha builds |

Nothing is connected by default. With no row chosen, Delu makes no
reads and sends nothing (`Provider::NotConnected` is the stored
default; it simply stops being a row in the list — "no row
selected" is its screen shape).
Picking a row or connecting never sends a draft: the consent sheet still gates
the first send, once ever, as today (§6). The Getting started AI
step reuses these same three choices and the same controls.

## 2. Inventory: today's screen, element by element

Today: `apps/delu-pad/src/delu_settings.rs::Workspace::reader_page`
(heading, provider list, key field, model field, privacy line, when
it reads, daily line, one Advanced disclosure), the settings chrome
in `settings.rs` (`Page::Reader`, `title_en`, `NAV`) and
`delu_settings.rs::settings_nav` / `settings_bar` /
`phone_settings_list`, the consent sheet in `delu_consent.rs`, and
the palette mirrors in `delu_palette.rs`. The page already runs in
two tiers (ux-simplify slice 10, `DESIGN.md` §7). This spec shrinks
tier 1 to what connecting needs and renames the disclosure.

| Element today | New home | Why |
|---|---|---|
| Section name "Delu" (sidebar row, crumb, phone list, page heading) | "Delu AI" in all four places (§7) | Owner decision 1; "Delu" alone does not say it is the AI connection |
| Lead line "Reads your draft, writes only in the margin, never in your text." | "Delu asks questions about your writing. It never writes for you." (67 chars; the owner stretched the `DESIGN.md` §7 64-character intro limit for this line, 13 Dec 2026) | Says the one promise a first-time user needs before any provider name |
| Provider list: 11 rows (Anthropic, OpenAI, ChatGPT subscription, Google, OpenRouter, OpenCode Go, OpenCode, Vercel AI Gateway, Ollama, LM Studio) plus five "via dev proxy" rows in dev-proxy builds | Connect list: ChatGPT, OpenAI, OpenCode (one row; in alpha builds it shows connected with the built-in key). No selection means no provider connected (Delu makes no reads). Dev rows unchanged, still dev-gated (§5) | Owner decision 2; a first-time user chooses between three things they may already pay for |
| Row state copy (`provider_tile_copy`: "No key yet", "Saved key", "Key refused", "Connected · <model>", "Sign in with your ChatGPT plan") | New per-state copy per provider (§4 tables); the fixed-vocabulary rules survive (facts, never moods; a sign-in never reads "No key yet") | ChatGPT rows must read as sign-in and plan states, not key states |
| Key field for API-key providers: masked saved key, Paste button, Test key, Remove with confirm, built-in label instead of a field | Stays for OpenAI and OpenCode, same shape (OpenCode's placeholder shows the `oc_sk_` shape). In alpha builds OpenCode keeps the built-in label and never shows a field (§4.3) | Connecting is the screen's one job; OpenAI and OpenCode differ in label, host, model list and privacy note |
| OpenCode Go terms box ("I have read the terms" gate before pasting) | Split by form (§4.3): user-key OpenCode carries a "Decision calls only" tag on Go-plan models instead of a gate; the alpha built-in form keeps the terms box before first use | Go chat for note critique is still unclear-permitted for reads; the built-in alpha key is the owner's own |
| ChatGPT sign-in block: button, "Waiting for the browser…", "Signed in as …", inline error, Sign out | Kept and completed to the SIWC conditions (§4.1): first-use confirmation, "Using ChatGPT plan" indicator, Manage usage link, Free identity-only state, limit state | Signing in already works (`delu-native` PKCE flow); what is missing is product behaviour, per `provider-terms.md` §11 |
| Model field with popover menu (every provider, even one-model ones) | A static line when the provider lists one model (ChatGPT, OpenAI today). A picker only where a choice exists: OpenCode, whose picker carries the paid models, the free models with their terms, and the Not available state (§4.3) | A one-item menu is a control that says nothing; OpenCode's picker carries privacy and entitlement choices, so it stays |
| "Earlier-note search" row attached under the model field (desktop; the embeddings switch from `delu_sync/ui.rs`) | More | It downloads a 30 MB model and feeds the Contradiction kind; both facts live in More already. It is a Sync feature sitting on the reader page, not part of connecting |
| One privacy line under the provider list (held / sends paragraphs and passages / nothing leaves) | Stays in tier 1, same three states | The held state must be visible before any send can happen |
| Per-provider privacy text | Short note in tier 1 under the connection control (§4 copy); full text in the privacy block in More | `provider-terms.md` §8.4/§14 facts are needed at the moment of connecting, in two sentences; the long form stays one tap away |
| "When it reads" cadence (After each paragraph / Every 5 minutes / Only when I ask, with consequence line and held branch) | Stays in tier 1, unchanged | It is the spend and privacy throttle, the SIWC background-reads consent surface (§4.1), and the palette mirrors it; a first-time user must see it before the first send |
| Daily line ("4 checks today · $0.21 of $1.00") | Stays in tier 1, unchanged for every remote provider; ChatGPT adds the Manage usage link beside it | Spend caps stay (§6); the line is a fact, not a control |
| Advanced disclosure: Daily limit stepper, At most notes stepper, On battery switch, "Never mid-sentence · always on", What it looks for (five kinds), full "What leaves this device" block (goes-to, key line, never-sends line, Network and privacy link, Take back permission) | Same contents, same closed-by-default behaviour, renamed **More**. Daily limit stepper joins the list; its facts were already split (line in tier 1, stepper behind the disclosure) | Owner decision 3 keeps caps and privacy facts; `DESIGN.md` §7 allows one disclosure and no second one |
| Consent sheet (`delu_consent.rs`): provider, host, what is sent, key line, cadence choice, Turn on Delu / Not now | Unchanged, plus one line when ChatGPT is chosen: the plan indicator (§4.1) | Asked once ever, before anything leaves; the flow and this screen both end at its door, never through it |
| Settings chrome: 216 section list, 44 bar with crumb, phone pushed list | Unchanged mechanics; the Reader row, crumb word and phone row read "Delu AI" via `title_en` (§7) | One rename point (`title_en`) already feeds all three |

Cut from tier 1, in total: the provider list shrinks from eleven rows
to three (six hidden per §5, the Sample notes row deleted, and the
single OpenCode row replacing today's Go row — there is no Zen row
in code today to remove), plus the one-item model menus and the
Earlier-note search row, which moves to More. Nothing is deleted;
every cut row of controls moves to More or to its existing home (the
embeddings switch stays a Sync-owned row, now under More on this
page, as today).

## 3. The screen

Desktop: the existing two-column settings page (`DESIGN.md` §7,
Delu AI row of the page-shape table). Section column 216 with
"Delu AI" selected; bar crumb "Settings › Delu AI"; heading 28/750
"Delu AI" with the 64-character intro; left column 300: label
"Connect", the provider rows, then the one privacy line; right
column: connection detail for the chosen provider, "When it reads",
daily line, More.

Phone (Compact): the existing pushed Settings screens. Page list
row "Delu AI"; the page stacks: heading, provider cards two by two
(ChatGPT, OpenAI, then Anthropic and OpenCode Zen, then OpenCode
Go across the next row; in alpha builds OpenCode Go arrives
connected),
connection detail, cadence,
daily line, More. Touch sizes as today (48 px rows, key field 48
high).

Web: the same page minus rows that cannot run there. ChatGPT is
hidden, not disabled (today's `caps().runs` rule). Both OpenCode
rows follow the same rule: their key fields appear on web once
CORS is verified for the inference endpoints (dev slice, §4.3);
until then the existing Unknown/No rules hide them. The alpha
built-in form never
appears on web. The mockup says so in its caption.

Copy rules for this screen (DESIGN.md §2): sentence case, full stops
only in help sentences, facts over adjectives, Delupad named where
the reader acts ("in Delupad", never "in the app" where a name
fits). Every string below is final proposed copy; the dev slices
ship them verbatim or come back through this spec.

| Where | Copy |
|---|---|
| Heading | Delu AI |
| Intro | Delu asks questions about your writing. It never writes for you. |
| List label | Connect |
| Row: ChatGPT | ChatGPT |
| Row: OpenAI | OpenAI |
| Row: Anthropic | Anthropic |
| Row: OpenCode Zen | OpenCode Zen |
| Row: OpenCode Go | OpenCode Go |
| Saved hidden provider row (§5) | The provider's existing name, plus state text as today |
| Detail title: ChatGPT | ChatGPT |
| Detail title: OpenAI | OpenAI API key |
| Detail title: Anthropic | Anthropic API key |
| Detail title: OpenCode Zen | OpenCode Zen API key |
| Detail title: OpenCode Go | OpenCode Go API key |
| Detail title: OpenCode Go, alpha built-in form | OpenCode Go |
| Cadence label + segments | When Delu checks · After each paragraph · Every 5 minutes · Only when I ask |
| Disclosure | More |
| Daily line | "4 checks today · $0.21 of $1.00" (see the 16 Dec update above) |

Provider-specific copy lives in §4 with its states. Platform facts
keep today's exact sentences where they exist: the key line
(`Provider::key_line`: "Lives in the macOS Keychain. It goes only to
api.openai.com." and its per-platform variants) and the held line
("Delu needs your permission before it sends anything.", with its
Review button) are unchanged.

## 4. The ways to connect

State vocabulary is the same four states everywhere: **Not
connected**, **Connecting**, **Connected**, **Error or limit**.

A saved API key is never fully readable again (14 Dec 2026): at
save time only a hint — the key's well-known prefix and its last
four characters — is stored, in the preferences (`key_hints`).
The key field shows that hint; there is no reveal and no copy.
Replace (paste a new key) or Remove are the only operations.
Only the request path and the key check read the secret from the
keychain; it never goes into a view, a log, an error message or
Debug output (tests pin Debug and saved JSON clean). A key saved
before hints existed shows as "Saved key" until it is replaced —
deriving a hint then would mean reading the secret back into the
UI, which never happens.
Status is text plus the existing check-icon rule (ink check, never
green; `design-notes` §3). Nothing pulses or spins while connecting:
the state is a text change ("Waiting for the browser…"), per
`DESIGN.md` §9.

### 4.1 ChatGPT (SIWC plan usage)

Conditions and guidance: `provider-terms.md` §11 (binding SIWC Terms
§3.1) and §15.3 (OpenAI's UI/UX guidelines). The plumbing already
follows the open-source SIWC flow (dynamic registration, PKCE,
loopback callback, required `chatgpt.tokens.use.direct` scope,
tokens in the OS secret store, `store: false`); this section adds
the missing product behaviour.

| Condition (§11/§15) | On this screen |
|---|---|
| Local runtime only; desktop and Android sign-in, hidden on web | Row and detail exist only where `caps().runs` allows (`DesktopAndAndroid`); the web build never lists ChatGPT. Android phones show the sign-in like desktop (owner decision 13 Dec 2026) |
| Plans Go, Plus, Pro, Business may share plan usage; Free gets identity sign-in only | Free state below: sign-in completes, no plan requests are attempted, and the detail offers the OpenAI API key field instead |
| Express consent before background use | Two gates, both existing machinery: the first-use confirmation (below) names automatic reads before sign-in finishes, and the consent sheet still holds every automatic read until accepted (§6). "After each paragraph" and "Every 5 minutes" send nothing while held. Picking ChatGPT never changes the cadence default: automatic checks stay as saved (owner decision 13 Dec 2026) |
| First-sign-in confirmation, shown once ("You're using your ChatGPT plan… Got it") | A confirmation card over the detail, once per signed-in account: title "You're using your ChatGPT plan" (the mandated wording, 14 Dec 2026 audit) + one line "Delupad sends paragraphs it reads, automatically or when you press Check me, only after you confirm where they go. Eligible requests use your ChatGPT plan, and plan limits from ChatGPT apply. You can manage usage in ChatGPT settings." + button "Got it" (dismisses and continues; there is no decline button) + a Manage usage link. Stored per account beside the tokens |
| Persistent "Using ChatGPT plan" indicator near the model selector | The static model line reads "GPT-6.1 Terra · Using ChatGPT plan" whenever ChatGPT is chosen and connected. It is text beside the model, in ink, at every width |
| "Manage usage" link to `https://chatgpt.com/settings/usage` | In the connected detail and on the daily line; a plan-limit error leads with it (state table below) |
| Button wording and branding | "Continue with ChatGPT" as the connect button, everywhere including error copy ("Continue with ChatGPT in Settings") (OpenAI's guideline wording, owner decision 13 Dec 2026). Delupad's own name in the flow; no implied OpenAI endorsement anywhere on the page |
| User's own requests only; connected-app only; no charge for plan use | Product rules, stated in the spec so the dev slices keep them: tokens live in this device's keychain under Delupad's service name, made only through this flow, never lent to another tool, and plan use is never gated behind a Delupad purchase |
| Tokens local, under the user's control; never a password | Today's copy: the full privacy text (More) ends "Your sign-in token stays in your device keychain." (session only: kept for this session) |

States:

| State | Row sub / detail | Copy |
|---|---|---|
| Not connected | Sub: "Sign in with your ChatGPT plan". Detail: button "Continue with ChatGPT"; one line "Uses your ChatGPT plan. Go, Plus, Pro and Business plans can share usage. Tokens stay in this device's keychain." | Plus the privacy note below |
| Connecting | Button becomes "Waiting for the browser…" and is inert; nothing else moves | The browser holds OpenAI's sign-in pages; Delupad shows no spinner (§9) |
| Connected | Row sub becomes the model name. Detail: "Signed in as {name}" with check; indicator beside the model line; "Manage usage" link; button "Sign out" | Privacy note below stays visible |
| Free, identity only | Connected shape, but the detail says: "Signed in as {name}. A Free plan has no plan usage to share in Delupad." + the OpenAI API key field offered in its place ("Use your own OpenAI API key instead") | No plan request is ever attempted on this account. Eligibility is the granted `chatgpt.tokens.use.direct` scope, not a JWT plan claim (review B2, 13 Dec 2026): an identity grant without that scope completes sign-in and lands here. Verified by mocked-token tests; a real Free sign-in is still owner-unverified |
| Error or limit | Inline fact line under the button, as today. Plan limit leads with the link: "ChatGPT plan limit reached. Manage usage in ChatGPT settings." then the cap fact | Declined scope, network failure and limit are three different sentences; never one generic error |

Privacy note (tier 1, under the detail, §14 consequence):
"On personal plans, OpenAI may use what you send to improve its
models unless you turn that off in ChatGPT data controls. ChatGPT
and API billing are separate." The full §15.4 text ("Delupad talks
to OpenAI directly from this device; your sign-in tokens stay in
your device keychain and are never sent to us…") is the More
privacy block's ChatGPT form.

### 4.2 OpenAI (the user's own API key)

Allowed expressly as BYOK (`provider-terms.md` §13); the screen's
job is the key's safety facts. The existing key-field machinery is
reused verbatim: masked saved key, Paste from the clipboard, Test
key, Remove with its confirm ("Remove your OpenAI key? Delu stops
until you choose another provider."), store-failure line ("This key
was not saved.").

| State | Copy |
|---|---|
| Not connected | Field placeholder "Paste your OpenAI key"; no status line until there is something to say |
| Connecting (saving) | Saving the key is local; a shared automatic check then verifies it with the provider's lightest authenticated call (the model list: no note text, no tokens, no consent sheet — the same no-user-content call the picker already makes). The field reads "Checking… Nothing from your notes is sent." while it runs; Continue is never blocked |
| Connected (saved) | A Works answer shows no line in the field (the row sub reads Connected · <model>), and so does a saved key before any check this session; the answer shows once, in the field, never also on the row. Picking a row runs no check: it shows the last stored result for that provider |
| Error or limit | Store failure line above. A refused key reads "OpenAI refused this key." at once, with Replace key (never Try again); no internet reads "No internet. The key is saved."; a timeout reads "Checking timed out."; a busy service "The service is busy right now."; the web's opaque refusal "Saved. Couldn't check it from the browser." (with Try again); any other failure "Could not check this key.". An answered-but-empty model list (200, no models) never reads as Works: it reads "Saved, but Delupad could not confirm this key." and keeps the wrong-service offer |

Privacy note (tier 1): "Billed by OpenAI per token, separately from
ChatGPT. OpenAI does not train on what you send; abuse-monitoring
logs are kept up to 30 days by default." Key line (§3) names the
keychain and `api.openai.com`.

### 4.3 OpenCode Zen and OpenCode Go (two rows, one key type)

Two rows: **OpenCode Zen** — your own Console key, pay as you go —
and **OpenCode Go** — your Go plan. Both take the same `oc_sk_…`
personal API key, sent as `Authorization: Bearer` (OpenCode Console
API docs, checked 14 Dec 2026:
`https://opencode.ai/docs/console/api` and
`https://opencode.ai/docs/console/api/models`): the key type does
not distinguish them, the workspace's entitlements do. What each
row can use is settled by its own model-list check: Zen at
`GET https://opencode.ai/inference/v1/models`, Go at
`GET https://opencode.ai/inference/go/v1/models` (the published Go
list, `https://opencode.ai/docs/console/go`). A refusal — or an
answered-but-empty list, which leaves the key unconfirmed rather
than refused — on either row shows "This key may not include
OpenCode <plan>." with a
one-press switch to the other row. Inference rides the per-model
roots under `https://opencode.ai/inference/…` (Zen) and
`…/inference/go/…` (Go). Precedent for the key shape:
`provider-terms.md` §7–§8. Once the words only said OpenCode, the
rows now carry their plan in their names, because they bill
differently.

The providers: `Provider::OpenCode` / `ProviderKind::OpenCode`
(secret name `reader.opencode`, frozen on creation per A06-12) for
Zen, whose picker and Not-available state below are unchanged; and
`Provider::OpenCodeGo` / `ProviderKind::OpenCodeGo` (secret
`reader.opencode-go`) for Go, which keeps the tier machinery
(light/heavy/decision routing) it always had. Caps: `ApiKey` auth
both; web support starts Unknown (Zen) / No (Go), hidden on web
until CORS is checked for the inference endpoints, then Yes. The
Go row keeps its terms gate (`GO_WARNING`) before a key can be
pasted; Zen has none.

**Migration (14 Dec 2026).** Saved OpenCode credentials keep their
secret names, so nobody is disconnected: a Zen key saved on the
old single row stays on Zen, a Go key saved on the hidden Go row
stays on Go. The one migration is alpha-internal: in builds that
supply the owner's built-in Go key (personal builds
only — never shipped ones), a library saved on the old
row with no key of its own moves to Go at load
(`migrate_alpha_opencode` in `delu_settings.rs`, called from
`settings::load`), because that row's connected state was the
built-in Go key all along. The alpha built-in form therefore
lives on the Go row (§below); Zen never shows it.

How it connects:

- **Steer to a Models-only key.** One line over the field: "Use a
  personal Console API key with Models access." (§8.1). The field
  placeholder shows the shape: "Paste your oc_sk_ key".
- **Delupad reads the key's model list.** Saving a key is local.
  Opening the model picker with a saved key fetches the list with
  that key (the Connecting state below) — the request carries the
  key only, no draft; it is the owner's own metadata, and consent
  still gates every draft (§6). Until a fetch lands, the picker
  shows the bundled known models (§below). The shared check
  fetches on save (Settings and Getting started alike); nothing
  fetches on page open or ever without a saved key.
- **What the list means.** Paid (Console) chat models read notes.
  Models that ride only a Go plan never read notes under a user's
  own key: Delupad uses Go-plan models only for its decision calls
  (the Jev gate, which any client may call with a Go key,
  `provider-terms.md` §2) until OpenCode confirms note-critique
  use. In the picker such a model carries the tag "Decision calls
  only" and cannot be picked for reads. Free-tier chat models
  appear with their real terms beside them; whether a given key
  may call them is answered by the call itself and shown honestly
  (Not available state below).
  Note (review L6, 13 Dec 2026): under a user's own Console key the Jev gate is
  not wired — decision calls run only on the built-in alpha key's Go credentials.
  That is conservative and compliant (Go models never read notes either way); the
  gate comes with the user-key decision path when note-critique use is confirmed.

**The model picker and its terms.** A picker, because here a choice
exists. Two free models are always offered beside the paid models
the key's list returned (ids confirmed on OpenCode's Console
models page, 13 Dec 2026):

- `muse-ember-1.1-free` (Muse Ember 1.1 Free, Responses API): tag
  "Free for a limited time · No training · Retained 30 days · Some
  regions · Daily limit" (Console models page, Privacy exceptions
  and Free models list, and the Go page's privacy note; the
  no-training claim is attributed to OpenCode's docs per
  `provider-terms.md` §5).
- `deepseek-v4.1-flash-free` (DeepSeek V4.1 Flash Free, Chat
  Completions): tag "Free for a limited time · Zero retention · No
  training" (Console models page, Free models list: its provider
  follows a zero-retention policy and does not train; it is absent
  from the Privacy exceptions list, so the zero-retention default
  applies).

Paid rows carry the same style of tag from the bundled privacy
table ("No training · Zero retention" where OpenCode publishes it).
Models that train on your content are hidden: not listed in the
picker at all (owner decision 13 Dec 2026). The default when a key
first connects is `muse-ember-1.1-free`; when the key cannot use
it, the Not available state (§below) offers the paid fallback,
DeepSeek V4.1 Flash (`deepseek-v4.1-flash`, owner decision
13 Dec 2026).

**Not available with this key.** OpenCode's docs say free-tier chat
models answer 403 to third-party clients on a pay-as-you-go key,
while our live alpha test got 200 for Ember 1.1 Free on a Go key
over the Responses API. Delupad therefore never promises a free
model before trying: when a call answers that this key cannot use
the picked free model, the detail shows a card in place of an
error code: title "Muse Ember 1.1 Free doesn't work with this
key" (the actual model's name, in this pattern), body "OpenCode
only allows its free models in its own app. Pick another model, or
use a Go subscription key.", button "Use DeepSeek V4.1 Flash
instead" (the actual paid default's name). The model's terms line
stays in its picker row and is not repeated in the card. One press
reaches a working model, and the picker row gains the tag "Not
available with this key". The same state covers a Go-plan chat
model under a key without Go. Listing is never entitlement
(`provider-terms.md` §5); this state is how the UI says so.

**Alpha builds (built-in key, no field).** Only where the build
supplies the owner's key (today's `builtin::present` conditions:
the `personal` baked-key build only — no other build, dev builds
included, supplies a key) does the Go row show connected with no key field: the
existing built-in label ("Built into this personal build"), the model line naming Muse Ember 1.1 Free at high
effort over the Responses API (the live-tested alpha path), status
"Built in." (the shared check replaces it once it answers), and no
Paste or Remove anywhere.
The `GO_WARNING` terms box still stands before first alpha use.
Beta and release builds never have this form; a saved alpha choice
there falls back to the mock through `effective_provider`
(X05-03), and the web build never has it. The shipped page never
prints the word alpha; mockup captions carry the gate for the
owner's review.

States:

| State | Copy |
|---|---|
| Not connected | Field placeholder "Paste your OpenCode key" ("Paste your OpenCode Go key" on the Go row); no status line until there is something to say |
| Connecting | Picker opening with a saved key: the model line reads "Reading your key's models…" — the one network wait on this screen, carrying the key only. Saving the key itself is local and draws no wait (as OpenAI) |
| Connected (saved key) | Model line shows the picked model; picker rows carry their tags (§above). Status from the shared check: no line for Works (the model line names it) or before a check, a named failure with its button (Replace key for a refusal, Try again otherwise) |
| Connected (alpha built-in) | Built-in label instead of a field; "Muse Ember 1.1 Free · high" as the model line; "Built in." until the shared check answers |
| Error or limit | Store failure line as OpenAI. Free model refused for this key: the Not available state (§above). Go-plan limit facts ride the daily line; usage-endpoint detail (`provider-terms.md` §8.3) stays in reader errors |

Privacy note (tier 1, §8.4 shortened — no blanket zero-retention
claim): "Your key stays in your device keychain and goes only to
opencode.ai. How long OpenCode and the model maker keep what you
send depends on the model. Check the note beside each model." The
full §8.4 paragraph, updated to the one OpenCode option, is the
More privacy block's form.

### 4.4 Anthropic (the user's own API key)

Restored 14 Dec 2026 (owner). The row was removed 13 Dec 2026 by
the three-choice redesign (`440e2ffeb`, decision 2 below at its
first form): the shown set was cut to ChatGPT, OpenAI and OpenCode,
and Anthropic's code, key name and tests stayed behind the
saved-hidden rule. Nothing else was missing — kind, models, host
(`api.anthropic.com`, already in `cicd/network-allowlist.txt` and
the web CSP), and the consent sheet's naming (`disclosure_name`)
all survived — so the restore is listing plus row copy.

- **Row order (easiest first, §4):** ChatGPT (sign in), OpenAI
  (your own key), **Anthropic** (your own key), OpenCode Zen,
  OpenCode Go. Authenticate with the least machinery first; the
  two OpenCode rows last because they need a workspace plan and,
  for Go, a terms gate.
- **Key:** `reader.anthropic` in the device keychain, frozen name
  as before (A06-12). Never a Claude subscription password.
- **Default model `claude-haiku-5-5`:** the cheapest and fastest
  Anthropic tier in the bundled price table (`delu-ai` cost
  catalogue), which fits the reader's light, automatic critique;
  `claude-sonnet-5-5` is one picker press away for Check me.
- **Check:** the shared automatic check — `GET
  https://api.anthropic.com/v1/models` with `x-api-key` and
  `anthropic-version: 2023-06-01` (Anthropic's documented lightest
  authenticated call, https://docs.anthropic.com/en/api/models-list),
  sent by `delu-llm::list_models` on every platform with no
  web-specific headers (task D).
- **Refusals name a likely wrong service:** a refused key starting
  `sk-` (but not `sk-ant-`/`sk-or-`) reads "This looks like an
  OpenAI key." with a switch offer; the symmetric hints run on
  the OpenAI row. Only the prefix is classified, inside the check.
- **Privacy note (tier 1):** "Billed by Anthropic per token,
  separately from Claude subscriptions. Anthropic does not train
  on what you send through the API." The More block carries the
  fuller form (§4.4 in code: `provider_privacy_full`).

| State | Copy |
|---|---|
| Not connected | Field placeholder "Paste your Anthropic key"; no status line until there is something to say |
| Connected (saved key) | The shared check's answer, as §4.2 |
| Error or limit | Store failure line as §4.2; a refused key adds the wrong-service line above when its prefix names another service |

### 4.5 On this computer (local servers, 15 Dec 2026)

One row, **On this computer**, listed on desktop builds only (macOS,
Windows, Linux): hidden on web (a browser page cannot reach a loopback
server: mixed content and private-network rules, and both servers
gate browser origins behind their own settings) and on Android
(cleartext traffic is off there). The saved Ollama and LM Studio rows
of older builds migrate to it at load, keeping the saved model
(`migrate_local_server`). Going back is lossy, by decision: an older
build reads the saved row through the usual unknown-value fallback as
not connected (it never sends, and the consent answer survives), but
any save by that build drops the `local_kind`/`local_address` fields
it does not know, so a later upgrade finds no saved provider and no
custom address. That is the accepted cost of the fallback design
(the same pattern as earlier provider additions); the custom-server
case is the real loss, accepted knowingly rather than by surprise.

**Finding it.** Opening Settings › Delu AI with the row chosen looks
once at the two well-known loopback ports (`127.0.0.1:11434`, then
`127.0.0.1:1234`), one short probe each, through a no-proxy transport,
sending nothing. Nothing probes at launch and nothing polls while the
page is closed. Found: the row and the detail name the server and how
many models it offers. Not found: one line on what to start (Ollama or
LM Studio) and Try again, which probes once more. The probe shapes
are the servers' own documented ones: Ollama `GET /api/tags`
(name, size on disk; docs.ollama.com/api/tags), falling back to its
OpenAI-compatible `GET /v1/models`; LM Studio `GET /v1/models`
(lmstudio.ai/docs/developer/openai-compat/models), with its REST list
(`GET /api/v0/models`) consulted only for the context length each
model loads with. An answered-but-empty list is a found server with
no models installed, said plainly. Delupad never downloads a model
of its own suggestion.

**Which one Delupad picks by itself** (17 Dec 2026). Only an app it
recognised by the app's own answer: Ollama (its native list), LM Studio
(its REST list) or llama.cpp (its own signs). Anything else on a port
is listed and waits for the person's choice, since a local proxy may
send the text on. "On this computer" says where the server is; the app
never says that nothing leaves it.

**Picking.** The picker shows only what the server listed, with the
size when the server reports it. No built-in model names stand in
when the server has none. Under the picker: "Local models ask
questions. They don't look for tensions between notes yet." (the
local tier's kinds, BRIEF §5.6 tier 1: questions, assumptions,
evidence gaps and ambiguity only; fallacy and contradiction are
dropped before the prompt and again after it).

**Its key** (17 Dec 2026). A key pasted here belongs to one address: the one in the field
when it was pasted, else the saved one, else the first one then used. It is sent there
and nowhere else; choosing another server from the list sends it nothing. The key row
says which address it is for.

**Its states** (17 Dec 2026). Loading the model, not running and model gone are worded
in the app's one place for state words (`delu_reader::state::say`), and every surface says
those words. A model the server says it no longer has stops automatic reads, as a
withdrawn cloud model does. The stop ends by itself: when a look finds the model listed
again, on Check me, when another model is picked, or after a day.

**Another server on this computer.** An address field for other
servers that speak the OpenAI API (llama.cpp, Jan, vLLM). Loopback
only: `127.0.0.0/8`, `::1` or the name `localhost`, checked by
construction and by resolution (a `localhost` that resolves elsewhere
is refused), so the LAN and `*.local` plain-http allowance the dev
tools use (`delu_llm::check_endpoint`) never carries this row. A key
is optional and lives where every key lives. There is no https
custom address in this build. Saving the address probes it the same
way and saves only on an answer.

**Privacy and money.** The row says "Runs on this computer. Nothing
leaves it." only for a confirmed loopback address: inference
redirects are never followed (`delu-llm` transport), and loopback
calls ride a client that ignores proxy settings from the environment
and the system (cloud calls keep respecting them). No consent sheet:
nothing leaves the device, so picking a model is the yes, as it was
for a saved local row. Switching to a cloud provider afterwards
still asks, consent never having been given. Local runs count in
"runs today" and record no dollars (an unpriced local model once
counted at a cloud fallback price; that was a bug). There is no
daily dollar limit or stepper for a local model; the pace limits
(90 s apart, hourly cap) and the battery rule stay, because the cost
here is battery and heat. Pair checks in the Graph run locally too
when their switch is on, and say so; their estimate shows no price.

**Slow, long and weak.** A first answer can take minutes while the
model loads: local calls get 300 s to finish and (streaming) 300 s
to the first chunk, then the usual per-chunk budget; Check me stays
stoppable and stopping ends the request, and one run at a time is
all there ever is (the engine's one-in-flight rule). Context: Ollama
defaults to a 4k window under 24 GiB VRAM (docs.ollama.com/context-length)
and silently cuts what does not fit, so Delupad sets the window per
request (`options.num_ctx`, sized from the prompt estimate, at most
16,384, with `keep_alive` 5m; docs.ollama.com/api/chat). For every
local server with a known cap (Ollama's ceiling, or a context length
the server reported), a request over the cap is read in parts (no
earlier passages for a local model, and as many paragraphs under
review as fit: unread or changed ones first, the newest edit first,
then the note's order, sent in the note's order). The rest stays
unread, and the line says how far the note is read: "Read 3 of 12
paragraphs. Check again for the rest." (no "Check again" for an
automatic read, which goes on by itself under the same gap and hourly
cap). Once all of it is read, a further Check me starts over. A
paragraph too big for the window even alone is never sent or cut:
"One paragraph is too long for this model. Try a larger model, or
shorten it." A note where nothing fits says "This note is too long for
this model. Try a larger model, or a shorter note." Nothing is ever
trimmed silently. With no known cap, the run goes ahead. A reply that cannot be read (broken JSON,
a reply cut off at the cap) is not read-and-empty: nothing is
stored, the blocks stay unchecked for one automatic retry and
settle only after the second unreadable answer (a manual press
always reads again), and a manual Check me says plainly "Delu
couldn't read this model's answer. Try a larger model." (a cloud
model's unreadable answer fails the run instead, with "Delu
couldn't read the answer. Try again."). Cards whose quotes are not
in the note are dropped by the checks; the rest of a reply is kept
and shown with no warning. Structured output follows each
server's own answer (Ollama native `format` JSON schema, LM Studio
`response_format` json_schema; a custom compatible endpoint is
offered the schema too and, when its server refuses it, is asked
once more without, remembered for that address and session, with a
compact shape description and one example added to the prompt for
every local kind; Ollama: docs.ollama.com/capabilities/structured-outputs,
LM Studio: lmstudio.ai/docs/developer/openai-compat/structured-output;
all warn that small
models are unreliable at it, which is why the reply is always
validated locally), and thinking models are asked at the tier
effort the provider mapping already chooses, except on this
computer, where no effort field is sent.

**Getting started.** The rebuilt flow's AI screen lists providers
from `Provider::listed`, so this row arrives there as "On this
computer" with the probe's found/not-found line as its detail. The
flow branch owns its screen; this spec owns the row data.

## 5. Hidden for now: the rows that leave the list

Code, key names, tests and saved preferences for every provider
below stay exactly as they are. Hiding is a listing rule
(`Provider::listed` gains a shown-set for the user-facing list), not
a deletion: `effective_provider`, the client builders, the consent
sheet and the reader keep working for a saved hidden provider.

| Hidden row | Code that stays | Bring back by |
|---|---|---|
| Anthropic (restored 14 Dec 2026, §4.4) | — | — |
| Google | `Provider::Google`, `ProviderKind::Google` | Same |
| OpenRouter (reseller/aggregator class) | `Provider::OpenRouter`, upstream-vendor privacy lines | Same; re-check §8-style privacy copy for its model list first |
| Vercel AI Gateway (reseller class) | `Provider::VercelAiGateway` | Same; web support is still Unknown, so it stays off web either way |
| Ollama | Shown as "On this computer" since 15 Dec 2026 (§4.5); `Provider::Ollama` stays for the migration | — |
| LM Studio | Shown as "On this computer" since 15 Dec 2026 (§4.5); `Provider::LmStudio` stays for the migration | — |
| No provider | `Provider::NotConnected` is the stored default and the no-selection state | No row to restore; no-selection is its shape |
| OpenAI-compatible custom endpoints | Loopback-only, inside "On this computer" since 15 Dec 2026 (§4.5); a remote https custom endpoint would be new work, not an unhide | — |

Not in this table: the dev-only rows (the five "via dev proxy"
entries). They are already gated by `dev_options` and the
`dev-proxy` feature; this spec does not
change their gates, and bringing a user-facing row back must not
mention them.

**Saved hidden provider.** A library whose saved provider is hidden
keeps reading with it (consent, caps and key are already in place).
On this screen its row still appears, after the three, with its
existing name and state text, so the user can see what is connected
and switch away deliberately. Picking any shown row switches; the
hidden row carries no "new" badge and no upsell copy. A saved
hidden provider with no key shows its row with "No key yet" as
today. This rule is the migration path; removing it strands
existing libraries.

## 6. What does not change

- **Consent sheet.** Once-ever answer (`consent_once`), asked by
  Check me, Review, Argue back or a key save plus
  `provider_ready` (today's `key_saved` triggers), naming provider,
  host, what is sent, the key line and the cadence choice; primary
  "Turn on Delu", secondary "Not now". Automatic reads never open
  it. The one addition is ChatGPT's plan line (§4.1) in the sheet's
  provider facts. Forgetting consent (More › privacy block) and
  removing a key clear it, as today.
- **Spend caps.** Daily cap in cents (default $1.00, 25-cent steps,
  $0–$50), spend persisted per day (`spent_day`/`spent_micro`/
  `spent_runs`), automatic reads stop at the cap, Check me never
  does. The tier-1 daily line and the More stepper are today's
  components with today's ids.
- **Keys.** OS keychain on native (`Secrets::Native`, service
  `Delupad AI keys`), session memory on web; secret names frozen
  (`secret_key()`, A06-12: renaming a display name never orphans a
  saved key — the section rename touches no secret name). The
  service name itself changed on 2026-12-15 from `pad.delu.reader`
  to a name its password prompt can show safely; the account names
  inside it (`reader.anthropic` and so on) did not change, and an
  entry still under the old service name is copied to the new one,
  verified, and deleted from the old place on its first read
  (`MigratingSecretStore` in `delu-native`), so nobody signs in
  again for the rename alone. Settings
  never shows a built-in key. Preferences other than secrets stay
  in `preferences.json` under `reader`.
- **Reader behaviour.** Cadences, kinds, battery rule, "never
  mid-sentence", token/sign-in handling in `delu_reader` and
  `delu-llm` are untouched. This spec changes what the settings
  screen lists and says, plus the unified OpenCode provider and the
  ChatGPT product states in §4.1.

## 7. The rename: exact surfaces

Dev-slice work (this step changes docs and mockups only):

| Surface | Today | Becomes |
|---|---|---|
| `settings.rs::Page::title_en` for `Page::Reader` | "Delu" | "Delu AI" (one point; sidebar row, crumb, phone list and web hash titles follow) |
| `delu_settings.rs::reader_page` heading | "Delu" | "Delu AI" |
| `delu_settings.rs` module doc + `settings.rs` Reader doc/subtitle references to the section | "Settings > Delu", "the Delu page" | "Settings > Delu AI", "the Delu AI page" (comments only) |
| `delu_palette.rs` doc comments naming the section ("Settings › Delu") | Delu | Delu AI (comments only; no palette row names the section — the cadence rows say "When Delu reads", which names the persona and stays) |
| `DESIGN.md` §7 page-shape table + settings intro lines | "Delu" page | "Delu AI" page |
| `design/design-notes.md` §5, §11.3 ("Settings › Delu") | Delu | Delu AI |
| `docs/spec/BRIEF.md`, `spec-checklist.md` and other docs naming the section | "Settings › Delu" | Swept by grep in the dev slice; this spec is the sweep list's source |

Deliberate exclusions, so the sweep does not overreach: the
document theme named Delu (`theme` preference, Getting started
screen 5 thumbs); the persona in sentences ("Delu reads…", "Check
me", status text); Delu Sync (its own section); code identifiers
and file names (`delu_settings.rs`, `Page::Reader`, `Provider::*`);
secret names; the `delu-mark` icon name. `DESIGN.md` §2 says "Don't
say AI where Delu fits" — the section name is the owner's stated
exception, scoped to the section name only.

## 8. Motion, accessibility, cost

- **Motion** (`DESIGN.md` §9, same tokens as Getting started §6):
  provider detail swaps are opacity-only crossfades (120 ms exit /
  160 ms entry is the menu/switch token; the swap itself uses the
  120 ms leaving fade, no travel, no stagger); More opens on the
  160 ms token; the consent sheet keeps its 240 ms card arrival;
  the field's focus ring is instant. Connecting draws no spinner,
  pulse or loop in any state — the button label is the state.
  Motion Off, OS reduced motion and Paper mode draw every state
  instantly and request no frame.
- **Keyboard.** Tab order: Connect rows (roving, arrow keys move,
  Enter picks — the existing list pattern), connection control
  (field or button), cadence segments, More, then More's controls
  in reading order when open. Focus lands on the chosen row's
  control when the page opens from Check me without a key (today's
  `open_reader_settings(key)` behaviour). Esc layers as today
  (phone list, then leave Settings).
- **Screen readers.** Rows announce name + state text; the plan
  indicator is part of the model line's label ("Using ChatGPT
  plan"); the first-use confirmation is a labelled card with one
  button; held privacy line keeps its Review action name. Sample
  and decorative tiles stay unfocusable, as in Settings today.
- **Cost** (CONSTITUTION Articles 1–2). Opening the page fetches
  nothing. The one network wait this screen can draw is OpenCode's
  model-list fetch, requested by opening the picker with a saved
  key, carrying the key only; the bundled privacy table is static
  data in the binary. ChatGPT's waiting state rides the existing
  sign-in callback, and the built-in-key presence check keeps
  today's few-seconds cache. Idle cost after leaving the page is
  zero; no timer, subscription or wake-up is added.

## 9. Tests

Next to the code (`#[cfg(test)]` in `delu_settings.rs`, `delu-ai`)
and in `app/render_tests/` (settings, palette, phone suites),
following today's patterns (`draw`, `debug_bounds`). Scoped checks
per slice: `cargo clippy -p delu-pad --all-targets -- -D warnings`,
`cargo test -p delu-pad`, plus `cargo test -p delu-ai` for the OpenCode
kind. The TMPDIR-in-repo `top_folders` failure is environmental and
excluded by name where it appears.

1. `shown_rows_are_the_three` — the user-facing list is ChatGPT,
   OpenAI and OpenCode; web builds drop ChatGPT (and OpenCode until
   its CORS check passes); dev builds keep their dev rows behind
   `dev_options`.
2. `hidden_provider_code_still_runs` — a saved Anthropic (and one
   local-server) preference still builds its reader choice and
   sends under consent; its row appears after the three (§5 rule).
3. `chatgpt_first_use_confirmation_once` — first connected sign-in
   shows the card; Got it dismisses for that account; a second
   sign-in on the same account does not re-show it; declining
   signs out and stores no confirmation.
4. `using_plan_indicator_follows_state` — the model line carries
   "Using ChatGPT plan" exactly while ChatGPT is chosen, connected
   and plan-eligible; a Free identity-only sign-in shows no such
   indicator (§4.1), and no other provider shows one.
5. `free_identity_only_offers_api_key` — a Free sign-in lands in
   the identity-only state, attempts no plan request (mock counter
   zero), and shows the OpenAI key field path.
6. `manage_usage_link_in_connected_and_limit_states` — link target
   is `https://chatgpt.com/settings/usage`; limit copy leads with
   it.
7. `opencode_picker_offers_free_models_with_terms` — with a saved
   key (test store), the picker lists `muse-ember-1.1-free` with
   tag "Free for a limited time · No training · Retained 30 days ·
   Some regions · Daily limit" and `deepseek-v4.1-flash-free` with
   "Free for a limited time · Zero retention · No training"
   verbatim; a trains-on-content model is absent from the picker;
   a Go-plan chat model carries
   "Decision calls only" and cannot become the read model.
8. `opencode_not_available_state` — a free model whose call answers
   that this key cannot use it lands in the Not available state
   (owner copy: "{Model} doesn't work with this key" title, the
   plain body in §4.3, "Use {paid} instead" button; the terms line
   stays in the picker row), tags its picker row "Not available
   with this key", and never leaves the failed pick stored as
   usable; the offered paid pick clears it.
9. `opencode_alpha_builtin_only_in_alpha_builds` — without a
   built-in key the user-key field shows; with one (the personal
   shape) OpenCode shows connected, the built-in label, the Ember
   1.1 Free model line, and no key field, Paste, Test or Remove in
   its subtree, with the terms gate before first use; a release
   shape never shows the built-in form.
10. `rename_reads_delu_ai_everywhere` — sidebar row, crumb, phone
    list row and page heading all render "Delu AI"; the document
    theme thumb still reads "Delu".
11. `consent_still_holds_all_three` — each shown provider ready to
    send with `consent_once` false is held; nothing is sent; the
    sheet names the right provider, host and (ChatGPT) plan line.
12. `more_holds_what_moved` — daily stepper, kinds, caps, battery,
    full privacy block, Take back permission and Earlier-note search are
    absent closed, present open, under the one disclosure; tier 1
    keeps cadence, daily line and privacy line.
13. `screen_fits_1280_and_390` — page bounds inside the window at
    1280 and 390, both themes token-checked (`Token::Raised` cards,
    `Token::Rule2` borders); Compact controls ≥ 48 px.
14. `keyboard_only_connect_path` — Tab/arrow/Enter reaches and
    completes each provider's connect control from the list;
    Esc layers unchanged.

## 10. Dev slices after approval

Half a day each; each ends green on its named tests. Order matters
only where noted: slice 3 (OpenCode) before the Getting started AI step
(`getting-started.md` §9), which reuses these controls.

| Slice | Work | Acceptance |
|---|---|---|
| 1. Rename + shown set | `title_en` and heading to Delu AI; `listed()` gains the shown set (three + saved-hidden row rule); Sample notes row gone from the list; copy sweep per §7 docs table | Tests 1, 2, 10 |
| 2. ChatGPT product states | First-use confirmation, plan indicator, Manage usage link, Free identity-only state, limit copy, "Continue with ChatGPT" button | Tests 3, 4, 5, 6 |
| 3. OpenCode provider | `Provider::OpenCode` + `ProviderKind::OpenCode` (one `oc_sk_` key; model list read from `https://opencode.ai/inference/v1/models` and the Go list, bundled privacy table with the two free models' ids and tags pinned from the live Console models page as in §4.3), Not available state, Decision-calls-only Go models, web CORS check | Tests 1 (OpenCode rows), 7, 8; `cargo test -p delu-ai` green |
| 4. OpenCode alpha built-in form | Row form gated on `builtin::present`: connected, label, Ember 1.1 Free (high, Responses) model line, no field; terms gate kept; beta/release/web absence proven | Test 9 |
| 5. More restructure | Advanced → More; Earlier-note search under it; tier-1 copy per §3/§4 (privacy notes short forms, full forms in the privacy block); consent sheet plan line | Tests 11, 12 |
| 6. QA | Web build in Orca at 1280 and 390 against `design/mockup-delu-ai-settings.html`, light and dark; keyboard walk; reduced-motion walk; `cargo xtask guard brand` clean | This spec's §3/§8 verified by eye |

## 11. Decisions recorded

Owner answers, 13 Dec 2026 (mockups approved with the chat
decisions applied):

1. ChatGPT sign-in shows on desktop and Android; hidden on web
   (was open question 1).
2. ChatGPT keeps today's automatic-check cadence default; no
   special "Only when I ask" default (was open question 2).
3. OpenCode default model on first connect: `muse-ember-1.1-free`,
   falling back to `deepseek-v4.1-flash` with the Not available
   copy when the key cannot use it (was open question 3; §4.3).
4. Button wording: "Continue with ChatGPT" everywhere, including
   error copy (was open question 4).
5. Models that train on your content: hidden, not listed (was
   open question 5; §4.3, test 7).
6. Saved hidden provider (§5): an extra row after the three (was
   open question 6).

7. Intro line: "Delu asks questions about your writing. It never
   writes for you." (67 chars; the 64-char limit stretches to fit
   it, owner decision 13 Dec 2026).
