import { expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";

test("the source uses no Node APIs", () => {
  const dir = new URL("../src/", import.meta.url);
  for (const f of readdirSync(dir)) {
    const src = readFileSync(new URL(f, dir), "utf8");
    expect(src, f).not.toMatch(/from\s+["']node:|require\(|\bprocess\.|\bBuffer\b|\b__dirname\b|\bBun\./);
  }
});

test("importing the module installs the global entry point", async () => {
  const m = await import("../src");
  const g = (globalThis as any).deluAiHarness;
  expect(g.run).toBe(m.run);
  expect(g.version).toBe("1");
});

test("the harness never reads globalThis.fetch", async () => {
  const real = globalThis.fetch;
  globalThis.fetch = (() => {
    throw new Error("global fetch used");
  }) as never;
  try {
    const { run } = await import("../src");
    const { fakeFetch, json, anthropicReply, env, request } = await import("./helpers");
    const { fetch } = fakeFetch(json(anthropicReply()));
    const out = JSON.parse(await run(env(request("anthropic", "claude-haiku-5-5")), { fetch }));
    expect(out.ok).toBe(true);
  } finally {
    globalThis.fetch = real;
  }
});

test("the bundled script is self-contained and installs the entry point", async () => {
  const out = await Bun.build({ entrypoints: [new URL("../src/index.ts", import.meta.url).pathname], format: "iife", target: "browser", minify: true });
  expect(out.success).toBe(true);
  const code = await out.outputs[0]!.text();
  expect(code).not.toMatch(/require\(["']node:|from\s*["']node:/);
  delete (globalThis as any).deluAiHarness;
  (0, eval)(code);
  const g = (globalThis as any).deluAiHarness;
  expect(typeof g.run).toBe("function");
  const { fakeFetch, json, chatReply, env, request } = await import("./helpers");
  const { fetch } = fakeFetch(json(chatReply()));
  const res = JSON.parse(await g.run(env(request("open_router", "openai/gpt-6.1-terra")), { fetch }));
  expect(res.ok).toBe(true);
});
