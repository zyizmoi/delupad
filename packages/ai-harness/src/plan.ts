import type { ModelMessage, SystemModelMessage } from "ai";

import type { Auth, CacheTtl, CompletionRequest, HarnessHost, ProviderType, Thinking } from "./types";

/** Everything needed to make one call, derived from the request. Pure data, easy to test. */
export interface Plan {
  provider: ProviderType;
  modelId: string;
  baseURL: string | undefined;
  apiKey: string | undefined;
  headers: Record<string, string>;
  /** System prompt as SDK instructions (v7 does not accept system messages in `messages`). */
  instructions: SystemModelMessage[];
  messages: ModelMessage[];
  providerOptions: Record<string, Record<string, unknown>>;
  /** JSON schema for structured output, or undefined. */
  schema: Record<string, unknown> | undefined;
  maxOutputTokens: number | undefined;
  temperature: number | undefined;
  /** The ChatGPT plan endpoint only speaks streaming. */
  stream: boolean;
  /** Cache TTLs marked in the request, in order. */
  breakpoints: CacheTtl[];
}

export class PlanError extends Error {
  constructor(
    readonly kind: "auth" | "unsupported",
    message: string,
  ) {
    super(message);
  }
}

const DEFAULT_BASE: Partial<Record<ProviderType, string>> = {
  open_code_go: "https://opencode.ai/inference/go/openai/v1",
  vercel_ai_gateway: "https://ai-gateway.vercel.sh/v1",
  google: "https://generativelanguage.googleapis.com/v1beta/openai",
  ollama: "http://localhost:11434/v1",
  lm_studio: "http://localhost:1234/v1",
};

/** Providers the browser can call (CORS). Everything else is refused when `host.web`. */
const WEB_OK = new Set<ProviderType>(["anthropic", "open_ai", "open_router", "google", "ollama", "lm_studio", "open_ai_compatible"]);

type CacheShape = { type: "ephemeral"; ttl?: "1h" };

function cacheShape(ttl: CacheTtl): CacheShape {
  return ttl === "one_hour" ? { type: "ephemeral", ttl: "1h" } : { type: "ephemeral" };
}

/** Does this provider and model take explicit cache_control marks? */
function takesCacheControl(p: ProviderType, model: string): boolean {
  switch (p) {
    case "anthropic":
      return true;
    case "open_router":
    case "vercel_ai_gateway":
      return model.startsWith("anthropic/");
    case "open_code_go":
      return model.includes("claude");
    default:
      return false;
  }
}

function cacheOptions(p: ProviderType, ttl: CacheTtl | null, on: boolean): Record<string, Record<string, unknown>> | undefined {
  if (ttl === null || !on) return undefined;
  const cc = cacheShape(ttl);
  if (p === "anthropic") return { anthropic: { cacheControl: cc } };
  if (p === "open_router") return { openrouter: { cacheControl: cc } };
  return { openaiCompatible: { cache_control: cc } };
}

const EFFORT: Record<Thinking, "low" | "medium" | "high"> = { off: "low", low: "low", medium: "medium", high: "high" };

function thinkingOptions(p: ProviderType, t: Thinking): Record<string, Record<string, unknown>> {
  switch (p) {
    case "anthropic":
      return { anthropic: t === "off" ? { thinking: { type: "disabled" } } : { effort: EFFORT[t] } };
    case "open_ai":
    case "open_ai_chat_gpt":
      return { openai: { reasoningEffort: EFFORT[t] } };
    case "open_router":
      return { openrouter: { reasoning: { effort: EFFORT[t] } } };
    default:
      // Plain chat endpoints: only send an effort when the author asked for thinking.
      return t === "off" ? {} : { openaiCompatible: { reasoningEffort: EFFORT[t] } };
  }
}

function merge(
  ...parts: Array<Record<string, Record<string, unknown>> | undefined>
): Record<string, Record<string, unknown>> {
  const out: Record<string, Record<string, unknown>> = {};
  for (const part of parts) {
    for (const [k, v] of Object.entries(part ?? {})) out[k] = { ...out[k], ...v };
  }
  return out;
}

const nonEmpty = (s: string | null | undefined): string | undefined => (s && s.trim() ? s.trim() : undefined);

export function makePlan(req: CompletionRequest, auth: Auth, host: HarnessHost): Plan {
  const p = req.model.provider.type;
  const modelId = req.model.model;
  if (host.web && !WEB_OK.has(p)) throw new PlanError("unsupported", `${p} cannot run in the browser`);

  const plan = p === "open_ai_chat_gpt";
  const key = plan ? nonEmpty(auth.bearer) : nonEmpty(auth.api_key) ?? nonEmpty(auth.bearer);
  const local = p === "ollama" || p === "lm_studio" || p === "open_ai_compatible";
  if (!key && !local) throw new PlanError("auth", "no credential was provided");

  const baseURL = nonEmpty(auth.base_url) ?? (p === "open_ai_compatible" ? nonEmpty(req.model.provider.base_url) : DEFAULT_BASE[p]);
  if (p === "open_ai_compatible" && !baseURL) throw new PlanError("unsupported", "an endpoint URL is required");

  const headers: Record<string, string> = { ...(auth.extra_headers ?? {}) };
  if (p === "anthropic" && host.web) headers["anthropic-dangerous-direct-browser-access"] = "true";
  if (p === "open_code_go") {
    if (!req.session_key) throw new PlanError("unsupported", "OpenCode Go needs a session key");
    headers["x-opencode-session"] = req.session_key;
    if (!host.web) headers["user-agent"] = "delu-pad";
  }

  const cacheOn = takesCacheControl(p, modelId);
  const breakpoints: CacheTtl[] = [];
  const messages: ModelMessage[] = [];
  const instructions: SystemModelMessage[] = [];
  if (req.system) {
    if (req.system_cache) breakpoints.push(req.system_cache);
    const po = cacheOptions(p, req.system_cache, cacheOn);
    instructions.push({ role: "system", content: req.system, ...(po ? { providerOptions: po as never } : {}) });
  }
  for (const m of req.messages) {
    const content = m.content.map((part) => {
      if (part.cache) breakpoints.push(part.cache);
      const po = cacheOptions(p, part.cache, cacheOn);
      return { type: "text" as const, text: part.text, ...(po ? { providerOptions: po as never } : {}) };
    });
    messages.push(m.role === "user" ? { role: "user", content } : { role: "assistant", content });
  }

  const openaiOnly: Record<string, Record<string, unknown>> = {};
  if (p === "open_ai" || plan) {
    openaiOnly.openai = {
      ...(req.session_key ? { promptCacheKey: req.session_key } : {}),
      ...(plan ? { store: false, systemMessageMode: "developer" } : {}),
    };
  }

  return {
    provider: p,
    modelId,
    baseURL,
    apiKey: key,
    headers,
    instructions,
    messages,
    providerOptions: merge(thinkingOptions(p, req.thinking), openaiOnly),
    schema: req.json_schema ?? undefined,
    // The plan endpoint rejects max_output_tokens and temperature.
    maxOutputTokens: plan ? undefined : (req.max_output_tokens ?? undefined),
    temperature: plan ? undefined : (req.temperature ?? undefined),
    stream: plan,
    breakpoints,
  };
}
