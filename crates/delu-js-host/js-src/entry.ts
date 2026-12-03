// Stand-in for packages/ai-harness: run(requestJson) -> Promise<responseJson>.
// Host injects globalThis.fetch. No Node/Bun APIs.
import { generateText, generateObject, streamText, jsonSchema } from "ai";
import { MockLanguageModelV4 } from "ai/test";
import { createAnthropic } from "@ai-sdk/anthropic";
import { createOpenAI } from "@ai-sdk/openai";
import { createOpenRouter } from "@openrouter/ai-sdk-provider";

interface Req {
  provider: { kind: "anthropic" | "openai" | "openrouter" | "mock"; baseURL?: string; apiKey?: string };
  model: string;
  system?: string;
  messages: { role: "user" | "assistant"; content: string }[];
  jsonSchema?: Record<string, unknown>;
  maxTokens?: number;
  temperature?: number;
  stream?: boolean;
}

function model(r: Req): any {
  const { kind, baseURL, apiKey } = r.provider;
  switch (kind) {
    case "anthropic": return createAnthropic({ baseURL, apiKey })(r.model);
    case "openai": return createOpenAI({ baseURL, apiKey }).chat(r.model);
    case "openrouter": return createOpenRouter({ baseURL, apiKey }).chat(r.model);
    default: {
      const usage = { inputTokens: { total: 3, noCache: 3 }, outputTokens: { total: 2, text: 2 } };
      return new MockLanguageModelV4({
        doGenerate: async () => ({
          content: [{ type: "text", text: r.jsonSchema ? '{"ok":true}' : "mock hello" }],
          finishReason: { unified: "stop", raw: "stop" },
          usage, warnings: [],
        }),
      } as any);
    }
  }
}

export async function run(requestJson: string): Promise<string> {
  const r = JSON.parse(requestJson) as Req;
  const common = {
    model: model(r), system: r.system, messages: r.messages,
    maxOutputTokens: r.maxTokens, temperature: r.temperature, maxRetries: 0,
  } as any;
  let text: string; let usage: any;
  if (r.jsonSchema) {
    const o = await generateObject({ ...common, schema: jsonSchema(r.jsonSchema as any) });
    text = JSON.stringify(o.object); usage = o.usage;
  } else if (r.stream) {
    const s = streamText(common);
    let t = ""; let chunks = 0;
    for await (const d of s.textStream) { t += d; chunks++; }
    text = t; usage = await s.usage;
    return JSON.stringify({ text, chunks, usage: norm(usage) });
  } else {
    const o = await generateText(common);
    text = o.text; usage = o.usage;
  }
  return JSON.stringify({ text, usage: norm(usage) });
}

function norm(u: any) {
  return { input: u?.inputTokens ?? 0, output: u?.outputTokens ?? 0, cachedInput: u?.inputTokenDetails?.cacheReadTokens ?? u?.cachedInputTokens ?? 0 };
}
(globalThis as any).run = run;
