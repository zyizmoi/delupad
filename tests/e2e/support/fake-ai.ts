import type { BrowserContext } from '@playwright/test';

/** One comment the fake model makes. `quote` must be words of a paragraph the app sends. */
export type Comment = { quote: string; title: string; body: string; question: string };

/** What the fake model was asked, and what it is to answer. A flow sets the answers. */
export type FakeAi = {
  /** The body of every request for a read or a reply. */
  asked: string[];
  /** Every other request that tried to leave the page's server. */
  cut: string[];
  comments: Comment[];
  reply: string;
  /** An HTTP status to refuse with, instead of answering. */
  refuse?: number;
};

/**
 * Keeps every request on the page's own server, and answers the AI ones from here.
 *
 * A FAST web build's "via dev proxy" provider (`?debug&ai=proxy`) posts to a loopback address with a
 * placeholder key. Playwright's router takes that request inside the browser, so no proxy runs, no
 * port is opened and no real key exists. Everything else off the page's origin is cut.
 * https://playwright.dev/docs/network
 */
export async function fakeAi(context: BrowserContext, origin: string): Promise<FakeAi> {
  const ai: FakeAi = { asked: [], cut: [], comments: [], reply: '' };
  await context.route(
    (url) => url.origin !== origin,
    (route) => {
      ai.cut.push(route.request().url());
      return route.abort();
    },
  );
  // The later route wins. https://playwright.dev/docs/api/class-browsercontext#browser-context-route
  await context.route(
    (url) => url.hostname === '127.0.0.1' && url.pathname.endsWith('/openai/v1/responses'),
    (route) => {
      const body = route.request().postData() ?? '';
      ai.asked.push(body);
      const headers = { 'access-control-allow-origin': '*' };
      if (ai.refuse) return route.fulfill({ status: ai.refuse, headers, json: { error: { message: 'refused' } } });
      const request: Request = JSON.parse(body);
      // A reply to a comment asks for `{"reply"}` in one piece; a read asks for comments, streamed.
      const text = request.text.format.schema.properties.reply
        ? JSON.stringify({ reply: ai.reply })
        : critique(request, ai.comments);
      return route.fulfill({
        status: 200,
        headers,
        ...(request.stream
          ? { contentType: 'text/event-stream', body: stream(text) }
          : { json: answer('completed', [item('completed', [part(text)])]) }),
      });
    },
  );
  return ai;
}

type Request = {
  stream?: boolean;
  text: { format: { schema: { properties: Record<string, unknown> } } };
  input: { content: { text?: string }[] }[];
};

/** The reader's answer schema, with each comment put on the paragraph that holds its quote. */
function critique(request: Request, comments: Comment[]) {
  const sent = request.input.flatMap((m) => m.content.map((c) => c.text ?? '')).join('');
  const paragraphs = [...sent.matchAll(/<p id="([^"]+)">\n([\s\S]*?)\n<\/p>/g)];
  const annotations = comments.map((c) => {
    const holder = paragraphs.find(([, , text]) => text.includes(c.quote));
    if (!holder) throw new Error(`the app sent no paragraph with "${c.quote}"`);
    return {
      block_id: holder[1],
      quote: c.quote,
      kind: 'assumption',
      fallacy_name: '',
      severity: 'moderate',
      confidence: 'high',
      title: c.title,
      body: c.body,
      question_for_author: c.question,
      sources: [],
    };
  });
  return JSON.stringify({ annotations, nothing_to_flag: annotations.length === 0 });
}

// The OpenAI Responses shapes, as in crates/delu-llm/mock/mod.rs.
const part = (text: string) => ({ type: 'output_text', text, annotations: [] });
const item = (status: string, content: object[]) => ({ type: 'message', id: 'msg_1', role: 'assistant', status, content });
const answer = (status: string, output: object[]) => ({
  id: 'resp_1', object: 'response', created_at: 1, status, model: 'fake', output,
  usage: { input_tokens: 100, output_tokens: 50, total_tokens: 150, input_tokens_details: { cached_tokens: 0 }, output_tokens_details: { reasoning_tokens: 0 } },
});

function stream(text: string) {
  const at = { item_id: 'msg_1', output_index: 0, content_index: 0 };
  const done = item('completed', [part(text)]);
  const events: [string, object][] = [
    ['response.created', { response: answer('in_progress', []) }],
    ['response.output_item.added', { output_index: 0, item: item('in_progress', []) }],
    ['response.content_part.added', { ...at, part: part('') }],
    ['response.output_text.delta', { ...at, delta: text }],
    ['response.output_text.done', { ...at, text }],
    ['response.content_part.done', { ...at, part: part(text) }],
    ['response.output_item.done', { output_index: 0, item: done }],
    ['response.completed', { response: answer('completed', [done]) }],
  ];
  return events
    .map(([type, data], n) => `event: ${type}\ndata: ${JSON.stringify({ type, sequence_number: n, ...data })}\n\n`)
    .join('');
}
