// One browser per engine, a page per check, at most four at a time. The built page is served
// from memory on http://site.test/ and time is Playwright's fake clock: nothing here sleeps.
import { chromium, webkit } from "playwright";
import { join, extname } from "node:path";

export const DIST = process.env.CHECK_DIST ?? "../target/site-check";
export const engines = { chromium, webkit };
export const sizes = { "320": [320, 700], "390": [390, 844], "768": [768, 1024], "900": [900, 1000], "1352": [1352, 1370], "1440": [1440, 900] };
const started = {};
export const browser = (engine) => (started[engine] ??= engines[engine].launch());
export const closeAll = async () => { for (const b of Object.values(started)) await (await b).close(); };

/** The headers the host will send (dist/_headers), so a blocked script or style shows here. */
async function headers() {
  const text = await Bun.file(join(DIST, "_headers")).text();
  return Object.fromEntries([...text.matchAll(/^ +([\w-]+): (.+)$/gm)].map(([, name, value]) => [name, value]));
}

/** A real server on a port of the system's choosing, for what routed pages cannot do: WebKit
 * puts a reloaded page's scroll position back only with one. */
export async function serve() {
  const safety = await headers();
  return Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    async fetch(request) {
      const path = decodeURIComponent(new URL(request.url).pathname);
      const file = Bun.file(join(DIST, path.endsWith("/") ? path + "index.html" : path));
      return (await file.exists()) ? new Response(file, { headers: safety }) : new Response("", { status: 404 });
    },
  });
}

/** A loaded page with its clock stopped. `run` moves time on. */
export async function open(size, { engine = "chromium", reduced = false, clock = true, path = "", js = true, init, base = "http://site.test/" } = {}) {
  const [width, height] = sizes[size];
  const phone = width < 600 && engine === "chromium";
  const ctx = await (await browser(engine)).newContext({ viewport: { width, height }, reducedMotion: reduced ? "reduce" : "no-preference", hasTouch: phone, isMobile: phone, javaScriptEnabled: js });
  const safety = await headers();
  const errors = [];
  // No routing at all with a real server: WebKit does not restore a reload while it is on.
  if (base === "http://site.test/") await ctx.route((u) => true, async (route) => {
    const url = new URL(route.request().url());
    if (url.hostname !== "site.test") { errors.push("asked another host: " + url.host); return route.abort(); }
    const file = Bun.file(join(DIST, decodeURIComponent(url.pathname.endsWith("/") ? url.pathname + "index.html" : url.pathname)));
    if (!(await file.exists())) return route.fulfill({ status: 404, body: "" });
    await route.fulfill({ body: Buffer.from(await file.arrayBuffer()), headers: safety, contentType: extname(file.name) === ".js" ? "text/javascript" : file.type });
  });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  if (clock) await page.clock.install({ time: 0 });
  // After the clock, so it can wrap the clock's own functions.
  if (init) await page.addInitScript(init);
  await page.goto(base + path, { waitUntil: "load" });
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  if (clock) await page.clock.pauseAt(30_000);
  return { page, ctx, errors, width, height, phone };
}

export const run = (page, ms) => page.clock.runFor(ms);
/** One real painted frame: scroll events and observers are delivered by the engine, not by the clock. */
export const frame = (page) => page.screenshot({ clip: { x: 0, y: 0, width: 1, height: 1 } });
/** CSS animations and transitions keep their own time: finish them (end them, if endless). */
export const settle = (page) => page.evaluate(() => document.getAnimations().forEach((a) => { try { a.finish(); } catch { a.cancel(); } }));
/** Scrolls an element to the middle and lets what that starts (entrances, players) happen. */
export async function goTo(page, selector, ms = 2500) {
  await page.evaluate((s) => document.querySelector(s).scrollIntoView({ block: "center", behavior: "instant" }), selector);
  await frame(page);
  await run(page, ms);
  await settle(page);
}
/** Time moves on until the page says so. */
export async function until(page, state, arg, limit = 20_000) {
  for (let t = 0; t <= limit; t += 100) {
    if (await page.evaluate(state, arg)) return;
    await frame(page);
    await run(page, 100);
  }
  throw new Error("state never reached: " + state);
}
/** To the bottom in steps and back, so everything that enters once has entered. */
export async function visitAll(page, height) {
  const end = await page.evaluate(() => document.documentElement.scrollHeight);
  for (let y = 0; y < end; y += height * 0.6) { await page.evaluate((y) => scrollTo({ top: y, behavior: "instant" }), y); await frame(page); await run(page, 120); }
  await page.evaluate(() => scrollTo({ top: document.documentElement.scrollHeight, behavior: "instant" }));
  await frame(page);
  await run(page, 2500);
  await settle(page);
}
