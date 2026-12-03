import type { CompletionRequest, Envelope, HarnessHost } from "../src/types";

export interface Seen {
  url: string;
  method: string;
  headers: Record<string, string>;
  body: any;
}

/** A fetch that answers from a queue and records every request. No network. */
export function fakeFetch(...replies: Array<Response | (() => Response)>): { fetch: typeof fetch; seen: Seen[] } {
  const seen: Seen[] = [];
  let i = 0;
  const f = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const headers: Record<string, string> = {};
    new Headers(init?.headers).forEach((v, k) => (headers[k] = v));
    const raw = typeof init?.body === "string" ? init.body : "";
    let body: any = raw;
    try {
      body = JSON.parse(raw);
    } catch {}
    seen.push({ url: String(input instanceof Request ? input.url : input), method: init?.method ?? "GET", headers, body });
    const r = replies[Math.min(i++, replies.length - 1)];
    if (!r) throw new Error("fakeFetch: no reply queued");
    return typeof r === "function" ? r() : r.clone();
  }) as typeof fetch;
  return { fetch: f, seen };
}

export const json = (body: unknown, status = 200, headers: Record<string, string> = {}): Response =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", ...headers } });

export const sse = (events: Array<[string, unknown]>): Response =>
  new Response(events.map(([e, d]) => `event: ${e}\ndata: ${JSON.stringify(d)}\n\n`).join(""), {
    status: 200,
    headers: { "content-type": "text/event-stream" },
  });

export const SCHEMA = {
  type: "object",
  properties: { annotations: { type: "array", items: { type: "string" } }, nothing_to_flag: { type: "boolean" } },
  required: ["annotations", "nothing_to_flag"],
  additionalProperties: false,
};

export const REPLY = '{"annotations":[],"nothing_to_flag":true}';

export function request(provider: string, model: string, over: Partial<CompletionRequest> = {}): CompletionRequest {
  return {
    model: { provider: { type: provider as never }, model },
    system: "You are a critical reader.",
    system_cache: "one_hour",
    messages: [
      {
        role: "user",
        content: [
          { text: "<p id=\"a\">First.</p>", cache: null },
          { text: "<p id=\"b\">Second.</p>", cache: "one_hour" },
        ],
      },
      { role: "user", content: [{ text: "Return the JSON critique now.", cache: null }] },
    ],
    json_schema: SCHEMA,
    max_output_tokens: 900,
    temperature: null,
    thinking: "off",
    session_key: "delu-0123456789abcdef",
    ...over,
  };
}

export const env = (req: CompletionRequest, auth: Envelope["auth"] = { api_key: "sk-test-123456789" }): string =>
  JSON.stringify({ request: req, auth });

export const host = (fetchFn: typeof fetch, web = false): HarnessHost => ({ fetch: fetchFn, web });

export const anthropicReply = (text = REPLY) => ({
  id: "msg_1",
  type: "message",
  role: "assistant",
  model: "claude-haiku-5-5",
  content: [{ type: "text", text }],
  stop_reason: "end_turn",
  stop_sequence: null,
  usage: {
    input_tokens: 100,
    cache_creation_input_tokens: 300,
    cache_read_input_tokens: 5000,
    output_tokens: 200,
    cache_creation: { ephemeral_5m_input_tokens: 0, ephemeral_1h_input_tokens: 300 },
  },
});

export const responsesReply = (text = REPLY) => ({
  id: "resp_1",
  object: "response",
  created_at: 1_760_000_000,
  status: "completed",
  model: "gpt-6.1-terra",
  output: [
    { type: "message", id: "msg_1", status: "completed", role: "assistant", content: [{ type: "output_text", text, annotations: [] }] },
  ],
  usage: {
    input_tokens: 5420,
    input_tokens_details: { cached_tokens: 5000 },
    output_tokens: 200,
    output_tokens_details: { reasoning_tokens: 20 },
    total_tokens: 5620,
  },
});

export const chatReply = (text = REPLY, usage: Record<string, unknown> = {}) => ({
  id: "chatcmpl-1",
  object: "chat.completion",
  created: 1_760_000_000,
  model: "m",
  choices: [{ index: 0, message: { role: "assistant", content: text }, finish_reason: "stop" }],
  usage: {
    prompt_tokens: 5420,
    completion_tokens: 200,
    total_tokens: 5620,
    prompt_tokens_details: { cached_tokens: 5000 },
    ...usage,
  },
});
