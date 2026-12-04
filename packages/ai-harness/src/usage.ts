import type { CacheTtl, Usage } from "./types";

/** The parts of the AI SDK's `LanguageModelUsage` this module reads. */
export interface SdkUsage {
  inputTokens?: number | undefined;
  outputTokens?: number | undefined;
  inputTokenDetails?: {
    noCacheTokens?: number | undefined;
    cacheReadTokens?: number | undefined;
    cacheWriteTokens?: number | undefined;
  };
  outputTokenDetails?: { reasoningTokens?: number | undefined };
}

type Meta = Record<string, Record<string, unknown> | undefined> | undefined;

const n = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) && v > 0 ? Math.floor(v) : 0);

function dig(obj: unknown, ...path: string[]): unknown {
  let cur: unknown = obj;
  for (const k of path) {
    if (cur === null || typeof cur !== "object") return undefined;
    cur = (cur as Record<string, unknown>)[k];
  }
  return cur;
}

/**
 * Maps the SDK usage to delu_ai::Usage. The SDK reports `inputTokens` as the whole prompt
 * (cached tokens included), so `input` is the fresh part only.
 *
 * `breakpoints` are the TTLs the request marked; they decide the 1h share of cache writes when
 * the provider does not break it down.
 */
export function mapUsage(usage: SdkUsage | undefined, meta: Meta, breakpoints: CacheTtl[]): Usage {
  const total = n(usage?.inputTokens);
  const read = n(usage?.inputTokenDetails?.cacheReadTokens);
  // The generic chat provider drops cache writes; compat-meta.ts carries them in the metadata.
  const write = Math.max(n(usage?.inputTokenDetails?.cacheWriteTokens), n(dig(meta, "openaiCompatible", "cacheWriteTokens")));
  const noCache = usage?.inputTokenDetails?.noCacheTokens;
  // Some providers count cache writes inside the fresh part; never let the parts exceed the total.
  const rest = Math.max(0, total - read - write);
  const input = typeof noCache === "number" && total > 0 ? Math.min(n(noCache), rest) : typeof noCache === "number" ? n(noCache) : rest;
  const output = n(usage?.outputTokens);
  const reasoning = Math.min(n(usage?.outputTokenDetails?.reasoningTokens), output);

  let write1h = n(dig(meta, "anthropic", "usage", "cache_creation", "ephemeral_1h_input_tokens"));
  if (write1h === 0 && write > 0 && breakpoints.length > 0 && breakpoints.every((t) => t === "one_hour")) {
    write1h = write;
  }
  const cost = dig(meta, "openrouter", "usage", "cost");
  return {
    input,
    cache_read: read,
    cache_write: write,
    cache_write_1h: Math.min(write1h, write),
    output,
    reasoning,
    reported_cost: typeof cost === "number" && cost >= 0 ? Math.round(cost * 1_000_000) : null,
  };
}
