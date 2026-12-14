# AI model tiers and the live OpenCode Go test

Measured 4 Dec 2026 against the live OpenCode Go account through the dev proxy (`scripts/dev-proxy`), web build, Orca browser. Spend for the whole exercise: well under the $2 cap (about $0.20 including every eval re-recording).

## 1. Tiers

One typed place: `crates/delu-ai/src/tiers.rs`. `AiTask` names every AI call site, `ModelTier` is Decision, Light or Heavy, `TierSettings` holds per-task overrides, `ProviderKind::tier_model(tier)` maps a tier to a model and thinking level. Only OpenCode Go has a tier map; other providers keep their own default model and thinking.

| Task (`AiTask`) | Call site | Tier | OpenCode Go model, thinking |
|---|---|---|---|
| Gate | "speak now?" per settled paragraph (`JevGate`) | Decision | `jev-1.14`, none |
| Label | short labels | Decision | `jev-1.14`, none |
| Critique | automatic reader run (margin notes) | Light | `deepseek-v4.1-flash`, low |
| ArgueBack | reply to the author's answer on a card | Light | `deepseek-v4.1-flash`, low |
| RelationCheck | graph relation proposals | Light | `deepseek-v4.1-flash`, low |
| CheckMe | manual whole-note read (Check me) | Heavy | `deepseek-v4.1-flash`, high |

The model the user picked in Settings is the model the Heavy and Light tiers run, at the tier's effort, on the author's own key and on the built-in key alike (owner decision, 15 Dec 2026, superseding the fixed rows for picked models). The table above is the no-pick default. When the request runs on the built-in key the owner allowed to be embedded in alpha builds — a personal build's baked key, or the dev proxy's keychain key — and no model was picked, the Heavy and Light tiers instead run `muse-ember-1.1-free` at `high` over the Responses API (owner decision, 13 Dec 2026; the model list offers this model only there). The Decision tier stays on `jev-1.14` either way. Beta builds carry no embedded key, so they keep the table above too. The app passes that fact to `ProviderKind::tier_model_for(tier, chosen, builtin_key)`; `delu-ai` itself never reads a key. If the free model is refused at the model level (404/403/model-not-found), that one call retries on `deepseek-v4.1-flash`; the reply names the fallback model, so the card meta line, the spend ledger and the usage log show the model that actually answered.

Because reasoning tokens count against the output cap, `thinking_headroom` adds 1,024 (low, medium), 6,144 (high) or 8,192 (xhigh) to `max_tokens`. With 2,048 for high, 16 of 90 eval calls were truncated; with 4,096, 1 to 5 of 90 (the main failure of hy4-flash at high). High went to 6,144 on 4 Dec 2026.

**Changes of 4 Dec 2026 (owner decisions, after the quality plan, `docs/plans/ai-quality-latency.md`).**
- The light tier is `deepseek-v4.1-flash` at low effort, replacing `hy4-flash` at high. It is the same model as the heavy tier, so both share one cache prefix family. `hy4-flash` stays priced and known to `wire_effort`.
- There is no automatic "deep" critique. `AiTask::CritiqueDeep`, the gate's tier question and signal, `Tier`, `allow_strong` and `strong_threshold` are gone. The heavy tier runs only through Check me.
- Steelman never runs automatically (`delu_ai::automatic_kinds` strips it in the engine, and the gate does not ask for it). It stays in Check me and Argue back.
- `contradiction` is requested on an automatic run whenever retrieval put an earlier note in the prompt (`RunPlan::request_contradiction`), because the decision model cannot see earlier notes.
- Gate v2 (`JevGate`): run only when `claim >= 0.6` and one of causal, overgeneralisation, opposing view or the new ambiguous-term question reaches 0.5. A claim alone opens nothing.
- `TierModel::min_severity_auto` is a per-model severity cut-off for automatic runs (`RunPlan::min_severity_auto`, applied in `postprocess`). The light tier's value is the constant `LIGHT_MIN_SEVERITY` in `tiers.rs`; Check me ignores it.

## 2. Verified against the live endpoint

- Models: `GET /v1/models` lists `deepseek-v4.1-flash` (efforts low, high, max), `hy4-flash` (none, high), `jev-1.14` (decision). `xhigh` is not advertised for deepseek; `wire_effort` sends it as `max` (the endpoint also accepts a literal `xhigh`). hy4 high goes out as `high`. Checked again 13 Dec 2026: `muse-ember-1.1-free` (Muse Ember 1.1, canonical `meta/muse-ember-1.1`) lists minimal, low, medium, high, xhigh, max, and is free for a limited time.
- Responses wire for `muse-ember-1.1-free` (13 Dec 2026): its listing has `"api": {"responses": ...}` and `recommended_api: "responses"`, with no chat-completions entry, so `delu-llm` sends this model to `/openai/v1/responses` with `reasoning.effort` (rig has no Responses option mapping for the OpenCode Go dialect, so the effort travels as extra params, as the chat path already sends `reasoning_effort`); every other OpenCode Go model keeps Chat Completions. One capped live call (`max_output_tokens` 64, `reasoning.effort: high`, session header) answered HTTP 200 with the model echoed as `muse-ember-1.1-free` (status incomplete only because the 64-token cap was spent thinking; the app's high headroom is 6,144). Mock scenarios pin the path, effort nesting and session header, and the deepseek retry.
- Parameter: chat takes `reasoning_effort`. The reply carries `reasoning_content` (deepseek) or `reasoning` (hy4); both are counted as reasoning tokens.
- Every chat request needs the `x-opencode-session` header (else HTTP 400 `MissingSessionID`). All paths, including Argue back, now send one.
- Caching is automatic prefix caching. The endpoint rejects a `cache` option ("not supported by opencode-go model"), so no cache points or breakpoints are sent for OpenCode Go (`explicit_cache_breakpoints` is false).
- Jev wire format: `POST /inference/go/systemone/v1/systemone` answers `{"answers":{"id":{"type":"noul","noul":0.93},"tier":{"type":"choice","choice":"cheap","confidence":0.58,"probabilities":{...}}},"usage":{"input_tokens":369,"output_tokens":58,"cost":0,...}}`. The parser used to look for `probability`, `probabilities.yes` or `choice` and never read `noul`, so every signal was 0 and the gate always skipped. It now reads `noul` first.
- Prices (per million tokens): deepseek-v4.1-flash $0.15 in, $0.60 out, $0.003 cached in (2x on weekdays 01-04 and 06-10 UTC); hy4-flash $0.07, $0.281, $0.003; jev-1.14 $0.042 in, free out; muse-ember-1.1-free $0 in and out (13 Dec 2026). Added to `PriceTable`.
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

Cassettes are in `evals/cassettes/opencode-go-deepseek-v4.1-flash-low` (the light tier, 55 gated paragraphs), `evals/cassettes/opencode-go-hy4-flash-high` (the former light tier, 55 gated paragraphs, 6,144 headroom) and `evals/cassettes/jev-gate-v2` (the 90 decision answers). They hold only the request key and the reply, no key. The cassettes of 4 Dec 2026 before the quality pass (hy4 high on all 90, deepseek xhigh on held_out) were recorded with the old prompt and are gone from the tree (they are in git history). Replay with `delu-evals --replay DIR`, and add `--app --gate jev --jev-replay evals/cassettes/jev-gate-v2` to score what the app does (see `evals/README.md`).

Record again with `--client live --provider opencode-go --model deepseek-v4.1-flash --thinking low --app --gate jev --jev-record DIR --record DIR --max-usd 0.10` (build with `--features live`; keys come from the dev keychain).

## 7. The quality pass of 4 Dec 2026 (P0 of `docs/plans/ai-quality-latency.md`)

All 90 paragraphs; "before" is the old gate and prompt and the raw reply (the old eval), "after" is gate v2, the new prompt, and the app's post-processing (`--app --gate jev`). Dev has 63 paragraphs and held_out 27.

| deepseek-v4.1-flash low | precision | recall | hard-neg. false alarms | clean false alarms |
|---|---|---|---|---|
| before, all | 60.9 % | 80.8 % | 58.3 % | 0 % |
| after, all | 82.6 % | 73.1 % | 16.7 % | 0 % |
| before, dev | 64.4 % | 80.6 % | 55.6 % | 0 % |
| after, dev | 84.4 % | 75.0 % | 22.2 % | 0 % |
| before, held_out | 54.2 % | 81.2 % | 66.7 % | 0 % |
| after, held_out | 78.6 % | 68.8 % | 0 % | 0 % |

For the former light model, hy4-flash high: before (all) 63 % / 71 % / 50 % / 13 %, after (all) 87.0 % / 76.9 % / 33.3 % / 0 %, with 0 of 55 replies truncated at 6,144 tokens of headroom (5 of 90 at 4,096). Its median call took 11.9 s against 4.4 s for deepseek low.

The gate (deepseek and hy4 runs share one set of decision answers): planted 32 of 32 pass, clean 0 of 16, hard negatives 6 of 12, subtle 10 of 12, contradiction 6 of 8, injection 1 of 10. Every contradiction paragraph that passed asked for `contradiction` (6 of 6); the two the gate stopped never reach the reader.

The per-model severity cut-off for deepseek low stays at `minor` (no cut-off): with the new prompt its verdicts are major 29 right and 4 wrong, moderate 8 right, 2 acceptable and 4 wrong, minor 1 right. A cut-off at `moderate` would take precision to 88 % and recall to 56 %, below the 60 % bar. Change `LIGHT_MIN_SEVERITY` in `tiers.rs` to move it.

Cost, time and tokens per reader call (deepseek low, live): median 4.4 s and p95 6.8 s after, 5.0 s and 9.4 s before; median 271 output tokens (p95 406) after against 292 (p95 617) before; reasoning median 117 against 155. Input grew from 1,068 to 1,171 tokens per call (the severity guide, in the cached prefix). 55 reader calls instead of 88 on the same 90 paragraphs (the gate stops 39 %). The decision calls cost $0.0016 for 90 (list price). Per-call dollar costs of the two runs are not comparable: the before run read the prompt from cache and the after run, with a changed prefix, did not.

### Check me's thinking level (whole-note eval, owner decision)

Check me moved from xhigh to high. The whole-note eval (`delu-evals --notes 8 --per-note 8`) sends each note of eight mixed paragraphs as one manual request and scores every paragraph with the usual scorer. Live, deepseek-v4.1-flash, 64 paragraphs (no earlier-note cases), the three levels run in parallel, so times are wall time under shared load:

| Level | Precision | Recall | Hard-negative false alarms | Output tokens | Cost (8 notes) | Time (per note) |
|---|---|---|---|---|---|---|
| low | 74.1% | 71.4% | 30% | 9,121 | $0.0067 | 110 s (14 s) |
| high | 77.8% | 75.0% | 30% | 10,748 | $0.0081 | 128 s (16 s) |
| xhigh | 85.0% | 60.7% | 20% | 13,970 | $0.0102 | 162 s (20 s) |

A note costs about $0.001 at every level, under the $0.005 and 6,000-token budgets. xhigh buys precision by flagging less (fallacy recall 75% against 94% at high), for 26% more cost and 25% more time than high; high has the best precision and recall balance. The per-kind rows for evidence_gap, question and counterpoint rest on one to three cases each and are noise. An easier mix (the file's first 48 paragraphs, planted and clean only) scored 97 to 100% at every level and hides these differences. Details: `docs/plans/ai-quality-latency.md` section 1.9.
