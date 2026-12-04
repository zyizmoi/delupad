import { describe, expect, test } from "bun:test";
import { MockLanguageModelV4 } from "ai/test";

import { retryAfterMs, scrub } from "../src/errors";
import { makePlan, PlanError } from "../src/plan";
import { execute } from "../src/run";
import { mapUsage } from "../src/usage";
import { host, request, REPLY } from "./helpers";

const h = host(fetch);

describe("mapUsage", () => {
  test("splits the SDK total into fresh, read and write", () => {
    const u = mapUsage(
      { inputTokens: 5400, outputTokens: 200, inputTokenDetails: { cacheReadTokens: 5000, cacheWriteTokens: 300 }, outputTokenDetails: { reasoningTokens: 50 } },
      undefined,
      ["one_hour", "one_hour"],
    );
    expect(u).toEqual({ input: 100, cache_read: 5000, cache_write: 300, cache_write_1h: 300, output: 200, reasoning: 50, reported_cost: null });
  });

  test("prefers noCacheTokens and the anthropic 1h breakdown", () => {
    const u = mapUsage(
      { inputTokens: 999, inputTokenDetails: { noCacheTokens: 10, cacheWriteTokens: 40 } },
      { anthropic: { usage: { cache_creation: { ephemeral_1h_input_tokens: 25 } } } },
      ["five_minutes"],
    );
    expect(u.input).toBe(10);
    expect(u.cache_write_1h).toBe(25);
  });

  test("a 5 minute write has no 1h share; junk and missing values become zero", () => {
    expect(mapUsage({ inputTokenDetails: { cacheWriteTokens: 40 } }, undefined, ["five_minutes"]).cache_write_1h).toBe(0);
    const z = mapUsage({ inputTokens: Number.NaN, outputTokens: -4 }, undefined, []);
    expect(z).toEqual({ input: 0, cache_read: 0, cache_write: 0, cache_write_1h: 0, output: 0, reasoning: 0, reported_cost: null });
    expect(mapUsage(undefined, undefined, []).output).toBe(0);
  });

  test("never lets the parts exceed the total and clamps reasoning", () => {
    const u = mapUsage({ inputTokens: 10, outputTokens: 5, inputTokenDetails: { cacheReadTokens: 50 }, outputTokenDetails: { reasoningTokens: 99 } }, undefined, []);
    expect(u.input).toBe(0);
    expect(u.reasoning).toBe(5);
  });

  test("openrouter cost is micro dollars", () => {
    expect(mapUsage({}, { openrouter: { usage: { cost: 0.0123 } } }, []).reported_cost).toBe(12300);
    // cache writes the generic chat provider reports only through the metadata extractor
    const u = mapUsage(
      { inputTokens: 5420, outputTokens: 200, inputTokenDetails: { noCacheTokens: 420, cacheReadTokens: 5000 } },
      { openaiCompatible: { cacheWriteTokens: 300 } },
      [],
    );
    expect([u.input, u.cache_read, u.cache_write]).toEqual([120, 5000, 300]);
    expect(mapUsage({}, { openrouter: { usage: { cost: "x" } } }, []).reported_cost).toBeNull();
  });
});

describe("makePlan", () => {
  test("breakpoints are collected in order and the system prompt comes first", () => {
    const p = makePlan(request("anthropic", "claude-haiku-5-5"), { api_key: "k" }, h);
    expect(p.breakpoints).toEqual(["one_hour", "one_hour"]);
    expect(p.instructions).toHaveLength(1);
    expect(p.instructions[0]?.role).toBe("system");
    expect(p.messages).toHaveLength(2);
  });

  test("temperature is only sent when set; max output follows the request", () => {
    expect(makePlan(request("open_ai", "m"), { api_key: "k" }, h).temperature).toBeUndefined();
    const p = makePlan(request("open_ai", "m", { temperature: 0.2, max_output_tokens: null }), { api_key: "k" }, h);
    expect(p.temperature).toBe(0.2);
    expect(p.maxOutputTokens).toBeUndefined();
  });

  test("web refuses providers that cannot run in a browser", () => {
    for (const t of ["open_ai_chat_gpt", "open_code_go", "vercel_ai_gateway"]) {
      expect(() => makePlan(request(t, "m"), { api_key: "k", bearer: "b" }, host(fetch, true))).toThrow(PlanError);
    }
    for (const t of ["anthropic", "open_ai", "open_router"]) {
      expect(() => makePlan(request(t, "m"), { api_key: "k" }, host(fetch, true))).not.toThrow();
    }
  });

  test("base_url in auth overrides the default", () => {
    expect(makePlan(request("open_ai", "m"), { api_key: "k", base_url: "https://proxy.test/v1" }, h).baseURL).toBe("https://proxy.test/v1");
  });

  test("cache_control is never attached for models that cannot use it", () => {
    const p = makePlan(request("open_router", "openai/gpt-6.1-terra"), { api_key: "k" }, h);
    expect(JSON.stringify([p.instructions, p.messages])).not.toContain("cache");
  });

  test("thinking maps per provider", () => {
    const opts = (t: string, th: "off" | "high") => makePlan(request(t, "x", { thinking: th }), { api_key: "k", bearer: "b" }, h).providerOptions;
    expect(opts("anthropic", "off").anthropic).toEqual({ thinking: { type: "disabled" } });
    expect(opts("anthropic", "high").anthropic).toEqual({ effort: "high" });
    expect(opts("open_ai", "off").openai?.reasoningEffort).toBe("low");
    expect(opts("open_router", "high").openrouter).toEqual({ reasoning: { effort: "high" } });
    expect(opts("ollama", "off")).toEqual({});
  });
});

describe("errors helpers", () => {
  test("retryAfterMs reads ms, then seconds, then null", () => {
    expect(retryAfterMs({ "retry-after-ms": "1500" })).toBe(1500);
    expect(retryAfterMs({ "Retry-After": "2" })).toBe(2000);
    expect(retryAfterMs({ "retry-after": "Wed, 21 Oct 2026 07:28:00 GMT" })).toBeNull();
    expect(retryAfterMs(undefined)).toBeNull();
  });

  test("scrub hides keys and bearer tokens", () => {
    expect(scrub("bad key sk-ant-abcdefghijklmnop")).not.toContain("klmnop");
    expect(scrub("Authorization: Bearer abc.def.ghi")).toBe("Authorization: Bearer ...");
    expect(scrub("x".repeat(900))).toHaveLength(500);
  });
});

describe("execute with a mock model", () => {
  const usage = { inputTokens: { total: 10, noCache: 10, cacheRead: undefined, cacheWrite: undefined }, outputTokens: { total: 20, text: 20, reasoning: undefined } };
  const model = (text: string, finish: string) =>
    new MockLanguageModelV4({
      doGenerate: async () => ({ content: [{ type: "text", text }], finishReason: { unified: finish as never, raw: undefined }, usage, warnings: [] }),
    });
  const plan = () => makePlan(request("anthropic", "claude-haiku-5-5"), { api_key: "k" }, h);

  test("returns the raw text and usage", async () => {
    const m = model(REPLY, "stop");
    const out = await execute(plan(), m, h);
    expect(out).toMatchObject({ ok: true, text: REPLY });
    expect(out.ok && out.usage.input).toBe(10);
    expect(out.ok && out.usage.output).toBe(20);
    expect(m.doGenerateCalls).toHaveLength(1);
    expect(m.doGenerateCalls[0]?.maxOutputTokens).toBe(900);
    expect(m.doGenerateCalls[0]?.temperature).toBeUndefined();
  });

  test("length is truncated, content-filter and empty text are invalid", async () => {
    expect((await execute(plan(), model(REPLY, "length"), h)).ok).toBe(false);
    const cut = await execute(plan(), model(REPLY, "length"), h);
    expect(!cut.ok && cut.error.kind).toBe("truncated");
    const filtered = await execute(plan(), model(REPLY, "content-filter"), h);
    expect(!filtered.ok && filtered.error.kind).toBe("invalid_response");
    const empty = await execute(plan(), model("  ", "stop"), h);
    expect(!empty.ok && empty.error.kind).toBe("invalid_response");
  });

  test("a throwing model is mapped, not propagated", async () => {
    const m = new MockLanguageModelV4({
      doGenerate: async () => {
        throw Object.assign(new Error("slow"), { statusCode: 429, responseHeaders: { "retry-after": "1" } });
      },
    });
    const out = await execute(plan(), m, h);
    expect(!out.ok && out.error).toMatchObject({ kind: "rate_limited", retry_after_ms: 1000 });
  });
});
