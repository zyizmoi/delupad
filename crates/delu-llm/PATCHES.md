# rig-core: what we work around, and the change we would propose

delu-llm pins rig-core exactly (`=0.47.2`). **We carry no patch to rig and vendor nothing**:
rig's transport is a trait (`HttpClientExt`), so the three caching gaps from
`docs/research/research-harness-spike.md` are closed in our own transport wrapper
(`src/transport.rs`, `src/wire.rs`) by rewriting the finished JSON body before it leaves.
If that ever stops being enough, the fallback is to vendor rig-core under `vendor/rig-core`
and wire it with `[patch.crates-io]`; the proposed change below is what that patch would be.
Nothing has been sent upstream; whether to open an issue or PR is the owner's decision.

## Workarounds in place (all covered by `tests/scenarios.rs`, 32 scenarios)

| Gap in rig 0.47.2 | What the wire carried | What we do instead |
|---|---|---|
| Anthropic: a request-wide cache lifetime adds a **third, top-level `cache_control`** besides the per-block marks | 3 of the 4 breakpoints used; the top-level one caches the volatile tail at the 1h write price on every call | `wire::Rewrite` removes every `cache_control` rig wrote and puts exactly ours on the system block and on the note part |
| OpenRouter and gateways: `CachePoint`s are not applied to the Chat Completions body; only one top-level mark is sent | the cache entry lands on the tail, not the note | per-block `cache_control` on the same two blocks, for Anthropic models (`anthropic/*`, `*claude*`); every mark is dropped for other models, which cache automatically |
| One `CacheRetention` for the whole request, so TTL cannot differ per breakpoint | all marks share one TTL | each mark gets its own TTL (`1h`, or none for the 5 minute default) from our `CompletionRequest` |
| OpenRouter: no `provider.require_parameters` | a routed upstream may silently drop `response_format` or `reasoning` | the hook sets `provider.require_parameters = true` |
| No Vercel AI Gateway dialect (rig refuses `reasoning` for an unknown gateway) | | the OpenRouter request shape under the gateway base URL |
| `providers::chatgpt` uses `chatgpt.com/backend-api/codex`, its own client id and env variables | | not used: rig's plain OpenAI Responses provider with our bearer and `store: false` |
| `from_env*`, `Catalog::connect` read env variables | | never called; `plan::tests::no_env_and_no_rig_chatgpt` scans our sources for them |
| reqwest default TLS is aws-lc | | reqwest `rustls-no-provider` plus rustls `ring`; bundled Mozilla roots on Android (no JNI handle for the platform verifier) |

## Proposed upstream change (for the owner to file, or not)

**Title:** Explicit cache points should carry their own TTL and reach every chat dialect.

**Problem.** `CompletionRequest::cache(CacheRetention)` sets one lifetime for the request, and the
Anthropic wire also emits a top-level `cache_control` next to the per-block marks that
`cache_points` produce. Callers who place explicit breakpoints (system prompt, then a stable
document, then a volatile tail) therefore pay for an extra write of the tail. For
OpenRouter-style chat dialects `cache_points` are ignored and a single top-level mark is sent.

**Proposal.**
1. Add `ttl: Option<CacheRetention>` to `CachePoint` (or make `CachePoint` a struct with a
   `retention` field); a point without one inherits the request's retention.
2. When the request has explicit `cache_points`, do not emit the automatic top-level marker
   (Anthropic wire). Keep it for requests that only call `.cache(..)`.
3. In the OpenAI chat wire, when the dialect's cache option mapping is `cache_control` (OpenRouter,
   Vercel AI Gateway), write the marks onto the content blocks the points name, as the Anthropic
   wire does, in the shape `{"type":"ephemeral","ttl":"1h"}`.
4. Expose `Dialect::gateway(..)` option mappings (`cache`, `reasoning`) as public builders, so a
   gateway such as the Vercel AI Gateway does not need to borrow OpenRouter's dialect.
5. Add `provider.require_parameters` as a typed OpenRouter option.
6. Expose the Anthropic `usage.cache_creation` split on the portable `Usage`, not only on
   `AnthropicExtras`.

**Test that would prove it.** The body of an Anthropic request with two explicit points of
different TTLs contains exactly two `cache_control` objects, one per named block, with those TTLs.

## When rig is upgraded

1. Bump the three `=0.47.x` pins together (`rig-core`, `rig-reqwest`; `rig-http` follows).
2. Run `cargo test -p delu-llm`. A gap closed upstream shows up as redundant work, not a failure;
   a rig change that moves a body field shows up in `tests/scenarios.rs`.
3. Read `CHANGELOG.md` of rig for `[**breaking**]` items touching `providers::openai::wire`,
   `providers::anthropic`, `completion::Usage` and `http_client`; those are the surfaces we use.
4. If upstream applies the proposal above, delete `src/wire.rs` and the `rewrite` plumbing.
