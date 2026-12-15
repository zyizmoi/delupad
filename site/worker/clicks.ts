// The click endpoint of the site's Worker (index.ts). Each accepted click becomes one Workers Analytics Engine data point:
//   index1 = event name, blob1 = event name, blob2 = label, blob3 = section, blob4 = viewport (m/d),
//   blob5 = referrer host, double1 = 1.
// Nothing else is read or kept: no cookies, no client ids, no IP address, no user agent, no full URLs.
// Every field comes from a fixed list, so no free text from the page is ever stored.

/** The one method of an Analytics Engine dataset binding this Worker uses. */
export interface ClickDataset {
  writeDataPoint(point: { blobs?: string[]; doubles?: number[]; indexes?: string[] }): void;
}

export interface Env {
  ASSETS: { fetch(request: Request): Promise<Response> };
  /** Missing in a plain local run: clicks are then accepted and dropped. */
  CLICKS?: ClickDataset;
}

/** Every event the page may send, with the labels each allows ("" = no label). */
export const EVENTS: Readonly<Record<string, readonly string[]>> = {
  skip_link: [""],
  nav_home: [""],
  nav_beta: [""],
  foot_where_it_runs: [""],
  hero_meet_delu: [""],
  hero_try: [""],
  graph_mode: ["all", "tensions"],
  bench_ask: ["work", "torch", "rent"],
  underline_to_card: ["assume", "contra", "steel", "fallacy"],
  question_tab: ["assume", "contra", "steel", "fallacy"],
  questions_play: ["play", "pause"],
  next_click: [""],
  zed_link: [""],
  beta_download: [""],
  foot_home: [""],
  foot_top: [""],
  credit_link: [""],
};

/** The page's sections, plus the header and footer. */
export const SECTIONS: readonly string[] = ["nav", "hero", "delu", "writes", "graph", "try", "speed", "files", "beta", "footer", "other"];

export const MAX_BODY = 2048;
export const MAX_EVENTS = 10;
const HOST = /^[a-z0-9.-]{1,100}$/;

export interface Click { name: string; label: string; section: string; viewport: "m" | "d"; referrer: string }

/** Parses and checks one beacon body. Returns the clicks to count, or null when the body is malformed. */
export function parseClicks(body: string): Click[] | null {
  if (body.length === 0 || body.length > MAX_BODY) return null;
  let data: unknown;
  try { data = JSON.parse(body); } catch { return null; }
  if (typeof data !== "object" || data === null) return null;
  const { v, r, e } = data as { v?: unknown; r?: unknown; e?: unknown };
  if ((v !== "m" && v !== "d") || !Array.isArray(e) || e.length === 0 || e.length > MAX_EVENTS) return null;
  const referrer = typeof r === "string" && HOST.test(r) ? r : "";
  const out: Click[] = [];
  for (const item of e) {
    if (typeof item !== "object" || item === null) continue;
    const { n, l = "", s } = item as { n?: unknown; l?: unknown; s?: unknown };
    if (typeof n !== "string" || typeof l !== "string" || typeof s !== "string") continue;
    const labels = Object.hasOwn(EVENTS, n) ? EVENTS[n] : undefined;
    if (!labels || !labels.includes(l) || !SECTIONS.includes(s)) continue;
    out.push({ name: n, label: l, section: s, viewport: v, referrer });
  }
  return out.length > 0 ? out : null;
}

const empty = (status: number) => new Response(null, { status, headers: { "cache-control": "no-store" } });

/** POST /e: count the clicks in one beacon. Always answers without a body. */
export async function handleClicks(request: Request, env: Env): Promise<Response> {
  if (request.method !== "POST") return new Response(null, { status: 405, headers: { allow: "POST" } });
  // Same-origin only: the page posts to its own host.
  const origin = request.headers.get("origin");
  if (origin && origin !== new URL(request.url).origin) return empty(403);
  // The page does not send when these are set; honour them here too.
  if (request.headers.get("sec-gpc") === "1" || request.headers.get("dnt") === "1") return empty(204);
  const length = Number(request.headers.get("content-length") ?? "0");
  if (length > MAX_BODY) return empty(413);
  const body = await request.text();
  const clicks = parseClicks(body);
  if (!clicks) return empty(400);
  for (const c of clicks) {
    env.CLICKS?.writeDataPoint({ indexes: [c.name], blobs: [c.name, c.label, c.section, c.viewport, c.referrer], doubles: [1] });
  }
  return empty(204);
}
