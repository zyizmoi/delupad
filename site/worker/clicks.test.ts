import { describe, expect, test } from "bun:test";
import worker from "./index";
import { EVENTS, MAX_BODY, handleClicks, parseClicks, type Env } from "./clicks";

function env() {
  const points: { blobs?: string[]; doubles?: number[]; indexes?: string[] }[] = [];
  const e: Env = { ASSETS: { fetch: async () => new Response("asset") }, CLICKS: { writeDataPoint: (p) => void points.push(p) } };
  return { e, points };
}
const post = (body: string, headers: Record<string, string> = {}) =>
  new Request("https://beta.example.com/e", { method: "POST", body, headers: { "content-type": "text/plain", origin: "https://beta.example.com", ...headers } });
const beacon = (e: unknown[], extra: Record<string, unknown> = {}) => JSON.stringify({ v: "m", r: "news.ycombinator.com", e, ...extra });

describe("POST /e", () => {
  test("writes one data point per allowed click, with fixed fields only", async () => {
    const { e, points } = env();
    const res = await handleClicks(post(beacon([{ n: "hero_meet_delu", s: "hero" }, { n: "graph_mode", l: "tensions", s: "graph" }])), e);
    expect(res.status).toBe(204);
    expect(points).toEqual([
      { indexes: ["hero_meet_delu"], blobs: ["hero_meet_delu", "", "hero", "m", "news.ycombinator.com"], doubles: [1] },
      { indexes: ["graph_mode"], blobs: ["graph_mode", "tensions", "graph", "m", "news.ycombinator.com"], doubles: [1] },
    ]);
  });
  test("drops unknown events, labels and sections, keeps the rest", async () => {
    const { e, points } = env();
    await handleClicks(post(beacon([{ n: "evil", s: "hero" }, { n: "graph_mode", l: "free text", s: "graph" }, { n: "nav_beta", s: "nowhere" }, { n: "nav_beta", s: "nav" }])), e);
    expect(points.map((p) => p.blobs?.[0])).toEqual(["nav_beta"]);
  });
  test("rejects malformed and oversized bodies without writing", async () => {
    const { e, points } = env();
    for (const body of ["", "nope", "[]", JSON.stringify({ v: "x", e: [{ n: "nav_beta", s: "nav" }] }), beacon([]), beacon(Array(11).fill({ n: "nav_beta", s: "nav" })), "x".repeat(MAX_BODY + 1)]) {
      expect((await handleClicks(post(body), e)).status).toBe(400);
    }
    expect((await handleClicks(post("{}", { "content-length": String(MAX_BODY + 1) }), e)).status).toBe(413);
    expect(points).toHaveLength(0);
  });
  test("an underline click keeps its kind", () => {
    expect(parseClicks(beacon([{ n: "underline_to_card", l: "contra", s: "delu" }]))?.[0]?.label).toBe("contra");
    expect(parseClicks(beacon([{ n: "underline_to_card", l: "other", s: "delu" }]))).toBeNull();
  });
  test("the question player's events keep their labels", () => {
    expect(parseClicks(beacon([{ n: "questions_play", l: "pause", s: "delu" }]))?.[0]?.label).toBe("pause");
    expect(parseClicks(beacon([{ n: "question_tab", l: "steel", s: "delu" }]))?.[0]?.label).toBe("steel");
    expect(parseClicks(beacon([{ n: "questions_play", l: "stop", s: "delu" }]))).toBeNull();
  });
  test("the hero's two buttons and the bench questions keep their labels", () => {
    expect(parseClicks(beacon([{ n: "hero_try", s: "hero" }]))?.[0]?.name).toBe("hero_try");
    expect(parseClicks(beacon([{ n: "bench_ask", l: "rent", s: "try" }]))?.[0]?.label).toBe("rent");
    expect(parseClicks(beacon([{ n: "bench_ask", l: "flat", s: "try" }]))).toBeNull();
    expect(parseClicks(beacon([{ n: "hero_where_it_runs", s: "hero" }]))).toBeNull();
    expect(parseClicks(beacon([{ n: "nav_beta", s: "promise" }]))).toBeNull();
  });
  test("next has no label and refuses one", () => {
    expect(parseClicks(beacon([{ n: "next_click", s: "delu" }]))?.[0]?.name).toBe("next_click");
    expect(parseClicks(beacon([{ n: "next_click", l: "steel", s: "delu" }]))).toBeNull();
  });
  test("a bad referrer is blanked, not stored", () => {
    expect(parseClicks(beacon([{ n: "nav_beta", s: "nav" }], { r: "https://x.com/path?q=1" }))?.[0]?.referrer).toBe("");
  });
  test("honours Global Privacy Control and Do Not Track", async () => {
    const { e, points } = env();
    expect((await handleClicks(post(beacon([{ n: "nav_beta", s: "nav" }]), { "sec-gpc": "1" }), e)).status).toBe(204);
    expect((await handleClicks(post(beacon([{ n: "nav_beta", s: "nav" }]), { dnt: "1" }), e)).status).toBe(204);
    expect(points).toHaveLength(0);
  });
  test("refuses other origins and other methods", async () => {
    const { e } = env();
    expect((await handleClicks(post(beacon([{ n: "nav_beta", s: "nav" }]), { origin: "https://elsewhere.example" }), e)).status).toBe(403);
    expect((await handleClicks(new Request("https://beta.example.com/e"), e)).status).toBe(405);
  });
  test("works with no dataset bound", async () => {
    const res = await handleClicks(post(beacon([{ n: "nav_beta", s: "nav" }])), { ASSETS: { fetch: async () => new Response() } });
    expect(res.status).toBe(204);
  });
  test("every other path is served from the assets", async () => {
    const { e } = env();
    expect(await (await worker.fetch(new Request("https://beta.example.com/"), e)).text()).toBe("asset");
  });
  test("index values fit Analytics Engine's 96-byte limit", () => {
    for (const name of Object.keys(EVENTS)) expect(new TextEncoder().encode(name).length).toBeLessThanOrEqual(96);
  });
});
