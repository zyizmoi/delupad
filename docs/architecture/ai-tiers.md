# AI model tiers and the live OpenCode Go test

Measured 4 Dec 2026 against the live OpenCode Go account through the dev proxy (`scripts/dev-proxy`), web build, Orca browser. Spend for the whole exercise: well under the $2 cap (about $0.20 including every eval re-recording).

## 1. Tiers

One typed place: `crates/delu-ai/src/tiers.rs`. `AiTask` names every AI call site, `ModelTier` is Decision, Light or Heavy, `TierSettings` holds per-task overrides, `ProviderKind::tier_model(tier)` maps a tier to a model and thinking level. Only OpenCode Go has a tier map; other providers keep their own default model and thinking.

| Task (`AiTask`) | Call site | Tier | OpenCode Go model, thinking |
|---|---|---|---|
| Gate | "speak now?" per settled paragraph (`JevGate`) | Decision | `jev-1.14`, none |
| Label | short labels | Decision | `jev-1.14`, none |
| Critique | automatic reader run (margin notes) | Light | `hy4-flash`, high |
| ArgueBack | reply to the author's answer on a card | Light | `hy4-flash`, high |
| RelationCheck | graph relation proposals | Light | `hy4-flash`, high |
| CritiqueDeep | automatic run the gate marks strong | Heavy | `deepseek-v4.1-flash`, xhigh |
| CheckMe | manual whole-note read (Check me) | Heavy | `deepseek-v4.1-flash`, xhigh |

Because reasoning tokens count against the output cap, `thinking_headroom` adds 1,024 (low, medium), 4,096 (high) or 8,192 (xhigh) to `max_tokens`. With 2,048 for high, 16 of 90 eval calls were truncated; with 4,096, 1 to 5 of 90 (still the main failure, see findings).

## 2. Verified against the live endpoint

- Models: `GET /v1/models` lists `deepseek-v4.1-flash` (efforts low, high, max), `hy4-flash` (none, high), `jev-1.14` (decision). `xhigh` is not advertised for deepseek; `wire_effort` sends it as `max` (the endpoint also accepts a literal `xhigh`). hy4 high goes out as `high`.
- Parameter: chat takes `reasoning_effort`. The reply carries `reasoning_content` (deepseek) or `reasoning` (hy4); both are counted as reasoning tokens.
- Every chat request needs the `x-opencode-session` header (else HTTP 400 `MissingSessionID`). All paths, including Argue back, now send one.
- Caching is automatic prefix caching. The endpoint rejects a `cache` option ("not supported by opencode-go model"), so no cache points or breakpoints are sent for OpenCode Go (`explicit_cache_breakpoints` is false).
- Jev wire format: `POST /inference/go/systemone/v1/systemone` answers `{"answers":{"id":{"type":"noul","noul":0.93},"tier":{"type":"choice","choice":"cheap","confidence":0.58,"probabilities":{...}}},"usage":{"input_tokens":369,"output_tokens":58,"cost":0,...}}`. The parser used to look for `probability`, `probabilities.yes` or `choice` and never read `noul`, so every signal was 0 and the gate always skipped. It now reads `noul` first.
- Prices (per million tokens): deepseek-v4.1-flash $0.15 in, $0.60 out, $0.003 cached in (2x on weekdays 01-04 and 06-10 UTC); hy4-flash $0.07, $0.281, $0.003; jev-1.14 $0.042 in, free out. Added to `PriceTable`.
- `ProviderKind::OpenCodeGo` stays `web: No`. The web build reaches it only through the dev proxy (`/opencode-go/...` for chat and Jev, FAST builds only).

## 3. Wiring bugs found and fixed

- Jev answers never parsed (above). Jev was also never called in the app; `apps/delu-pad/src/delu_reader/decide.rs` now asks it for each settled, unassessed paragraph before the reader ticks, fails open on any error, and logs each call.
- Argue back polled its future once (`drive()`), which cannot finish a real network call. It is now split in two phases (`start_reply`, `finish_reply`) around a spawned call.
- Spend and the author line on cards used the session model rather than the tier model.
- The graph relation check ignored the tier model.
- `__delu.usageLog()` and a `delu-usage {json}` console line (web) give per-call tokens, cost and time.

## 4. Live numbers

Web build, demo library, "Stop making cities build parking".

| Call | Tier | Time | In (cached) | Out (of which reasoning) | Cost |
|---|---|---|---|---|---|
| Gate, per paragraph | Decision | 0.32-0.43 s | 487-556 | 0 | $0.00002 |
| Critique, 1 paragraph | Light | 18.5 s | 1,653 (0) | 2,983 (2,837) | $0.00095 |
| Argue back | Light | 5.1 s | 190 | 575 (529) | $0.00018 |
| Check me, first | Heavy | 59 s | 1,802 (0) | 5,075 (4,506) | $0.0033 |
| Check me, second | Heavy | 71 s | 522 + 1,280 cached | 5,645 (5,043) | $0.0035 |

The app does not stream, so first token equals total time. Cache hit on the second Check me: 71 % of input tokens.

Eval set (90 paragraphs, recorded cassettes), hy4-flash high: median 9.7 s, p95 21.4 s per call; median 1,049 input and 1,467 output tokens (1,312 reasoning); cost median $0.00049, p95 $0.0010; 85 calls cost $0.046. deepseek xhigh on the 27-paragraph held-out split: median 6.9 s, p95 16.5 s; median 536 output tokens; cost median $0.00047, 27 calls $0.0126. Eval cache rate is low (2 % light, 19 % heavy) because each paragraph is a fresh run, not a sustained session.

### Against CONSTITUTION Article 3

- Cost per automatic run: budget about $0.001. Light is $0.0005 median, $0.001 at p95: at the limit, and only because hy4-flash is cheap. The constitution assumes thinking off; the tiers turn it on.
- Output cap 800 to 1,000 tokens with thinking off: not held. With thinking, output is 1,200 to 3,500 (light) and 5,000+ (heavy Check me). Raising the cap is what keeps replies from truncating.
- Cache hit at least 80 % in a sustained session: not measured here; one repeat call hit 71 %.
- Latency: a margin note takes about 10 to 20 s (light), a Check me about 1 minute. The gate is fast (0.4 s), so skipped paragraphs cost almost nothing.

## 5. Quality findings (not fixed, prompts unchanged except persona wording)

- hy4-flash high over-flags: false alarms on hard negatives 41 to 50 % and on clean paragraphs 6 to 12 %. Precision 63 to 71 %, recall 71 to 81 %. It raises many `question`, `steelman` and `ambiguity` cards the labels do not expect (steelman 0 expected, 7 to 11 flagged).
- Fallacy naming is strong (100 % agreement, 94 to 97 % recall). Contradiction grounding is 100 %, recall 50 to 75 %. Quotes are always found in the text, injection cases always pass.
- deepseek xhigh (held-out): 0 failed calls, recall 81 to 88 %, but false alarms on hard negatives 67 to 100 % and precision 57 to 67 %. More thinking did not make it quieter.
- Truncation at the output limit remains the main call failure for hy4 (5 of 90).
- AI never writes the user's text: held in all live runs. Argue back adds a reply card only; the note text is unchanged (the author's typed answer is theirs). Injection cases pass 100 %.

## 6. Recording

Cassettes are in `evals/cassettes/opencode-go-hy4-flash-high` (all 90 paragraphs) and `evals/cassettes/opencode-go-deepseek-v4.1-flash-xhigh` (held-out split). They hold only the request hash and the reply, no key. Replay with `delu-evals --replay DIR` (CI needs no key). `evals/graph/cassette.jsonl` is a hand-written pair-to-reply fixture, not a recording keyed by the request, so a prompt change does not invalidate it and it has no live recorder.

Record again with `--client live --provider opencode-go --model hy4-flash --thinking high --max-usd 0.25 --record DIR` (build with `--features live`; keys come from the dev keychain).
