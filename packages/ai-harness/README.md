# @delu/ai-harness

One host-neutral JavaScript module that runs a Delu critique request through the Vercel AI SDK. The same bundle runs in the browser (web build, called through wasm-bindgen) and in an embedded JS engine on native. It uses only standard web APIs (`fetch`, `Headers`, `URL`, `TextEncoder`, `AbortController`) and no Node APIs. The host injects `fetch`.

The Rust side stays the boundary: `delu_ai::LlmClient` takes a `CompletionRequest` and returns a `CompletionResponse` with `Usage`. This module is what implements that trait on every platform. Prompt layout, schema validation, cost and gating all stay in Rust (`crates/delu-ai`).

## Entry point (the contract)

```ts
// src/index.ts
export function run(requestJson: string, host: HarnessHost): Promise<string>;

export interface HarnessHost {
  /** Required. A WHATWG-compatible fetch. The module never touches globalThis.fetch. */
  fetch: typeof fetch;
  /** True in the browser build: adds the Anthropic browser-access header and refuses providers that cannot run there. Default false. */
  web?: boolean;
}
```

`run` never rejects and never throws: every failure is reported inside the returned JSON string.

The bundle also installs the same function on the global object, for engines that load a plain script:

```js
globalThis.deluAiHarness = { run, version: "1" };
```

Build outputs (`bun run build`): `dist/ai-harness.js` (ES module, `export { run }`) and `dist/ai-harness.iife.js` (script, sets `globalThis.deluAiHarness`). Both are one self-contained file.

## Request JSON (the argument of `run`)

```jsonc
{
  "request": { /* serde JSON of delu_ai::CompletionRequest, see below */ },
  "auth": {
    "api_key": "sk-...",          // API-key providers; sent as the provider expects
    "bearer": null,               // ChatGPT OAuth access token (provider type "open_ai_chat_gpt")
    "base_url": null,             // optional endpoint override
    "extra_headers": {}           // optional extra HTTP headers
  }
}
```

`request` is exactly what `serde_json::to_string(&CompletionRequest)` produces:

```jsonc
{
  "model": { "provider": { "type": "anthropic" }, "model": "claude-haiku-5-5" },
  "system": "rules...",
  "system_cache": "one_hour",            // null | "five_minutes" | "one_hour": breakpoint after the system prompt
  "messages": [
    { "role": "user",                    // "user" | "assistant"
      "content": [ { "text": "...", "cache": null },
                   { "text": "...", "cache": "one_hour" } ] }   // cache = breakpoint after this part
  ],
  "json_schema": { /* JSON Schema */ },  // or null
  "max_output_tokens": 1000,             // or null
  "temperature": null,                   // number | null (null: never sent)
  "thinking": "off",                     // "off" | "low" | "medium" | "high"
  "session_key": "delu-0123456789abcdef" // string | null; cache affinity and x-opencode-session
}
```

`model.provider.type` is one of `anthropic`, `open_ai`, `open_ai_chat_gpt`, `open_router`, `open_code_go`, `vercel_ai_gateway`, `google`, `ollama`, `lm_studio`, `open_ai_compatible` (this one carries `base_url`).

## Response JSON (the resolved value of `run`)

Success:

```jsonc
{ "ok": true,
  "text": "{\"annotations\":[...]}",     // raw model text (JSON when a schema was given); Rust validates it
  "usage": {                              // serde JSON of delu_ai::Usage
    "input": 120,                         // prompt tokens billed as fresh input (cached tokens excluded)
    "cache_read": 5000,
    "cache_write": 300,
    "cache_write_1h": 300,                // subset of cache_write written with the 1h TTL
    "output": 200,                        // includes reasoning
    "reasoning": 0,
    "reported_cost": null                 // micro-USD when the provider reports one (OpenRouter), else null
  } }
```

Failure (maps one to one onto `delu_ai::LlmError`):

```jsonc
{ "ok": false,
  "error": { "kind": "rate_limited",      // network | auth | rate_limited | unavailable | quota_exceeded | truncated | invalid_response | unsupported
             "message": "human readable, never contains the key",
             "status": 429,               // HTTP status when known, else null
             "retry_after_ms": 2000 } }   // rate_limited only, else null
```

A reply cut off at the output cap is reported as `truncated` (the text is dropped, never parsed). The module never returns replacement text for a note: it only forwards the model's reply, which Rust validates.

## Provider routing

| `provider.type` | AI SDK provider | Notes |
|---|---|---|
| `anthropic` | `@ai-sdk/anthropic` | `cacheControl` per part via `providerOptions.anthropic`; `anthropic-dangerous-direct-browser-access: true` when `host.web` |
| `open_ai` | `@ai-sdk/openai` (Responses) | `promptCacheKey` from `session_key` |
| `open_ai_chat_gpt` | `@ai-sdk/openai` (Responses) | `auth.bearer`; `store: false`; refused when `host.web` |
| `open_router` | `@openrouter/ai-sdk-provider` | `provider.require_parameters`, cache_control passthrough |
| `open_code_go` | `@ai-sdk/openai-compatible` | base `https://opencode.ai/inference/go/openai/v1`, header `x-opencode-session`; refused when `host.web` |
| `vercel_ai_gateway` | `@ai-sdk/openai-compatible` | base `https://ai-gateway.vercel.sh/v1`, bearer key |
| `ollama`, `lm_studio`, `open_ai_compatible` | `@ai-sdk/openai-compatible` | base URL from the config |

## Embedding on native

1. Load `dist/ai-harness.iife.js` (or the ES module) into the engine.
2. Provide a `fetch` that returns a WHATWG `Response` (a streaming body is not needed: the module reads the whole body).
3. Call `await deluAiHarness.run(requestJson, { fetch, web: false })` and parse the returned string.
4. Needed globals besides `fetch`: `Promise`, `URL`, `URLSearchParams`, `Headers`, `Response`, `TextEncoder`, `TextDecoder`, `AbortController`, `setTimeout`, `structuredClone`.

## Develop

```sh
cd packages/ai-harness
bun install
bun test          # AI SDK mock models and a fake fetch, no network
bun run build     # dist/ai-harness.js and dist/ai-harness.iife.js
```
