import { createAnthropic } from "@ai-sdk/anthropic";
import { createOpenAI } from "@ai-sdk/openai";
import { createOpenAICompatible } from "@ai-sdk/openai-compatible";
import { createOpenRouter } from "@openrouter/ai-sdk-provider";
import { generateText, jsonSchema, NoObjectGeneratedError, Output, streamText } from "ai";
import type { LanguageModel } from "ai";

import { fail, mapThrown } from "./errors";
import { makePlan, PlanError, type Plan } from "./plan";
import type { Envelope, HarnessHost, Response } from "./types";
import { cacheWriteExtractor } from "./compat-meta";
import { mapUsage } from "./usage";

/** A fetch that forces our `User-Agent`: the SDK appends its own to whatever the provider is given. */
function withUserAgent(f: typeof fetch, ua: string | undefined): typeof fetch {
  if (!ua) return f;
  return ((input: RequestInfo | URL, init?: RequestInit) => {
    const headers = new Headers(init?.headers ?? (input instanceof Request ? input.headers : undefined));
    headers.set("user-agent", ua);
    return f(input, { ...init, headers });
  }) as typeof fetch;
}

/** Builds the AI SDK model for a plan. The host's fetch is the only network path. */
export function createModel(plan: Plan, host: HarnessHost): LanguageModel {
  const ua = Object.entries(plan.headers).find(([k]) => k.toLowerCase() === "user-agent")?.[1];
  const common = { fetch: withUserAgent(host.fetch, ua), headers: plan.headers };
  switch (plan.provider) {
    case "anthropic":
      return createAnthropic({ ...common, apiKey: plan.apiKey, ...(plan.baseURL ? { baseURL: plan.baseURL } : {}) })(plan.modelId);
    case "open_ai":
    case "open_ai_chat_gpt":
      // The default factory speaks the Responses API.
      return createOpenAI({ ...common, apiKey: plan.apiKey, ...(plan.baseURL ? { baseURL: plan.baseURL } : {}) })(plan.modelId);
    case "open_router":
      return createOpenRouter({ ...common, apiKey: plan.apiKey, ...(plan.baseURL ? { baseURL: plan.baseURL } : {}) })(plan.modelId);
    default:
      return createOpenAICompatible({
        ...common,
        name: "openaiCompatible",
        baseURL: plan.baseURL ?? "",
        ...(plan.apiKey ? { apiKey: plan.apiKey } : {}),
        // Ask for a schema-constrained reply when the endpoint can take one.
        metadataExtractor: cacheWriteExtractor,
        supportsStructuredOutputs: plan.provider !== "ollama" && plan.provider !== "lm_studio",
      })(plan.modelId);
  }
}

type CallResult = Awaited<ReturnType<typeof generateText>>;

interface Finished {
  text: string;
  usage: CallResult["usage"];
  finishReason: string;
  providerMetadata: CallResult["providerMetadata"];
}

async function call(plan: Plan, model: LanguageModel, signal: AbortSignal): Promise<Finished> {
  const base = {
    model,
    instructions: plan.instructions,
    messages: plan.messages,
    providerOptions: plan.providerOptions as never,
    maxRetries: 0,
    abortSignal: signal,
    ...(plan.maxOutputTokens !== undefined ? { maxOutputTokens: plan.maxOutputTokens } : {}),
    ...(plan.temperature !== undefined ? { temperature: plan.temperature } : {}),
    ...(plan.schema ? { output: Output.object({ schema: jsonSchema(plan.schema as never) }) } : {}),
  };
  if (plan.stream) {
    let streamError: unknown;
    const r = streamText({ ...base, onError: ({ error }: { error: unknown }) => (streamError = error) } as never);
    let text: string;
    try {
      text = await r.text;
    } catch (e) {
      throw streamError ?? e;
    }
    if (streamError) throw streamError;
    return {
      text,
      usage: await r.totalUsage,
      finishReason: String(await r.finishReason),
      providerMetadata: await r.providerMetadata,
    };
  }
  try {
    const r = await generateText(base as never);
    return { text: r.text, usage: r.usage, finishReason: String(r.finishReason), providerMetadata: r.providerMetadata };
  } catch (e) {
    // The SDK refused to parse the reply as the schema; Rust validates and drops junk itself.
    if (NoObjectGeneratedError.isInstance(e) && typeof e.text === "string") {
      return { text: e.text, usage: e.usage as never, finishReason: String(e.finishReason ?? "stop"), providerMetadata: undefined };
    }
    throw e;
  }
}

/** Runs a planned call against `model` (tests pass a mock model). */
export async function execute(plan: Plan, model: LanguageModel, host: HarnessHost): Promise<Response> {
  const ac = new AbortController();
  const timer = setTimeout(() => ac.abort(), host.timeout_ms ?? 60_000);
  try {
    const r = await call(plan, model, ac.signal);
    if (r.finishReason === "length") return fail("truncated", "the reply was cut off at the output limit");
    if (r.finishReason === "content-filter") return fail("invalid_response", "the reply was blocked by the provider");
    if (r.finishReason === "error") return fail("invalid_response", "the provider reported an error");
    if (!r.text.trim()) return fail("invalid_response", "the model returned no text");
    return {
      ok: true,
      text: r.text,
      usage: mapUsage(r.usage, r.providerMetadata as never, plan.breakpoints),
    };
  } catch (e) {
    return mapThrown(e);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Runs one request. Never rejects and never throws: failures come back as `{ ok: false }`.
 * See README.md for the JSON contract.
 */
export async function run(requestJson: string, host?: HarnessHost): Promise<string> {
  // Engines that inject a global fetch (the native QuickJS host) call run(json) with no host.
  return JSON.stringify(await runObject(requestJson, host ?? defaultHost()));
}

function defaultHost(): HarnessHost {
  const f = (globalThis as { fetch?: typeof fetch }).fetch;
  return { fetch: ((...a: Parameters<typeof fetch>) => (f as typeof fetch)(...a)) as typeof fetch };
}

async function runObject(requestJson: string, host: HarnessHost): Promise<Response> {
  let env: Envelope;
  try {
    env = JSON.parse(requestJson) as Envelope;
    if (!env || typeof env !== "object" || !env.request?.model?.provider?.type || !Array.isArray(env.request.messages)) {
      return fail("invalid_response", "malformed request JSON");
    }
  } catch {
    return fail("invalid_response", "malformed request JSON");
  }
  if (!host || typeof host.fetch !== "function") return fail("unsupported", "the host did not provide fetch");
  try {
    const plan = makePlan(env.request, env.auth ?? {}, host);
    return await execute(plan, createModel(plan, host), host);
  } catch (e) {
    if (e instanceof PlanError) return fail(e.kind, e.message);
    return mapThrown(e);
  }
}
