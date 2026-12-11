# Privacy UX and copy: audit B8 and B11

Status: design for dev, 5 Dec 2026. Implements [the privacy and security audit](../audits/privacy-security-2026-12-04.md) findings **F6, F7, F14, F27 and F36** (batch B8) and **F35** (batch B11), under decision **D2**.

The visual reference is [design/mockup-privacy.html](../../design/mockup-privacy.html) (new, in the style of `mockup-voice.html` and `mockup-mobile.html`), with the tokens and components of [design/design-notes.md](../../design/design-notes.md) and [DESIGN.md](../../DESIGN.md). Where this page and the code disagree, this page wins until the code is changed; where this page and the mockup disagree on a visual, the mockup wins. The copy in §2.2 is canonical.

## 0. The decision, in one page

**D2 is resolved as: one sheet, asked once ever per library, and a hold until it is answered (ux-simplify slice 13).**

- The sheet appears when a remote provider first has a key and is picked (on save or sign-in), or on the first send if the key was already there: a paragraph has settled, Check me is pressed, a relation check is due, or voice routing would ask the model. Saving a key does not send anything; it opens the sheet.
- Until the sheet is confirmed, **nothing from Delu leaves the device**. The reader shows "Only when I ask"; automatic reads, relation checks and voice AI routing wait. Check me opens the sheet instead of sending.
- The sheet has four facts (where the text goes, what is sent, where the key lives, when it reads) and two actions of the same size: **Turn on Delu** and **Not now**. The "When it reads" choice is made in the sheet, so confirming is an explicit choice about cadence as well as destination.
- **Not now** records no consent. Nothing is sent, the hold stays, and the sheet reopens only when the user asks to send again (Check me) or presses **Review**. It never reopens by itself during automatic work.
- The choice is asked once ever per library and stored with the app's local preferences, not in a note and not in `.delu/`. Switching provider, note, or crossing the daily cap never asks again. Removing a key forgets the choice, so pasting a key again asks again.
- Mock and local models (Ollama, LM Studio, the dev fake server) never show the sheet. Nothing leaves the device, and the sheet is only for text leaving it.
- The same hold covers the two other automatic AI paths: relation checks and voice filing's "Ask your model which note". Manual AI actions (Check me, Check relations, a voice filing that explicitly asks the model) open the sheet first.

The sheet is not a legal notice and not a settings page. It is four facts and a choice, in the app's plain voice.

## 1. What is wrong today

| Surface | Current copy or state | Why it fails | Replacement |
|---|---|---|---|
| Delu settings, under the provider list | "Drafts go straight to the provider you pick; Mock and local models send nothing anywhere." (`apps/delu-pad/src/delu_settings.rs:1665-1667`) | It does not say that earlier-note passages go too, and it is the only disclosure before the first automatic read. Automatic reads start as soon as a key is saved (`Cadence::Paragraph`, `delu_settings.rs:447`). | The consent sheet in §2 and the "What leaves this device" block in §4.4 |
| Provider rows | "Connected" and "Key works" come from a mock check (`delu_settings.rs:1729-1739,1942`) | A typo'd key reads as connected. | "Saved, not tested" until a live call succeeds (§4.1, §4.2) |
| Earlier-note search row | "Ready. On this device, no network." (`apps/delu-pad/src/delu_sync/ui.rs:534`) | The search is on-device, but the passages it matches go to the provider with the next read. | Row copy that separates the on-device search from the network send (§4.5) |
| Network and privacy, image switch | "When off the app stays offline" (`apps/delu-pad/src/settings.rs:2842`) | False: sync, the model download and AI calls are separate paths. The switch only stops image downloads. | "Off: no image downloads. A placeholder loads one picture when you click it." (§5) |
| Sync rows | "The HTTPS address of an empty repository on your host." (`delu_sync/ui.rs:451`) | The host receives the whole folder, including `.delu/`, but the row never says so. | Name the host and what is sent (§6) |
| Voice consent sheet | "your browser's speech service" (`apps/delu-pad/src/voice/ui.rs:410`) | The spec and the existing mockup name Google (Chrome) or Apple (Safari). A generic sentence hides the recipient. | Name the maker from the user agent; Safari says Apple (§7) |
| Groq | `docs/architecture/network.md` describes a Settings › Voice choice that the page does not offer | Doc drift; it reads as live. | "Planned; not offered in this build" in the doc, no live row (§7.4) |
| `?debug` | Turned on dev options in release web builds (`delu_settings.rs:519-532`) | A shared release link showed fake providers. | Dev builds only; no release surface (§9) |
| README, guide | No privacy section; the only line is about images (`apps/delu-pad/welcome/Learn/...`) | The user cannot find the network story. | README section and a guide page (§8) |

## 2. The AI consent sheet

### 2.1 When it appears

The sheet is asked once ever, per library. "Remote" means `Provider::caps().auth` is `ApiKey` or `SignIn`; mock, local and dev-only providers are excluded. The trigger is the first moment the provider is ready to send, which is usually the key save:

1. The picked provider has a key (or a ChatGPT sign-in) and no once-ever consent answer for this library.
2. One of these happens:
   - the key is saved or the ChatGPT sign-in completes, while that provider is picked;
   - an automatic read becomes due (paragraph settled, five-minute cadence, wake-up);
   - the user presses **Check me** (⌘↵);
   - a relation check is due, or **Check relations** is pressed;
   - voice filing would ask the model which note (the "Ask your model which note" switch).
3. The sheet opens instead of the request. When it opens on a key save, there is no request yet; the hold simply stays until the choice. When it opens on a send, nothing is captured, queued or sent.
4. The request that opened the sheet is remembered for the length of the sheet. **Turn on Delu** runs it once after the choice; **Not now** drops it.

It does not open at launch, while the library is in front, or for a provider with no key. It may open in Settings immediately after a key is saved or a provider with a key is picked. A library that already answered before this upgrade carries that answer over and does not get the hold; one with a key but no answer gets the hold and the banner (§3), and the sheet opens when the user next sends or presses Review, not at launch.

The sheet is never shown again on this library after **Turn on Delu** is confirmed — not for another provider or note, and not when the daily cap is crossed. It is shown again only after a key is removed and a new one is saved, or after **Forget this choice** in Settings › Delu.

### 2.2 Copy

The canonical sheet, with `<Provider>` and `<host>` filled from the provider table in §2.3:

```
[↗]  Before Delu reads

Delu sends part of your draft to <Provider> when it reads.
Nothing is sent until you choose.

your draft → <host> → notes in the margin

Goes to        <Provider> · <host>
               [<upstream line, only for an aggregator>]

What is sent   The paragraphs Delu reads. When it looks for
               contradictions, up to five short passages
               (800 characters each) from earlier notes.

Your key       <key line>

When it reads  [After each paragraph] [Every 5 minutes] [Only when I ask]

──────────────────────────────────────────────────────────────
[ Turn on Delu ]   [ Not now ]

Nothing is sent until you choose. Delu never writes in your text. Asked once: another provider or note never re-asks.

Exact strings:

- **Heading:** `Before Delu reads`
- **Lead:** `Delu sends part of your draft to <Provider> when it reads. Nothing is sent until you choose.`
- **Path:** `your draft → <host> → notes in the margin`, mono 11.5, lower case as written. For an aggregator: `your draft → <host> → <upstream> → notes in the margin`.
- **Goes to label:** `Goes to`
  - Anthropic: `Anthropic · api.anthropic.com`
  - OpenAI: `OpenAI · api.openai.com`
  - Google: `Google · generativelanguage.googleapis.com`
  - DeepSeek: `DeepSeek · api.deepseek.com`
  - OpenRouter: `OpenRouter · openrouter.ai`; upstream line `OpenRouter passes the request to <upstream>.`
  - Vercel AI Gateway: `Vercel AI Gateway · ai-gateway.vercel.sh`; upstream line `The gateway passes the request to <upstream>.`
  - OpenCode Go: `OpenCode Go · opencode.ai`; upstream line `OpenCode Go passes the request to its model provider.`
  - ChatGPT subscription: `OpenAI (ChatGPT) · api.openai.com`; extra line `Signing in uses auth.openai.com.`
- **What is sent label:** `What is sent`
- **What is sent value:** `The paragraphs Delu reads. When it looks for contradictions, up to five short passages (800 characters each) from earlier notes.`
  - Do not add "never your key" here; the key line already says where the key goes. Do not claim "no file names": the earlier-note payload carries a note or block identifier (`crates/delu-reader/src/retrieve.rs:34-44`, `crates/delu-ai/src/prompt.rs:279-288`).
  - **Optional voice row, only when Settings › Voice has "Ask your model which note" on:** label `Voice`, value `When you file a voice note with Ask your model which note on, it sends the words and up to eight note titles.`
  - **Every other path that sends text after this one consent gets a row too** (repo review A09-06; the sheet is built from the paths that are on, `apps/delu-pad/src/delu_consent.rs`):
    - **Relation checks**, shown when the Graph can check relations: label `Relation checks`, value `When you check relations in the Graph, short passages from the two notes of each pair it checks.` (`apps/delu-pad/src/delu_graph/checks.rs`)
    - **Voice titles**, shown when Settings › Voice has a title suggested: label `Voice titles`, value `When it suggests a title for a voice note, it sends the whole transcript.` (`apps/delu-pad/src/voice/assist.rs`)
    - **Decision step**, shown with the reader: the first value above gains `Before it reads, it may send the paragraph and the titles of the notes it would look in.` (the decision gate, `apps/delu-pad/src/delu_reader/glue.rs`)
    - The sheet must not say "only": a path that sends text and is not listed here is a bug in the sheet.
- **Your key label:** `Your key`
  - macOS: `Lives in the macOS Keychain. It goes only to <host>.`
  - Windows: `Lives in Windows Credential Manager. It goes only to <host>.`
  - Linux: `Lives in your system keychain. It goes only to <host>.`
  - Android: `Lives in the Android Keystore. It goes only to <host>.`
  - Web: `Kept in this tab's memory, never in your notes. It goes only to <host>.`
  - ChatGPT: `Signing in keeps the account token in <store>. The access token goes only to api.openai.com.`
- **When it reads label:** `When it reads`; the same three segments as Settings (§4.3). Pre-select the saved cadence; on a new install that is `After each paragraph`. On a held device that has never chosen, the sheet still pre-selects `After each paragraph` because the sheet is the choice; the hold applies until the sheet is confirmed.
- **Primary:** `Turn on Delu`
- **Secondary:** `Not now`
- **Footnote:** `Nothing is sent until you choose. Delu never writes in your text. Asked once: another provider or note never re-asks.`
- The voice row is not shown when voice routing is off. It is a fifth fact, not a second consent; the same `Turn on Delu` answers for it. If the owner prefers one sheet per path, split it into a voice sheet in Settings › Voice; the hold still applies.

Do not add "We value your privacy", "Your data is safe", a shield illustration, a checkbox ("I agree"), a countdown, or a second consent for marketing. The only character allowed is the small outgoing-arrow glyph in a `--paper-3` tile; Delu's face is not on this sheet (the same rule as the voice consent sheet, `DESIGN.md` §11b).

### 2.3 Provider table

| Provider | Host | Upstream line |
|---|---|---|
| Anthropic | `api.anthropic.com` | — |
| OpenAI | `api.openai.com` | — |
| Google | `generativelanguage.googleapis.com` | — |
| DeepSeek | `api.deepseek.com` | — |
| OpenRouter | `openrouter.ai` | `OpenRouter passes the request to <upstream>.` |
| Vercel AI Gateway | `ai-gateway.vercel.sh` | `The gateway passes the request to <upstream>.` |
| OpenCode Go | `opencode.ai` | `OpenCode Go passes the request to its model provider.` |
| ChatGPT subscription | `api.openai.com` | `Signing in uses auth.openai.com.` (shown as `OpenAI (ChatGPT)`) |

`<upstream>` is resolved from the selected model id when it carries a vendor prefix (`anthropic/…`, `openai/…`, `google/…`, `meta-llama/…`), and falls back to `the maker of the model you pick`. Do not invent a vendor name when the id does not carry one.

Mock and the local fake server are excluded from the sheet. A dev-proxy row shows the `Dev` chip and is absent from release builds (§9); in a dev build it borrows its real provider's sheet (the proxy adds the key), so the flow can be exercised without a key. No release surface has one.

### 2.4 Layout

The sheet is one component with three width variants. It is a dialog, not a page and not a popover: it has no arrow, no leader and no anchor to the editor. It opens over Settings when the key is saved there, and over the editor when the first send opens it.

**Desktop, expanded and wide (1000 px and up).** 520 wide, `--raised`, 1 px `--rule-2`, radius 14, the pop shadow, over the flat `--scrim`. Padding 24. Grid for the facts is `96px + rest`, gap 16, rows separated by a `--rule` hairline. It is centred horizontally and sits 96 px from the top of the content area, never lower than 40 % of the viewport. The buttons are 28 high; `Turn on Delu` is the ink-filled primary, `Not now` is the outlined secondary, both on the left with an 8 px gap. The footnote sits under them, 11 mono `--ink-3`.

```
┌──────────────────────────────────────────────────────────────┐
│  ┌────┐  Before Delu reads                                    │
│  │ ↗  │                                                       │
│  └────┘  Delu sends part of your draft to Anthropic when it   │
│          reads. Nothing is sent until you choose.             │
│                                                               │
│  ┌─────────────────────────────────────────────────────────┐  │
│  │ your draft → api.anthropic.com → notes in the margin    │  │
│  └─────────────────────────────────────────────────────────┘  │
│                                                               │
│  Goes to        Anthropic · api.anthropic.com                 │
│  ──────────────────────────────────────────────────────────  │
│  What is sent   The paragraphs Delu reads. When it looks for  │
│                 contradictions, up to five short passages     │
│                 (800 characters each) from earlier notes.     │
│  ──────────────────────────────────────────────────────────  │
│  Your key       Lives in the macOS Keychain. It goes only to  │
│                 api.anthropic.com.                            │
│  ──────────────────────────────────────────────────────────  │
│  When it reads  [ After each paragraph ][ Every 5 minutes ]   │
│                 [ Only when I ask ]                           │
│  ──────────────────────────────────────────────────────────  │
│  [ Turn on Delu ]  [ Not now ]                                │
│  Nothing is sent until you choose. Delu never writes in your  │
│  text.                                                        │
└──────────────────────────────────────────────────────────────┘
```

The "When it reads" segments are 30 high on desktop, 44 on touch. On a 520-wide dialog they fit on one line at 12.5/550; if the labels do not fit in the app's font metrics, drop `Every 5 minutes` to the second row, keep order, and never truncate a label.

**Tablet (600 to 999).** 560 wide, same anatomy, 44-high controls, 16 padding. The grid label column is 104. The sheet is centred with 48 px above it. If the keyboard is up, the visual viewport keeps it 24 px above the keyboard. Portrait and landscape use the same dialog; a tablet does not use a bottom sheet for a decision.

```
                ┌────────────────────────────────────────────┐
                │  [↗]  Before Delu reads                    │
                │  Delu sends part of your draft to ...      │
                │  ┌──────────────────────────────────────┐  │
                │  │ your draft → api.anthropic.com → ... │  │
                │  └──────────────────────────────────────┘  │
                │  Goes to        Anthropic · api.anthropic  │
                │  What is sent   The paragraphs Delu reads  │
                │  ...                                       │
                │  [ Turn on Delu ]  [ Not now ]   44 high   │
                └────────────────────────────────────────────┘
```

**Phone (under 600).** Bottom sheet: full width, `--raised`, top border `--rule-2`, top radius 22, the pop shadow, padding 8 18 plus the bottom safe-area inset. The grab handle is 36 × 5 `--rule-2`. The heading is 17/700. The facts stack: label 12/650 `--ink-3`, value 15/1.45 `--ink-2`, 8 between label and value, 16 between rows. The path line wraps at the arrows and stays mono 11.5. The cadence uses three 48-high radio rows rather than a segmented control (three long labels do not fit across 354 px). The buttons are 48 high, full width, stacked: primary, then secondary. The sheet's content scrolls if the viewport is short; the two buttons stay pinned above the safe area.

```
┌──────────────────────────────────────┐
│                 ▬                    │
│  [↗]  Before Delu reads              │
│                                      │
│  Delu sends part of your draft to    │
│  Anthropic when it reads. Nothing    │
│  is sent until you choose.           │
│                                      │
│  ┌────────────────────────────────┐  │
│  │ your draft → api.anthropic.com │  │
│  │ → notes in the margin          │  │
│  └────────────────────────────────┘  │
│                                      │
│  Goes to                             │
│  Anthropic                           │
│  api.anthropic.com                   │
│                                      │
│  What is sent                        │
│  The paragraphs Delu reads. When it  │
│  looks for contradictions, up to     │
│  five short passages (800 characters │
│  each) from earlier notes.           │
│                                      │
│  Your key                            │
│  Lives in the iPhone Keychain. It    │
│  goes only to api.anthropic.com.     │
│                                      │
│  When it reads                       │
│  ○ After each paragraph             │
│  ○ Every 5 minutes                  │
│  ● Only when I ask                  │
│                                      │
│  [          Turn on Delu          ]  │
│  [             Not now            ]  │
│                                      │
│  Nothing is sent until you choose.   │
│  Delu never writes in your text.     │
└──────────────────────────────────────┘
```

On a phone, use `iPhone Keychain` / `Android Keystore` / `this browser's memory` for the key line. Do not say "macOS Keychain" on a phone. The phone variant may shorten `When it looks for contradictions` to `For contradictions` in the "What is sent" value to save a line; no fact changes.

### 2.5 Tokens and type

No new colour. The `--pv-*` names in the mockup are aliases of existing tokens.

| Part | Token or value |
|---|---|
| Surface | `--raised`; 1 px `--rule-2`; radius 14 desktop and tablet, 22 top on phone |
| Scrim | `--scrim` (flat tint, no blur) |
| Icon tile | 40 × 40, `--paper-3`, radius 10; glyph 20 `--ink-2` |
| Heading | 19/700, -0.02 em, `--ink`; 17/700 on phone |
| Lead | 13.5/1.5 `--ink-2`; 15/1.48 on phone |
| Path | Geist Mono 11.5/1.4 `--ink-3`, `--paper-2`, 1 px `--rule`, radius 6, padding 6 10 |
| Fact label | 12/650 `--ink-3` |
| Fact value | 13/1.45 `--ink-2`; 15/1.45 on phone |
| Provider name | Bricolage 13.5/650 `--ink` |
| Host | Geist Mono 11.5 `--ink-2` |
| Hairline | `--rule`, 1 px |
| Primary button | `--ink` fill, `--paper` text, 28 high (44 tablet, 48 phone), radius 6 (10 on touch) |
| Secondary button | `--raised`, 1 px `--rule-2`, `--ink` text, same heights |
| Footnote | Geist Mono 11/1.4 `--ink-3` |
| Focus ring | 2 px `--focus`, offset 2 |

The primary is ink, not pear. Pear means "yours, here" and belongs to Check me and the writer's highlight; consent is not a highlighter action. Status colours do not appear; there is no green "safe" and no red "danger".

### 2.6 States

| State | What the user sees | What the app does |
|---|---|---|
| Unanswered, first key or send | The sheet over Settings or the editor; no request is running | Holds the request; the surface stays visible behind the scrim |
| `Turn on Delu` with `After each paragraph` | Sheet closes; the cadence control now reads After each paragraph | Confirms the provider; sends the held request once if there was one; automatic reads resume |
| `Turn on Delu` with `Every 5 minutes` | Same; cadence reads Every 5 minutes | Confirms; sends the held request once if there was one; timer resumes |
| `Turn on Delu` with `Only when I ask` | Sheet closes; cadence reads Only when I ask | Confirms; sends the held request once if there was one; no automatic reads |
| `Not now` | Sheet closes; banner and hold remain; status says "Nothing sent" | No consent; drops the held request; no network |
| Esc, scrim click, system back | Same as `Not now` | No consent |
| Provider switched to another remote after consent | No sheet, no hold; the next send goes to the new provider | The once-ever answer covers it |
| Provider key removed | Hold clears; provider reads No key yet | Forgets the once-ever choice |
| Key invalid after a live call | Sheet already confirmed; the call fails; provider reads Not accepted | No retry loop; the key is kept; one sentence says what the provider answered |
| Offline / no network | The sheet still opens; `Turn on Delu` confirms, then the call fails with a normal error | Consent is about destination, not connectivity |
| Mock or local provider | No sheet; Settings says "Nothing leaves this device" | No network |

The sheet has no loading state. It never checks the key before opening; a key that fails is handled after consent by the normal error path, not by a second sheet.

### 2.7 Motion, focus, accessibility

- Entry: 160 ms fade on desktop and tablet; 240 ms rise from the bottom edge on phone, opacity plus the sheet's own height. Exit: 120 ms fade, 160 ms down on phone. Reduced motion: fade only.
- Focus moves to the heading when the sheet opens; Tab cycles inside; Shift+Tab does not leave; Enter activates the primary; Esc equals `Not now`. On close, focus returns to Check me, the cadence control or the element that opened it.
- The sheet is `role="dialog"`, `aria-modal="true"`, labelled by the heading, described by the lead and the four facts. The path line is `aria-hidden` text (it repeats the facts); the facts are a description list (`dl`).
- The buttons have visible text; no icon-only close. On touch, both buttons are at least 48 high and 8 apart.
- The sheet never animates a count, a pulse or a spinner. Nothing moves at rest.

## 3. The hold state

### 3.1 What "held" means

A remote provider has a key, but no once-ever consent answer for this library. Nothing from Delu is sent: no automatic read, no relation check, no voice routing. The reader is not "off"; it is waiting for a choice.

The hold covers the three automatic AI paths:

| Path | Held behavior | Manual path |
|---|---|---|
| Reader | `Cadence::Paragraph` and `FiveMinutes` do not run; `reader.held = "not confirmed"` (`apps/delu-pad/src/delu_reader/glue.rs:698-714`) | Check me opens the sheet, then runs once |
| Relation checks | No automatic proposal run; the graph still builds locally | "Check relations" opens the sheet |
| Voice filing | "Ask your model which note" ranks on the device instead | A filing that explicitly asks the model opens the sheet |

The hold is computed from the provider and the disclosure, not stored as a second cadence. The stored cadence is kept; the hold overrides what runs and what the controls display.

### 3.2 The banner

A single strip at the top of the editor, on the Doc view only. It is the one persistent notice of the hold; it is not a toast, not a badge, not a modal.

Desktop (36 high, `--paper-2`, bottom 1 px `--rule`):

```
┌──────────────────────────────────────────────────────────────────┐
│ Automatic reads are held. No draft leaves this device until you   │
│ choose where it goes.                         [ Review ]    [×]  │
└──────────────────────────────────────────────────────────────────┘
```

- Text 12.5/1.4 `--ink-2`, max 92 characters on one line; it wraps to two lines only under 720 px.
- `Review` is a 24-high outlined button; the close is a 24 × 24 `--ink-3` × with a 44 × 44 hit area on touch.
- The close hides the banner for this session. It returns on the next launch while the hold remains. It is not a permanent dismissal.
- Phone: 56 high, 13.5 text, copy `Automatic reads are held. No draft is sent yet. [Review] [×]`; the full sentence lives in the sheet and Settings.

The banner is not shown on the library, Graph, Settings or a read-only note, and not when the provider has no key, is Mock or is local.

### 3.3 The reader chip and status

| Place | Normal | Held |
|---|---|---|
| Top bar chip (expanded and wide) | `Delu · read to ¶5 · 4 notes` | `Delu · held until you choose` with a 12 px lock glyph before `held` |
| Phone dock pill | `4 notes` / `reading ¶6` | `held` |
| Status bar end | `Delu reads again when you finish a paragraph` | `Delu · no draft sent until you choose` |
| Focus mode footer | `Delu is napping while you focus` | Unchanged; focus mode hides the banner but not the hold |
| Graph status strip | `Delu · 12 connections · 2 proposed` | `Delu · held until you choose` |

Use `held`, not "paused", "blocked", "disabled" or "off". `Held` says the app is waiting for the user, not broken. The word is lower case in mono status text and sentence case in the chip's clause.

### 3.4 The settings control

In Settings › Delu, "When it reads" shows `Only when I ask` selected while held, with a lock glyph in the segment, even if the stored cadence is `After each paragraph`. The hint under the control is:

```
Automatic reads are held. Nothing is sent until you confirm where
your draft goes.                                      [ Review ]
```

Choosing another segment while held opens the sheet instead of changing the cadence. The stored cadence is not lost; the sheet's choice becomes the new stored cadence on confirm. If the user chooses `Not now`, the control returns to `Only when I ask`.

The top bar's cadence menu behaves the same way: `Only when I ask` is checked, and choosing another item opens the sheet. The menu never silently changes a held setting.

### 3.5 Copy rules for the hold

- Say `Nothing is sent` and `until you choose`, not "paused for your safety".
- Name the action: `Review`, `Turn on Delu`, `Not now`.
- Do not show a countdown, a timer or "reads will resume in…".
- Do not say "Delu is off"; the reader still answers Check me after consent.
- Do not use a red dot, a warning triangle or an exclamation mark. The hold is a choice, not an error.

## 4. Settings › Delu

The page keeps its two-column shape (300 + rest, gap 48) on desktop, one column on compact, per `DESIGN.md` §7. The provider list and key stay on the left; the privacy block replaces the old single sentence under the list.

### 4.1 Provider rows and status vocabulary (F27)

The row status is a fact about the key, not a mood. No status colour.

| Situation | Right-hand state | Detail line under the key |
|---|---|---|
| No key | `No key yet` (`--ink-3`) | `No key yet. Paste one, then test it.` |
| Key saved, no live call yet | `Saved, not tested` (`--ink-3`) | `Saved, not tested. A check without a network call cannot tell whether a key works.` |
| Live call succeeded | check glyph + `Connected` (`--ink`) | `Connected. The provider answered.` |
| Live call refused | `Not accepted` (`--ink`) | `The provider refused the key: <status>. It is saved; replace it and try again.` |
| Local server not reached | `Not running` (`--ink-3`) | `Not running. Start it, then test again.` |
| Local server reached | check glyph + `3 models` (`--ink`) | `Found 3 models.` |
| Mock | `Default` | `Canned notes, no network.` |
| Dev-only provider | `Dev` chip | No change; absent in release |

Rules:

- `Connected` requires a successful live request in this run of the app. After a restart a saved key returns to `Saved, not tested` until the next live call. A mock check, a key-shape check or a saved key never earns an earlier `Connected`.
- `Saved, not tested` is the state after paste and before any live call. It is not a warning; it is the truth.
- The word `Key works` is removed from every surface. The audit's mock message (`delu_settings.rs:1977`) becomes `No network call was made, so this key is still untested.`
- A failed live call keeps the key; the user can replace it. Do not clear it automatically.
- On the web, the key is memory-only, so a reload returns the provider to `No key yet`.

### 4.2 The key field and test

| State | Copy |
|---|---|
| Empty | `No key yet. Paste one, then test it.` |
| Saved, untested | `Saved, not tested.` |
| Testing | `Testing…` (text change, no spinner) |
| Live success | `Connected. The provider answered.` |
| Live failure | `The provider refused the key: <status>. It is saved; replace it and try again.` |
| Mock build | `No network call was made, so this key is still untested. Live calls are off in this build.` |
| Local | `Found 3 models.` / `Not running. Start it, then test again.` |

The button label is `Test key` (outline). In a mock build it stays enabled but its result is the mock sentence; it never says the key works. The key field's help line stays under it, 12.5 `--ink-3`.

When a key exists, a `Remove` text button sits beside `Test key`. Pressing it swaps the row for `Remove this key? Delu stops until you add another. [Remove] [Cancel]`. On `Remove`: the key is deleted, the provider's disclosure is forgotten, the state reads `No key yet`, and nothing is sent. The stored cadence is kept but does nothing until a key returns. Removing a key is not an undo toast; the key is gone, and the confirmation is the guard.

### 4.3 When it reads

The segmented control keeps its labels: `After each paragraph`, `Every 5 minutes`, `Only when I ask`. Add one hint line under it, 12/1.4 `--ink-3`, that changes with the selection and the provider:

| Selection | Hint |
|---|---|
| After each paragraph | `Reads when a paragraph settles. Sends the paragraph, and earlier passages when it looks for contradictions, to <host>.` |
| Every 5 minutes | `Reads while you write, at most every 5 minutes. Sends the paragraphs since the last read to <host>.` |
| Only when I ask | `Sends only when you press Check me.` |
| Held | `Automatic reads are held. Nothing is sent until you confirm where your draft goes. [Review]` |
| No key | `No key yet. Nothing is sent.` |
| Mock | `Canned notes. No network.` |
| Local | `Runs on this machine. Nothing leaves this device.` |

The held hint's `Review` is a text button in `--ink`, not a link colour; it opens the sheet. The hint is a sentence, so the row is at least 44 high (48 on touch).

### 4.4 What leaves this device

A flat block in the left column under the provider list on desktop; on compact, after the model field and before "When it reads". It has a section label, a hairline, and four short rows. No card, no box.

```
What leaves this device
──────────────────────────────────────────────────────────────
Delu sends the paragraphs it reads, and up to five short
passages (800 characters each) from earlier notes when it
looks for contradictions.

It goes to Anthropic (api.anthropic.com).

Your key lives in the macOS Keychain and goes only to
api.anthropic.com.

Delu never sends margin notes, highlights, the search index
or the graph.
                                                     [ Network and privacy ]
```

Dynamic copy:

| Provider state | First paragraph |
|---|---|
| Remote, confirmed | `Delu sends the paragraphs it reads, and up to five short passages (800 characters each) from earlier notes when it looks for contradictions.` |
| Remote, held | `Nothing yet. Delu is held until you confirm where your draft goes.` + `[Review]` |
| Remote, no key | `Nothing. Add a key to use a model.` |
| Mock | `Nothing. The mock reader makes no network call.` |
| Local | `Nothing. This model runs on this machine (<address>).` |

The second line is `It goes to <Provider> (<host>).` for remote, `It goes to <address> on this machine.` for local, or omitted for mock/no key. The key line is the platform-specific sentence from §2.2. The last line is always `Delu never sends margin notes, highlights, the search index or the graph.` The text button `Network and privacy` opens the guide (§8).

Do not use the word "drafts" alone. Say "the paragraphs it reads" and "short passages from earlier notes"; those are the two things the prompt actually carries. Do not say "your notes" in the plural: only matched passages from earlier notes go, not the whole library.

### 4.5 Earlier-note search

The row stays under the model field on desktop and is `Desktop app only` on the web (`delu_sync/stub.rs`). It now separates the local search from the network send:

| State | Copy |
|---|---|
| Off | `Downloads a 30 MB model from huggingface.co once, then runs on this device. When it finds an earlier passage, that passage can go with a Delu read to <host>.` |
| Downloading | `Downloading from huggingface.co… 12 MB of 30 MB.` (the number changes at most once a second) |
| Ready | `Ready. Search runs on this device. Matched passages can go with a Delu read to <host>.` |
| Failed | `Could not download from huggingface.co. <reason>` + `[Try again]` |
| Web | `Desktop app only. The browser build does not download the model.` |
| No remote provider | Replace `<host>` with `a model provider`; if Mock/local, `Nothing is sent anywhere.` |

The host is `huggingface.co` for the model; the CDN redirect (`us.aws.cdn.hf.co`) is named in the guide and `network.md`, not in this row. The row must not say "no network" without the second sentence.

### 4.6 What it looks for: contradictions

The `Contradictions with earlier notes` row gets a sub-line, 12/1.4 `--ink-3`, under the label (the row becomes at least 44 high; 48 on touch):

| State | Sub-line |
|---|---|
| On, remote | `Up to 5 short passages (800 characters each) from earlier notes go to <host> with the draft.` |
| Off | `Off. No passages from earlier notes are sent.` |
| On, local | `Runs on this machine. Nothing leaves this device.` |
| On, mock | `Canned notes. No network.` |

This is the F7 fix "under the contradictions kind". It is the one kind whose network payload is larger than the draft, so it says so where the switch is.

## 5. Settings › General › Network and privacy

The group is one flat list of rows, 620 wide, per `DESIGN.md` §7.

```
Network and privacy
──────────────────────────────────────────────────────────────
Download web images                         [ switch ]
Off: no image is downloaded. A note shows a placeholder;
click it to load that one picture. On: pictures shown in a
note are fetched from the address in the note.

Every network path                          [ Read the guide ]
Every path that can reach a network, and the switch that
turns it on.

Telemetry and remote assets
None. No analytics, crash reports, update check, remote
fonts or third-party assets.

Browser storage                             (web only)
Notes are stored in this browser, not encrypted. Clearing
site data erases them. Keep real work in a folder.
```

Copy rules:

- The image switch says `Download web images`, not "Auto-download" and not "offline". Off is the default; one click loads one image. On fetches the images a note shows from the host in the note.
- `Every network path` is a row, not a link in prose; its control is a text button that opens the guide. If the guide note is missing, the button opens the built-in guide in a read-only viewer; it never imports notes into the library (owner decision, 5 Dec 2026).
- `Telemetry and remote assets` has no control. It is a fact row, allowed in Settings because it answers the question the group's name asks. It does not say "we respect your privacy".
- `Browser storage` appears only in the web build. It is the F24 sentence the audit assigns to B8: browser storage is not encrypted, and clearing site data erases it. It is not a settings control; there is no "encrypt" switch in v1.
- Do not add a "Privacy mode" switch. The switches are per path; a master switch would hide which path is on.

## 6. Settings › Sync

The Sync group keeps its rows; the copy names the host and says what leaves.

```
Sync
──────────────────────────────────────────────────────────────
Sync with a remote                           [ switch ]
Off: sync sends nothing. On: after two idle minutes and
when you quit, this folder is sent to the git host you name.

Remote address
[ https://github.com/me/notes.git                     ]
github.com · the host receives this folder, including
.delu/, when sync runs.

Access token
For HTTPS remotes. Sent to github.com over HTTPS. Lives in
the macOS Keychain, never in your notes.       [ Add ]

This device's name
Names the copy kept when two devices change the same words.
Sent with each sync.

Sync now                                     [ Sync now ]
Last synced 2 min ago to github.com.
```

Copy rules:

- `Sync with a remote` says "Off: sync sends nothing" and "the whole folder, including `.delu/`". It is the switch that turns the path on.
- `Remote address` gains a dynamic line under the field: `<host> · the host receives this folder, including .delu/, when sync runs.` Parse the host from the URL; if the field is empty, `No host yet. Nothing is sent.` If the scheme is `http` (only possible before B5's refusal), `Plain http sends your notes and token unencrypted. Use https.`
- `Access token` names `<host>` and says the token is sent there over HTTPS, kept in the keychain. On the web, there is no token row; the stub says `Desktop app only`.
- `This device's name` says it is sent with each sync, so the user knows it is not local-only.
- `Sync now` line: `Last synced 2 min ago to github.com.` / `Not synced yet.` / the failure sentence.
- Add one foot line after the group, 12 `--ink-3`: `Sync copies .delu/ too: margin notes, the relation log and any kept voice transcripts.` This is the sentence F7/F36 require. Do not say "notes only".
- The web stub (`apps/delu-pad/src/delu_sync/stub.rs`) keeps `Desktop app only` and adds `No folder is sent from this tab.`

## 7. Settings › Voice and the cloud speech sheet (B11, F35)

### 7.1 The Settings row

`Speech to text` stays:

```
Speech to text
On the device where the browser or phone can do it. Delu
keeps no recording and never rewrites a word.
                                              on this device
```

`Browser speech service` becomes the named engine. The label and description are dynamic:

| Browser / platform | Row label | Description | Control |
|---|---|---|---|
| Chrome, Chromium | `Chrome's speech (Google)` | `Only when this browser cannot turn speech into text on the device. Your voice goes to Google while you speak; Google's terms apply. Delu keeps no recording.` | `Not used` / `Forget my choice` |
| Safari (macOS, iOS) | `Safari's speech (Apple)` | `Only when this browser cannot turn speech into text on the device. Your voice goes to Apple while you speak; Apple's terms apply. Delu keeps no recording.` | same |
| Other / unknown, including Edge | `This browser's speech service` | `Only when this browser cannot turn speech into text on the device. Your voice goes to its speech service while you speak; its terms apply. Delu keeps no recording.` | same |
| Android native | `This phone's speech service` | `Only when this phone cannot turn speech into text on the device. Your voice may go to the phone maker's service while you speak; its terms apply. Delu keeps no recording.` | same |

Under the group, one line 12 `--ink-3`: `Voice audio goes to the engine above, only while you speak. It never goes to Delu.`

`Keep the recording` stays as it is: off by default, never on the web, and the helper says the recording is deleted when the text is ready. Add `No recording is kept on the web.` to the web helper (it already says the browser gives words but not the recording; keep it and make the first sentence the privacy fact).

### 7.2 The consent sheet copy

The sheet appears only when the engine is cloud, no consent is stored for this browser/device, and the user presses Speak. It names the recipient from the user agent; the copy above the buttons is:

| Engine | Heading | Body |
|---|---|---|
| Chrome | `Use Chrome's speech?` | `Chrome sends your voice to Google to turn it into text. Google's terms apply. Delu keeps no recording.` |
| Safari | `Use Safari's speech?` | `Safari sends your voice to Apple to turn it into text. Apple's terms apply. Delu keeps no recording.` |
| Other | `Use this browser's speech?` | `This browser sends your voice to its speech service to turn it into text. Its terms apply. Delu keeps no recording.` |
| Android | `Use this phone's speech service?` | `This phone's speech service may send your voice to its maker to turn it into text. Their terms apply. Delu keeps no recording.` |

The path line, mono 11.5, lower case:

- Chrome: `your voice → google → text, in this browser`
- Safari: `your voice → apple → text, in this browser`
- Other: `your voice → this browser's speech service → text`
- Android: `your voice → the phone maker → text, on this phone`

Buttons: primary `Use Chrome's speech` / `Use Safari's speech` / `Use this browser's speech` / `Use the phone's speech`; secondary `Not now`. Both are the same height and width on touch; the primary is ink-filled, the secondary outlined. Caption under the buttons: `Remembered for this browser · change it in Settings, Voice` (Android: `Remembered on this phone · change it in Settings, Voice`).

The body does not say "or use your own key": the Groq path is not offered in this build (§7.4). It does not say "you can use on-device speech instead" when the engine is the only one available; the sheet only appears when the browser cannot do it locally. If the browser has local speech, no cloud sheet appears; the first-time explainer says `On this device · no network` and the Speak button works.

### 7.3 Layout

The voice sheet already exists in [design/mockup-voice.html](../../design/mockup-voice.html) (`desktop-consent-cloud`, `phone-consent-cloud`, `phone-consent-android`). Keep that anatomy; this section only fixes the copy and the maker detection.

- Desktop: 440 wide, `--raised`, radius 14, 24 padding, 40 cloud tile, heading 19/700, body 13.5/1.5 `--ink-2`, path well, two 28-high buttons, caption 11 mono. It is a dialog over the flat scrim, not a popover.
- Tablet: 480 wide, buttons 44.
- Phone: bottom sheet, full width, top radius 22, 15 body, 48 buttons full width, bottom safe area; path wraps.
- The cloud icon is `--ink-2` on a `--paper-3` tile. No red, no shield, no Delu face.
- `Not now` is not a link; it is an outlined button of the same size as the primary. The decision is where the audio goes, so both choices stay visible and equally easy to press.

### 7.4 Groq and the network doc

Groq is **planned, not offered**. This build has no Settings › Voice row for Groq; `crates/delu-voice/src/cloud.rs` only describes the request. Do not add a disabled row with a fake key field. In `docs/architecture/network.md`, change the Groq row to:

> **Planned; no Settings row in this build.** When it ships: audio goes to `api.groq.com` with the user's own key, only while the user records with Groq picked. Off by default; the on-device engine stays the default.

If a row ships later, its copy is `Groq (planned)` until the client is wired, then `Groq` with `Audio goes to api.groq.com, with your own key, only while you speak. Delu keeps no recording.` No live row now.

### 7.5 Reserved Windows names (not copy)

F35 also finds that the title path does not refuse `CON`, `NUL`, `PRN`, `AUX`, `COM1`…`COM9`, `LPT1`…`LPT9` with any extension (`crates/delu-voice/src/title.rs:60-76`). This is a functional fix in B11, not a user-facing string. The error, when a reserved name is refused, is one sentence: `That title is a reserved name on Windows. Try another.` No design beyond that.

## 8. Guide and README (F36, plus the F24 sentence)

### 8.1 The guide page

New file: `apps/delu-pad/welcome/Learn/Network and privacy.md`. It is an ordinary welcome note, embedded by `crates/delu-doc/build.rs` and importable from Settings › About (the first launch opens the Demo library now, not the welcome notes). It links only to existing notes: `[[Welcome to Delu Pad]]`, `[[Delu in the margin]]`, `[[Your files]]`. The audit names `apps/delu-pad/shared-mock/guides/`; that directory is not on this tree. The welcome notes under `apps/delu-pad/welcome/` are what the build embeds.

The page sits in the library beside the other guides, and the same note is what Settings opens:

```
Sidebar                         Settings › Delu
Delu Pad Welcome                 ...
  Welcome to Delu Pad            [ Network and privacy ]  ← opens this note
  Learn                          ...
    Delu in the margin
    Markdown basics
    Shortcuts and tips
    Your files
    Network and privacy  ← new
```

Draft:

```markdown
# Network and privacy

Delu Pad has no account, no telemetry and no server of its own. Your notes are plain Markdown files in a folder you own. This page lists every way something can leave your device, what it sends, and the switch that turns it on. If a path is not on this page, the app does not make it.

## The short version

- Nothing leaves the device until you turn it on.
- Delu sends part of your draft to the model provider you pick. A sheet names the provider and the host before the first read.
- Sync sends this folder to the git host you name, including `.delu/`.
- Earlier-note search downloads its model once from huggingface.co, then runs on the device.
- Web images are off by default.
- Voice runs on the device where the browser can do it. Cloud speech is named in its sheet and off until you agree.
- Your key lives in the OS keychain, never in your notes folder. On the web it is kept in the tab's memory.

## Delu

Delu reads the paragraphs you are working on and leaves notes in the margin. When it reads, it sends:

- the paragraphs it reads, with short identifiers for the paragraphs so its notes can point at the right one;
- when it looks for contradictions, up to five short passages (800 characters each) from earlier notes it matches.

It does not send your margin notes or your highlights. Your key goes only to the provider's host; it never goes with the text to a second company.

| You pick | Goes to | Then |
|---|---|---|
| Anthropic | api.anthropic.com | — |
| OpenAI | api.openai.com | — |
| Google | generativelanguage.googleapis.com | — |
| DeepSeek | api.deepseek.com | — |
| OpenRouter | openrouter.ai | the maker of the model you pick |
| Vercel AI Gateway | ai-gateway.vercel.sh | the maker of the model you pick |
| OpenCode Go | opencode.ai | its model provider |
| ChatGPT subscription | api.openai.com | sign-in uses auth.openai.com |
| Ollama, LM Studio | 127.0.0.1 on this machine | nothing leaves the device |

The mock reader makes no network call.

Before the first read, a sheet names the provider and the host and asks when Delu should read. Until you choose, automatic reads wait and Check me opens the sheet. The same hold covers relation checks and the voice filing question "Ask your model which note".

To stop it: Settings › Delu, choose Only when I ask, or pick Mock or a local model. To remove a key, use Remove beside the key field.

## Earlier-note search

"Earlier-note search" finds passages in earlier notes that may contradict the draft. The model (potion-base-8M, about 30 MB, MIT) is downloaded once from huggingface.co, through Hugging Face's CDN (`us.aws.cdn.hf.co`), then runs on this device. No note text is sent to download it. Once it is on, the search runs here; when Delu then looks for contradictions, up to five matched passages go with the draft to the provider above.

## Sync

Sync is off by default. When you turn it on and name a remote, this folder is sent to that git host after two idle minutes and when you quit. The folder includes `.delu/`: margin notes, the relation log and any voice transcripts you chose to keep. The host receives all of it. The access token lives in your system keychain and is sent only to that host, over HTTPS. The web build has no sync in v1.

## Voice

Voice is turned into text on the device where the browser or phone can do it. On the web, Delu keeps no recording. On the desktop and phone, "Keep the recording" is off by default; when it is off, the audio is deleted when the text is ready.

If the browser cannot do speech on the device, it offers its cloud speech service. The sheet names the recipient: Chrome sends audio to Google, Safari to Apple; every other browser is "this browser's speech service". The audio goes there only while you speak, and only after you press Use. Groq is planned and is not offered in this build; when it is, it will use your own key and api.groq.com.

## Web images

Off by default. A note with a remote image shows a placeholder; click it to load that one picture. Turn it on in Settings › General › Network and privacy to load the images a note shows, from the address in the note. The host sees your IP address and the image request, as any web page would.

## Links and web search

Clicking a link opens it in your browser; Delu sends nothing itself. "Web search" sends the selected text to the search engine you picked: Google, Bing, Baidu or DuckDuckGo.

## The web build

The page loads its own files from the site that served it. Your notes are kept in the browser's private file system and IndexedDB; they are not encrypted. Anything running on the same origin can read them. Clearing site data erases them, so keep real work in a folder and export it. The web build has no git sync in v1. A key is kept in the tab's memory, not in storage.

## Keys

Keys live in the macOS Keychain, Windows Credential Manager, the Linux system keychain (Secret Service where one is running) or the Android Keystore. On the web they live in the tab's memory. They are never in a note, a file in the library, an environment variable, a URL or a log line. The development keychain is for development builds only and is never in a release build.

## What never leaves

No account, analytics, crash reports, update check, remote fonts or third-party assets. Logs stay on the device. The AI never writes your text: it reads and comments. The only writes that follow a proposal are your own Confirm (a frontmatter key and a link) and your tap on a suggested voice-note title, which is made of your own words and becomes only the file name.

## How to check

Settings › General › Network and privacy repeats the switches. The repository file `docs/architecture/network.md` lists every host, what it sends and the switch that turns it on; `cargo xtask guard network` fails if a shipped source names a host that is not on the allowlist.

Back to [[Welcome to Delu Pad]]. See also [[Delu in the margin]] and [[Your files]].
```

Adapt the Markdown to the repo's guide voice and keep it under the 32 KB welcome budget. The exact prose can be edited; the facts and the table must stay.

### 8.2 The other guide edits

- `apps/delu-pad/welcome/Welcome to Delu Pad.md`: add to `## Start here`: `- Open [[Network and privacy]] to see every way something can leave your device, and the switch for each one.`
- `apps/delu-pad/welcome/Learn/Delu in the margin.md`: after the paragraph about reading on its own, add: `Before the first read, Delu names the provider and the host and asks when it should read. Until you choose, nothing is sent. When it looks for contradictions, up to five short passages from earlier notes go with the draft.`
- `apps/delu-pad/welcome/Learn/Your files.md`: in the web note, add the F24 sentence: `Browser storage is not encrypted; anything on the same site can read it. Keep real work in a folder.` This is the guide sentence the audit assigns to B8.

### 8.3 README

Add a `## Privacy and network` section after the status paragraph, before `## Platforms`:

```markdown
## Privacy and network

Delu Pad has no account, no telemetry, no crash reporting, no update check and no analytics. Your notes are plain Markdown in a folder you own; keys live in the OS keychain (memory only on the web). Nothing leaves the device unless you turn it on:

- **Delu** sends the paragraphs it reads, and up to five short passages from earlier notes when it looks for contradictions, to the provider you pick. A one-time sheet names the host before the first read.
- **Sync** sends this folder, including `.delu/`, to the git remote you name.
- **Earlier-note search** downloads a 30 MB model once from huggingface.co, then runs on the device; matched passages can travel with a Delu read.
- **Web images** are off by default; a click loads one.
- **Voice** runs on the device where the browser can; cloud speech sends audio to Google (Chrome) or Apple (Safari), and to the browser's own service otherwise, only after a sheet names the maker. Groq is planned, not in this build.
- **Links and web search** open in your browser and send the address or the selected text to the site you chose.

The guide in the app (`Learn/Network and privacy.md`) and `docs/architecture/network.md` list every host and switch. Delu never writes your text.
```

Also change the `?debug` row in the dev table to `?debug (dev builds only)` and add `Release builds ignore it.` to the cell. That is the F14 documentation fix: release builds have no dev options.

### 8.4 `network.md`

Keep the existing table and add or change these rows:

| Path | Host | What it sends | When | Switch |
|---|---|---|---|---|
| Embedding model download (own row) | `huggingface.co`, then `us.aws.cdn.hf.co` | a GET of `model.safetensors` and `vocab.txt`, pinned by commit and SHA-256; no identifier, no note text | once, when Search by meaning is turned on | Yes |
| Web search | `google.com`, `bing.com`, `baidu.com`, `duckduckgo.com` (one, per the setting) | the selected text, in a browser search URL | when the user picks Web search | Yes: a click |
| Browser cloud speech (not an app call) | Google (Chrome), Apple (Safari); every other browser's speech service, named only as "this browser's speech service"; the exact endpoint is the browser's | the audio of one voice note, while the user speaks | after the consent sheet, only while speaking | Yes: the sheet |
| Groq voice | `api.groq.com` | audio, language, model, key | **planned; not in this build** | — |

Also add a sentence under the table: `Browser speech is the browser's own network call, not the app's: it goes through the browser's speech stack. The app's only part is the sheet that names the recipient and stores the answer.` Update the audited date to 5 Dec 2026 and keep the "Last checked" line current.

## 9. Developer options (F14)

`?debug` and the dev providers are development-only. A release web build shows no `Dev` row, no local fake server, no "via dev proxy" provider, and ignores `?debug`. The README row says `dev builds only`; the release page has no dev copy.

- In dev builds, the dev rows keep the `Dev` chip and the label `Local fake server (dev)` / `<Provider> via dev proxy`.
- In release, `Provider::listed(false)` already hides `LocalFake`; the `?debug` flag must not turn it back on. The gate is compiled, not runtime: `dev-seed` / `dev-proxy` features, per D6.
- In dev builds the dev-proxy rows borrow their real provider's sheet, since the proxy adds the key; that is how QA exercises the flow without a key. Release builds have neither the rows nor that path.
- No privacy copy is needed for a surface that does not ship. The only visible change is the absence of the rows.
- If a release user opens a shared `?debug` link, nothing happens: the URL param is ignored, and the provider list is the normal one.

## 10. Finding map

| Finding | Surface that resolves it | Acceptance |
|---|---|---|
| **F6** no per-provider disclosure before text leaves; automatic reads start with a key | §2 consent sheet; §3 hold; §4.4 privacy block; §4.3 held hint | Saving a key sends nothing; it opens the sheet, and a key that predates the design opens it on the next send; no request is made before confirm; the sheet names host and upstream; `Not now` sends nothing |
| **F7** copy understates earlier-note passages, image switch, model host, sync host | §4.4, §4.5, §4.6, §5, §6; §8 guide | The Delu page says "paragraphs it reads" and "up to five short passages"; the contradictions row says it; the image switch says "no image downloads"; the model row names huggingface.co; sync names the host and `.delu/` |
| **F14** `?debug` in release | §9 | A release web build has no dev rows and ignores `?debug`; README says dev builds only |
| **F27** mock "Connected"/"Key works" | §4.1, §4.2 | No surface says Connected or Key works without a successful live call; saved keys read Saved, not tested |
| **F36** no privacy page, `network.md` drift | §8 guide, README, `network.md` rows | The guide exists and is linked from Settings and Welcome; README has the section; `network.md` has the CDN, search and browser-speech rows and Groq is planned |
| **F35** voice sheet generic; Groq reads live; reserved names | §7.1–§7.5 | Chrome says Google, Safari says Apple, every other browser keeps the generic sentence; the Groq row is gone/planned; `CON`/`NUL` are refused with one sentence |
| **F24** web storage is not encrypted (guide sentence assigned to B8) | §5 Browser storage row; §8.1 guide "The web build"; §8.2 `Your files.md` | The web build says storage is not encrypted and clearing site data erases it |
| **D2** disclosure design | §0, §2, §3 | One sheet asked once ever per library; automatic reads, relation checks and voice routing held until answered; the sheet includes the cadence choice |

## 11. Files the dev batch changes

B8 (F6, F7, F14, F27, F36):

| File | Change |
|---|---|
| `apps/delu-pad/src/delu_settings.rs` | `Provider::host` / upstream metadata; consent sheet trigger; provider status vocabulary; key test result copy; key removal and its confirmation; "What leaves this device" block; cadence hints; contradictions sub-line; `?debug` gating; the read-only guide viewer |
| `apps/delu-pad/src/delu_consent.rs` | The sheet, its focus and keys, the hold's hand-off to a held request, the banner, and the read-only guide note's trigger |
| `apps/delu-pad/src/settings.rs` | Network and privacy rows (image copy, guide row, telemetry fact, browser storage on web); guide open/import button |
| `apps/delu-pad/src/delu_sync/ui.rs` | Sync copy: switch, host line, token host, device-name line, `.delu/` foot line; earlier-note search row copy |
| `apps/delu-pad/src/delu_sync/stub.rs` | Web sync stub: "No folder is sent from this tab"; earlier-note search web copy |
| `apps/delu-pad/src/delu_reader/glue.rs` | Held gate for automatic reads, relation checks and voice routing; held status string |
| `apps/delu-pad/src/delu_reader/state.rs` | Held state/field if the existing `held: &'static str` is not enough; disclosure lookup |
| `apps/delu-pad/src/delu_shell.rs` | Top-bar chip, status bar, phone dock and cadence menu held copy |
| `apps/delu-pad/welcome/Learn/Network and privacy.md` | New guide page (§8.1) |
| `apps/delu-pad/welcome/Welcome to Delu Pad.md` | Link to the new guide |
| `apps/delu-pad/welcome/Learn/Delu in the margin.md` | One disclosure paragraph |
| `apps/delu-pad/welcome/Learn/Your files.md` | Web storage sentence (F24) |
| `README.md` | Privacy and network section; `?debug` row marked dev-only |
| `docs/architecture/network.md` | CDN row, web-search rows, browser-speech row, Groq planned, date |

B11 (F35):

| File | Change |
|---|---|
| `apps/delu-pad/src/voice/ui.rs` | Consent sheet heading, body, path, buttons and caption; maker detection call |
| `apps/delu-pad/src/voice/maker.rs` | User-agent maker detection (`Chrome` → Google, `Safari` → Apple, every other browser generic) |
| `apps/delu-pad/src/voice/page.rs` | Settings › Voice row label and description, dynamic maker; "it never goes to Delu" line |
| `crates/delu-voice/src/title.rs` | Refuse Windows reserved device names; the one-sentence error |
| `docs/architecture/network.md` | Shared with B8: Groq planned, browser speech row |

Design artifacts added by this batch, not by dev:

- `docs/design/privacy-ux.md` (this page)
- `design/mockup-privacy.html` (frames for the sheet, hold, settings, voice and status vocabulary)

The mockup is a static board, not a built page and not part of the web build. It loads the same Google Fonts as the other mockups for the design review; no app asset points at it. Open it in the Orca browser; each section is a frame.

This design batch needs no build. The dev batch's checks are the existing render tests (`apps/delu-pad/src/app/render_tests.rs`, `delu_settings.rs` tests, `delu_sync` tests), plus targeted tests for "no send before confirm" and the status vocabulary. The guide's Markdown is checked by `crates/delu-doc/src/welcome.rs` (links resolve, no dead targets, under 32 KB).

## 12. Decided (owner, 5 Dec 2026)

1. **The sheet's cadence default: decided as written.** The sheet pre-selects the saved cadence (Paragraph on a new install), so confirming `Turn on Delu` is a choice about cadence as well as destination.
2. **Aggregator upstream naming: decided.** Resolve the upstream vendor from the model id prefix, and fall back to "the maker of the model you pick". No bundled vendor table for now.
3. **Groq: decided.** Leave it out of Settings and mark it planned in `network.md`.
4. **Consent scope: decided.** One sheet and one hold cover the reader, the relation checks and the voice routing.
5. **Upgrade: decided.** Implement the migration as designed. There is no modal at launch, and no text is sent until the user chooses.
6. **A missing guide note: decided.** Show the guide in a read-only viewer. Never import notes into the user's library to show the guide.
7. **Speech services: decided.** Name the maker only for Chrome (Google) and Safari (Apple). Every other browser gets "this browser's speech service".
