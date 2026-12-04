import { describe, expect, test } from "bun:test";

import { run } from "../src";
import type { Response as R } from "../src/types";
import { anthropicReply, chatReply, env, fakeFetch, host, json, REPLY, request, responsesReply, sse } from "./helpers";

const call = async (e: string, f: typeof fetch, web = false): Promise<R> => JSON.parse(await run(e, host(f, web)));

describe("anthropic", () => {
  test("sends cache_control with ttl, the schema and the key; maps usage", async () => {
    const { fetch, seen } = fakeFetch(json(anthropicReply()));
    const out = await call(env(request("anthropic", "claude-haiku-5-5")), fetch);
    expect(out).toEqual({
      ok: true,
      text: REPLY,
      usage: { input: 100, cache_read: 5000, cache_write: 300, cache_write_1h: 300, output: 200, reasoning: 0, reported_cost: null },
    });
    const s = seen[0]!;
    expect(s.url).toBe("https://api.anthropic.com/v1/messages");
    expect(s.headers["x-api-key"]).toBe("sk-test-123456789");
    expect(s.headers["anthropic-version"]).toBeTruthy();
    expect(s.headers["anthropic-dangerous-direct-browser-access"]).toBeUndefined();
    expect(s.body.max_tokens).toBe(900);
    expect(s.body.temperature).toBeUndefined();
    const marks = JSON.stringify(s.body).match(/"cache_control":\{[^}]*\}/g) ?? [];
    expect(marks).toHaveLength(2);
    expect(marks.every((m) => m.includes('"ttl":"1h"'))).toBe(true);
    expect(JSON.stringify(s.body)).toContain("json_schema");
  });

  test("web adds the browser-access header; native does not", async () => {
    const web = fakeFetch(json(anthropicReply()));
    await call(env(request("anthropic", "claude-haiku-5-5")), web.fetch, true);
    expect(web.seen[0]!.headers["anthropic-dangerous-direct-browser-access"]).toBe("true");
  });

  test("a 5 minute breakpoint carries no ttl", async () => {
    const { fetch, seen } = fakeFetch(json(anthropicReply()));
    const req = request("anthropic", "claude-haiku-5-5", { system_cache: "five_minutes" });
    await call(env(req), fetch);
    const text = JSON.stringify(seen[0]!.body);
    expect(text).toContain('"cache_control":{"type":"ephemeral"}');
  });

  test("thinking off is disabled on the wire, and effort is sent otherwise", async () => {
    const off = fakeFetch(json(anthropicReply()));
    await call(env(request("anthropic", "claude-haiku-5-5")), off.fetch);
    expect(JSON.stringify(off.seen[0]!.body)).toContain('"thinking":{"type":"disabled"}');
    const low = fakeFetch(json(anthropicReply()));
    await call(env(request("anthropic", "claude-haiku-5-5", { thinking: "low" })), low.fetch);
    expect(JSON.stringify(low.seen[0]!.body)).toContain('"effort":"low"');
  });

  test("truncated replies are dropped, not parsed", async () => {
    const r = anthropicReply('{"annotations":[');
    r.stop_reason = "max_tokens";
    const out = await call(env(request("anthropic", "claude-haiku-5-5")), fakeFetch(json(r)).fetch);
    expect(out.ok).toBe(false);
    if (!out.ok) expect(out.error.kind).toBe("truncated");
  });

  test("junk that is not the schema still comes back as text for Rust to validate", async () => {
    const out = await call(env(request("anthropic", "claude-haiku-5-5")), fakeFetch(json(anthropicReply("not json"))).fetch);
    expect(out.ok && out.text).toBe("not json");
  });
});

describe("openai responses", () => {
  test("uses /responses, strict text.format, prompt_cache_key; subtracts cached tokens", async () => {
    const { fetch, seen } = fakeFetch(json(responsesReply()));
    const out = await call(env(request("open_ai", "gpt-6.1-terra")), fetch);
    expect(out.ok && out.usage).toEqual({
      input: 420,
      cache_read: 5000,
      cache_write: 0,
      cache_write_1h: 0,
      output: 200,
      reasoning: 20,
      reported_cost: null,
    });
    const s = seen[0]!;
    expect(s.url).toBe("https://api.openai.com/v1/responses");
    expect(s.headers.authorization).toBe("Bearer sk-test-123456789");
    expect(s.body.prompt_cache_key).toBe("delu-0123456789abcdef");
    expect(s.body.text.format.type).toBe("json_schema");
    expect(s.body.text.format.strict).toBe(true);
    expect(s.body.max_output_tokens).toBe(900);
    expect(s.body.temperature).toBeUndefined();
    expect(s.body.reasoning.effort).toBe("low");
  });

  test("a refusal-free incomplete status is reported as truncated", async () => {
    const r = responsesReply();
    (r as any).status = "incomplete";
    (r as any).incomplete_details = { reason: "max_output_tokens" };
    const out = await call(env(request("open_ai", "gpt-6.1-terra")), fakeFetch(json(r)).fetch);
    expect(out.ok).toBe(false);
    if (!out.ok) expect(out.error.kind).toBe("truncated");
  });
});

describe("chatgpt plan", () => {
  const events = (text: string): Array<[string, unknown]> => [
    ["response.created", { type: "response.created", response: { id: "resp_1", created_at: 1, model: "gpt-6.1-sol", status: "in_progress" } }],
    ["response.output_item.added", { type: "response.output_item.added", output_index: 0, item: { type: "message", id: "msg_1", role: "assistant", status: "in_progress", content: [] } }],
    ["response.content_part.added", { type: "response.content_part.added", item_id: "msg_1", output_index: 0, content_index: 0, part: { type: "output_text", text: "", annotations: [] } }],
    ["response.output_text.delta", { type: "response.output_text.delta", item_id: "msg_1", output_index: 0, content_index: 0, delta: text }],
    ["response.output_text.done", { type: "response.output_text.done", item_id: "msg_1", output_index: 0, content_index: 0, text }],
    ["response.output_item.done", { type: "response.output_item.done", output_index: 0, item: { type: "message", id: "msg_1", role: "assistant", status: "completed", content: [{ type: "output_text", text, annotations: [] }] } }],
    [
      "response.completed",
      {
        type: "response.completed",
        response: {
          id: "resp_1",
          created_at: 1,
          model: "gpt-6.1-sol",
          status: "completed",
          output: [],
          usage: { input_tokens: 1000, input_tokens_details: { cached_tokens: 800 }, output_tokens: 50, output_tokens_details: { reasoning_tokens: 0 } },
        },
      },
    ],
  ];

  test("streams with store:false, bearer token, no sampling or output cap", async () => {
    const { fetch, seen } = fakeFetch(sse(events(REPLY)));
    const out = await call(env(request("open_ai_chat_gpt", "gpt-6.1-sol", { temperature: 0.3 }), { bearer: "tok-abc" }), fetch);
    expect(out.ok && out.text).toBe(REPLY);
    expect(out.ok && out.usage.cache_read).toBe(800);
    expect(out.ok && out.usage.input).toBe(200);
    const s = seen[0]!;
    expect(s.url).toBe("https://api.openai.com/v1/responses");
    expect(s.headers.authorization).toBe("Bearer tok-abc");
    expect(s.body.store).toBe(false);
    expect(s.body.stream).toBe(true);
    expect(s.body.temperature).toBeUndefined();
    expect(s.body.max_output_tokens).toBeUndefined();
    expect(JSON.stringify(s.body.input)).not.toContain('"role":"system"');
  });

  test("a response.failed event with a plan limit is quota_exceeded", async () => {
    const failed: Array<[string, unknown]> = [
      ["response.created", { type: "response.created", response: { id: "r", created_at: 1, model: "m", status: "in_progress" } }],
      ["response.failed", { type: "response.failed", sequence_number: 3, response: { id: "r", created_at: 1, model: "m", status: "failed", error: { code: "subscription_sharing_usage_limit_exceeded", message: "Usage limit reached" } } }],
    ];
    const out = await call(env(request("open_ai_chat_gpt", "gpt-6.1-sol"), { bearer: "tok" }), fakeFetch(sse(failed)).fetch);
    expect(out.ok).toBe(false);
    expect(!out.ok && out.error).toMatchObject({ kind: "quota_exceeded", message: "Usage limit reached" });
  });

  test("is refused on the web build", async () => {
    const { fetch, seen } = fakeFetch(json({}));
    const out = await call(env(request("open_ai_chat_gpt", "gpt-6.1-sol"), { bearer: "t" }), fetch, true);
    expect(out.ok === false && out.error.kind).toBe("unsupported");
    expect(seen).toHaveLength(0);
  });
});

describe("openrouter", () => {
  test("passes cache_control for anthropic models, takes the reported cost", async () => {
    const reply = chatReply(REPLY, { cost: 0.00053, prompt_tokens_details: { cached_tokens: 5000, cache_write_tokens: 300 } });
    const { fetch, seen } = fakeFetch(json(reply));
    const out = await call(env(request("open_router", "anthropic/claude-haiku-5.5")), fetch);
    expect(seen[0]!.url).toBe("https://openrouter.ai/api/v1/chat/completions");
    expect(seen[0]!.headers.authorization).toBe("Bearer sk-test-123456789");
    expect(JSON.stringify(seen[0]!.body)).toContain('"cache_control"');
    expect(out.ok && out.usage.reported_cost).toBe(530);
    expect(out.ok && out.usage.cache_write).toBe(300);
    expect(out.ok && out.usage.input).toBe(120);
  });

  test("sends response_format json_schema", async () => {
    const { fetch, seen } = fakeFetch(json(chatReply()));
    await call(env(request("open_router", "openai/gpt-6.1-terra")), fetch);
    expect(seen[0]!.body.response_format.type).toBe("json_schema");
    expect(JSON.stringify(seen[0]!.body)).not.toContain('"cache_control"');
  });
});

describe("openai-compatible endpoints", () => {
  test("opencode go: base url, session header, own user agent, no web", async () => {
    const { fetch, seen } = fakeFetch(json(chatReply()));
    const out = await call(env(request("open_code_go", "kimi-k3")), fetch);
    expect(out.ok).toBe(true);
    const s = seen[0]!;
    expect(s.url).toBe("https://opencode.ai/inference/go/openai/v1/chat/completions");
    expect(s.headers["x-opencode-session"]).toBe("delu-0123456789abcdef");
    expect(s.headers.authorization).toBe("Bearer sk-test-123456789");
    const web = await call(env(request("open_code_go", "kimi-k3")), fetch, true);
    expect(web.ok === false && web.error.kind).toBe("unsupported");
  });

  test("opencode go keeps our own user agent on the wire", async () => {
    const { fetch, seen } = fakeFetch(json(chatReply()));
    await call(env(request("open_code_go", "kimi-k3")), fetch);
    expect(seen[0]!.headers["user-agent"]).toBe("delu-pad");
  });

  test("cache writes through generic chat endpoints are not counted as fresh input", async () => {
    for (const [p, model] of [["vercel_ai_gateway", "anthropic/claude-haiku-5.5"], ["open_code_go", "kimi-k3"]] as const) {
      const reply = chatReply(REPLY, { prompt_tokens_details: { cached_tokens: 5000, cache_write_tokens: 300 } });
      const out = await call(env(request(p, model)), fakeFetch(json(reply)).fetch);
      expect(out.ok && [out.usage.input, out.usage.cache_read, out.usage.cache_write]).toEqual([120, 5000, 300]);
    }
  });

  test("opencode go without a session key is refused", async () => {
    const out = await call(env(request("open_code_go", "kimi-k3", { session_key: null })), fakeFetch(json(chatReply())).fetch);
    expect(out.ok === false && out.error.kind).toBe("unsupported");
  });

  test("vercel ai gateway: base url and cache_control for anthropic ids", async () => {
    const { fetch, seen } = fakeFetch(json(chatReply()));
    await call(env(request("vercel_ai_gateway", "anthropic/claude-haiku-5-5")), fetch);
    expect(seen[0]!.url).toBe("https://ai-gateway.vercel.sh/v1/chat/completions");
    expect(JSON.stringify(seen[0]!.body)).toContain('"cache_control"');
  });

  test("custom endpoint needs no key, uses the given base url and extra headers", async () => {
    const { fetch, seen } = fakeFetch(json(chatReply()));
    const req = request("open_ai_compatible", "llama3");
    req.model.provider.base_url = "http://localhost:9999/v1";
    const out = await call(env(req, { extra_headers: { "x-extra": "1" } }), fetch);
    expect(out.ok).toBe(true);
    expect(seen[0]!.url).toBe("http://localhost:9999/v1/chat/completions");
    expect(seen[0]!.headers["x-extra"]).toBe("1");
  });

  test("custom endpoint without a url is unsupported", async () => {
    const out = await call(env(request("open_ai_compatible", "m")), fakeFetch(json(chatReply())).fetch);
    expect(out.ok === false && out.error.kind).toBe("unsupported");
  });
});

describe("errors", () => {
  const status = async (code: number, body: unknown, headers: Record<string, string> = {}) =>
    call(env(request("anthropic", "claude-haiku-5-5")), fakeFetch(json(body, code, headers)).fetch);

  test("401 is auth", async () => {
    const out = await status(401, { type: "error", error: { type: "authentication_error", message: "invalid x-api-key" } });
    expect(out.ok === false && out.error.kind).toBe("auth");
  });

  test("429 carries retry-after in ms", async () => {
    const out = await status(429, { type: "error", error: { type: "rate_limit_error", message: "slow down" } }, { "retry-after": "3" });
    expect(out.ok === false && out.error).toMatchObject({ kind: "rate_limited", status: 429, retry_after_ms: 3000 });
  });

  test("529 overloaded is unavailable", async () => {
    const out = await status(529, { type: "error", error: { type: "overloaded_error", message: "Overloaded" } });
    expect(out.ok === false && out.error).toMatchObject({ kind: "unavailable", status: 529 });
  });

  test("a billing error is quota_exceeded", async () => {
    const out = await status(400, { type: "error", error: { type: "invalid_request_error", message: "Your credit balance is too low" } });
    expect(out.ok === false && out.error.kind).toBe("quota_exceeded");
  });

  test("a transport failure is network and the key never appears in the message", async () => {
    const boom = (async () => {
      throw new TypeError("fetch failed for sk-test-123456789abcdef");
    }) as unknown as typeof fetch;
    const out = await call(env(request("anthropic", "claude-haiku-5-5")), boom);
    expect(out.ok === false && out.error.kind).toBe("network");
    expect(JSON.stringify(out)).not.toContain("123456789abcdef");
  });

  test("no credential is an auth error before any request", async () => {
    const { fetch, seen } = fakeFetch(json(anthropicReply()));
    const out = await call(env(request("anthropic", "claude-haiku-5-5"), {}), fetch);
    expect(out.ok === false && out.error.kind).toBe("auth");
    expect(seen).toHaveLength(0);
  });

  test("malformed input never throws", async () => {
    const f = fakeFetch(json({})).fetch;
    for (const bad of ["", "null", "{}", "[1]", '{"request":{"messages":3}}']) {
      const out = JSON.parse(await run(bad, host(f))) as R;
      expect(out.ok).toBe(false);
    }
    const out = JSON.parse(await run(env(request("anthropic", "m")), {} as never)) as R;
    expect(out.ok === false && out.error.kind).toBe("unsupported");
  });

  test("a hung request times out as network", async () => {
    const hang = ((_u: unknown, init?: RequestInit) =>
      new Promise((_res, rej) => init?.signal?.addEventListener("abort", () => rej(new DOMException("aborted", "AbortError"))))) as unknown as typeof fetch;
    const out = JSON.parse(await run(env(request("anthropic", "claude-haiku-5-5")), { fetch: hang, timeout_ms: 20 })) as R;
    expect(out.ok === false && out.error.kind).toBe("network");
  });
});
