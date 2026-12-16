// How the visitor gets there: the idle page, a reload or "back" mid-page, a resize in the
// middle of the scene, no JavaScript, and the pair's one announcement.
import { frame, goTo, open, run, serve, settle, until, visitAll } from "./lib.mjs";

const COUNT = `window.__frames = 0; const raf = window.requestAnimationFrame.bind(window); window.requestAnimationFrame = (f) => raf((t) => { window.__frames++; f(t); });`;

/** A finished page asks for no frame: nothing runs while nobody does anything. */
export async function idle(size) {
  const { page, ctx, errors, height } = await open(size, { init: COUNT });
  const bad = [];
  const still = async (where) => {
    // What the engine itself still owes (an observer's first report) comes with a real frame.
    await frame(page);
    await run(page, 40_000);
    await page.evaluate(() => (window.__frames = 0));
    await run(page, 2000);
    const n = await page.evaluate(() => window.__frames);
    if (n) bad.push(`${n} frame callbacks in 2 s, ${where}`);
  };
  await still("just loaded");
  await visitAll(page, height);
  for (const at of ["[data-asks]", "[data-gx]", "#speed", ".foot"]) { await goTo(page, at); await still("at " + at); }
  await ctx.close();
  return bad.concat(errors);
}

/** With reduced motion: none at all, from the first moment. */
export async function idleReduced(size) {
  const { page, ctx, errors, height } = await open(size, { reduced: true, init: COUNT });
  await visitAll(page, height);
  await goTo(page, "[data-asks]");
  await run(page, 2000);
  const n = await page.evaluate(() => window.__frames);
  await ctx.close();
  return (n ? [n + " frame callbacks with reduced motion"] : []).concat(errors);
}

/** Reload, and back, with the drawing part in view or passed: never an empty space. */
export async function reload(size, engine = "chromium") {
  const server = await serve();
  const base = `http://127.0.0.1:${server.port}/`;
  const { page, ctx, errors, height } = await open(size, { engine, clock: false, base });
  const bad = [];
  // Where the drawing's top sits, in window heights: half above the fold, half below, gone.
  for (const [name, top] of [["half below", 0.6], ["half above", -0.3], ["passed", -2]]) {
    for (const how of ["reload", "back"]) {
      await page.evaluate((top) => scrollTo({ top: document.querySelector("[data-speed-slot]").getBoundingClientRect().top + scrollY - innerHeight * top, behavior: "instant" }), top);
      await frame(page);
      // The one fixed wait in the suite: WebKit writes the position to its history a moment after a
      // scroll, and nothing on the page says when.
      if (engine === "webkit") await page.waitForTimeout(600);
      const was = await page.evaluate(() => scrollY);
      if (how === "reload") await page.reload({ waitUntil: "load" });
      else { await page.goto(base + "favicon.svg"); await page.goBack({ waitUntil: "load" }); }
      try {
        // Near enough: WebKit keeps the same words in view as sections above take their height.
        await page.waitForFunction((was) => Math.abs(scrollY - was) < 300, was, { timeout: 5000 });
      } catch {
        bad.push(`${how}, ${name}: the position was not restored (${was} -> ${await page.evaluate(() => scrollY)})`);
        continue;
      }
      try {
        await page.waitForFunction(() => {
          const slot = document.querySelector("[data-speed-slot]");
          const sheet = [...slot.querySelectorAll(".sheet")].find((e) => e.closest("svg").clientWidth > 0);
          const r = slot.getBoundingClientRect();
          // Far off screen the drawing may still be unbuilt: it is looked at when scrolled back.
          if (r.bottom < -innerHeight * 1.5) return true;
          return (slot.classList.contains("is-playing") || slot.classList.contains("is-done")) && getComputedStyle(sheet).visibility === "visible";
        }, null, { timeout: 5000 });
        if (top <= -2) {
          await page.evaluate(() => document.querySelector("[data-speed-slot]").scrollIntoView({ block: "center", behavior: "instant" }));
          await page.waitForFunction(() => document.querySelector("[data-speed-slot]").classList.contains("is-done"), null, { timeout: 8000 });
        }
      } catch {
        bad.push(`${how}, ${name}: the drawing stays empty`);
      }
    }
  }
  await ctx.close();
  server.stop(true);
  return bad.concat(errors);
}

/** A resize in the middle of the scene: the same drawing plays on, another one ends finished. */
export async function resize(size) {
  const bad = [];
  for (const [to, plays] of [[[420, 844], true], [[700, 1000], false], [[1352, 1370], false]]) {
    const { page, ctx, errors } = await open(size);
    await page.evaluate(() => scrollBy({ top: document.querySelector("[data-speed-slot]").getBoundingClientRect().top - 160, behavior: "instant" }));
    await until(page, () => document.querySelector("[data-speed-slot]").classList.contains("is-playing"), null);
    await run(page, 500);
    await page.setViewportSize({ width: to[0], height: to[1] });
    await frame(page);
    await run(page, 300);
    const done = await page.evaluate(() => document.querySelector("[data-speed-slot]").classList.contains("is-done"));
    if (done === plays) bad.push(`at ${to[0]} wide the scene ${done ? "ended" : "did not end"}`);
    await page.evaluate(() => document.querySelector("[data-speed-slot]").scrollIntoView({ block: "center", behavior: "instant" }));
    await frame(page);
    await until(page, () => document.querySelector("[data-speed-slot]").classList.contains("is-done"), null);
    const lines = await page.evaluate(() => [...document.querySelectorAll(".cloud-svg")].filter((s) => s.clientWidth > 0).flatMap((s) => [...s.querySelectorAll(".home-line")]).filter((l) => getComputedStyle(l).opacity === "1").length);
    if (lines !== 4) bad.push(`after a resize to ${to[0]} the finished page has ${lines} of 4 lines`);
    bad.push(...errors);
    await ctx.close();
  }
  return bad;
}

/** No JavaScript: everything is there, finished. */
export async function noScript(size) {
  const { page, ctx, errors } = await open(size, { clock: false, js: false });
  const bad = await page.evaluate(() => {
    const out = [];
    const shown = (e) => {
      for (let n = e; n; n = n.parentElement) { const s = getComputedStyle(n); if (s.display === "none" || s.visibility === "hidden" || Number(s.opacity) === 0) return false; }
      return true;
    };
    for (const e of document.querySelectorAll("h1, h2, h3, [data-note] .note__q, .foot__line")) if (e.getClientRects().length && !e.closest(".sr") && !shown(e)) out.push(`"${e.textContent.trim().slice(0, 30)}" is hidden`);
    if ([...document.querySelectorAll("[data-note]")].filter(shown).length !== 4) out.push("not all four questions show");
    const svg = [...document.querySelectorAll(".cloud-svg")].find((s) => s.clientWidth > 0);
    if (![...svg.querySelectorAll(".sheet, .home-line, .bullet")].every(shown)) out.push("the pad is not finished");
    if (document.documentElement.scrollWidth > innerWidth) out.push("sideways scroll");
    return out;
  });
  await ctx.close();
  return bad.concat(errors);
}

/** The found pair is announced by a change, not by the section arriving. */
export async function pair(size) {
  const { page, ctx, errors } = await open(size);
  await page.evaluate(() => {
    window.__said = 0;
    new MutationObserver((list) => (window.__said += list.filter((m) => m.type === "childList").length)).observe(document.querySelector("[data-b-pair]"), { childList: true, subtree: true, characterData: true });
  });
  await goTo(page, ".bench__asked");
  await run(page, 2000);
  await settle(page);
  const bad = [];
  if (await page.evaluate(() => window.__said)) bad.push("the pair is written again when the section arrives");
  for (let i = 0; i < 3; i++) {
    const wrong = await page.evaluate(() => {
      const b = document.querySelector("[data-play]");
      // Read before the press, as the click counter does: it names what the press does.
      const out = b.dataset.evLabel !== b.getAttribute("aria-label").toLowerCase();
      b.click();
      return out;
    });
    if (wrong) { bad.push("the play button's count label names the wrong action"); break; }
  }
  await ctx.close();
  return bad.concat(errors);
}
