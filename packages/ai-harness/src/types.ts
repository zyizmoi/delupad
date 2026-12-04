/** The JSON contract between Rust (delu_ai) and this module. See README.md. */

export type CacheTtl = "five_minutes" | "one_hour";
export type Thinking = "off" | "low" | "medium" | "high";

export type ProviderType =
  | "anthropic"
  | "open_ai"
  | "open_ai_chat_gpt"
  | "open_router"
  | "open_code_go"
  | "vercel_ai_gateway"
  | "google"
  | "ollama"
  | "lm_studio"
  | "open_ai_compatible";

export interface ProviderRef {
  type: ProviderType;
  /** Only for `open_ai_compatible`. */
  base_url?: string;
}

export interface Part {
  text: string;
  cache: CacheTtl | null;
}

export interface Message {
  role: "user" | "assistant";
  content: Part[];
}

/** serde JSON of `delu_ai::CompletionRequest`. */
export interface CompletionRequest {
  model: { provider: ProviderRef; model: string };
  system: string;
  system_cache: CacheTtl | null;
  messages: Message[];
  json_schema: Record<string, unknown> | null;
  max_output_tokens: number | null;
  temperature: number | null;
  thinking: Thinking;
  session_key: string | null;
}

export interface Auth {
  api_key?: string | null;
  bearer?: string | null;
  base_url?: string | null;
  extra_headers?: Record<string, string> | null;
}

export interface Envelope {
  request: CompletionRequest;
  auth: Auth;
}

/** serde JSON of `delu_ai::Usage`. */
export interface Usage {
  input: number;
  cache_read: number;
  cache_write: number;
  cache_write_1h: number;
  output: number;
  reasoning: number;
  reported_cost: number | null;
}

export type ErrorKind =
  | "network"
  | "auth"
  | "rate_limited"
  | "unavailable"
  | "quota_exceeded"
  | "truncated"
  | "invalid_response"
  | "unsupported";

export interface HarnessError {
  kind: ErrorKind;
  message: string;
  status: number | null;
  retry_after_ms: number | null;
}

export type Response =
  | { ok: true; text: string; usage: Usage }
  | { ok: false; error: HarnessError };

export interface HarnessHost {
  fetch: typeof fetch;
  web?: boolean;
  /** Request timeout in milliseconds. Default 60000. */
  timeout_ms?: number;
}
