// The thought scene, stepped frame by frame: black words, words on words, thoughts on the
// screen, and the same contact list as the solver gives in plain bun.
import { simulate } from "../../src/scripts/thoughts-sim.ts";
import { scenes } from "../scene-setup.ts";
import { DIST, frame, open, run, until } from "./lib.mjs";
import { blackWords, thoughts } from "./probes.js";

export async function scene(size, engine = "chromium") {
  const { page, ctx, errors, width, height } = await open(size, { engine, path: "?speedqa" });
  const top = width >= 960 ? 236 : 160;
  const place = async (at) => { await page.evaluate((at) => scrollBy({ top: document.querySelector("[data-speed-slot]").getBoundingClientRect().top - at, behavior: "instant" }), at); await frame(page); };
  // Built while still a screen below the fold, so nothing is built as it arrives.
  await place(height * 2);
  await until(page, () => Boolean(window.__sp), null);
  const early = await page.evaluate(() => window.__sp().T);
  await place(top);
  const sum = { frames: 0, dark: 0, light: 0, seen: 0, touch: 0, outside: 0, textCross: 0, flyCross: 0, ownCross: 0, flyFly: 0, below: 0, cut: 0, dots: 0, deepAfter: 0, pageThru: 0, minPx: 99 };
  const who = new Set();
  const probe = `(() => ({ b: (${blackWords})(), t: (${thoughts})() }))()`;
  let done = false;
  for (let i = 0; i < 400 && !done; i++) {
    await run(page, 16);
    const { b, t } = await page.evaluate(probe);
    done = Boolean(b?.done);
    if (done || !t || t.done) continue;
    sum.frames++;
    sum.dark += b.dark > 0; sum.light += b.light > 0; sum.seen += b.words > 0;
    for (const k of ["touch", "outside", "textCross", "flyCross", "ownCross", "flyFly", "below"]) sum[k] += t[k] > 0;
    if (t.T > -0.3 && t.T < -0.02) sum.minPx = Math.min(sum.minPx, t.minPx);
    sum.cut += t.cut; sum.dots += t.dots; sum.pageThru = Math.max(sum.pageThru, t.pageThru);
    if (t.T > 0.2) sum.deepAfter = Math.max(sum.deepAfter, t.deep);
    for (const x of t.who) who.add(x);
  }
  const bad = ["dark", "light", "touch", "outside", "textCross", "flyCross", "ownCross", "flyFly", "below", "cut", "dots"].filter((k) => sum[k]).map((k) => `${k} in ${sum[k]} frame(s)`);
  if (!done || sum.frames < 60 || sum.seen < 30) bad.push(`the scene did not play through (${sum.frames} frames, done=${done})`);
  if (early !== null) bad.push("the scene started before it was on screen");
  if (sum.deepAfter > 20) bad.push("thoughts " + Math.round(sum.deepAfter) + " units inside each other");
  if (sum.pageThru > 8) bad.push("the page goes through a thought");
  if (sum.minPx < 13) bad.push("thought text " + sum.minPx.toFixed(1) + " px");
  if (who.size && bad.length) bad.push("e.g. " + [...who].slice(0, 4).join("; "));
  // At these widths the walls need no measuring, so plain bun must get the very same hits.
  if (engine === "chromium" && ["320", "390", "1352", "1440"].includes(size)) {
    const name = width >= 960 ? "wide" : width < 600 ? "small" : "phone";
    const plain = simulate(scenes(await Bun.file(DIST + "/index.html").text()).find((s) => s.name === name).setup).contacts;
    const shown = await page.evaluate(() => window.__sp().contacts);
    if (JSON.stringify(plain) !== JSON.stringify(shown)) bad.push("the page's contact list differs from tests/scene-setup.ts");
  }
  await ctx.close();
  return bad.concat(errors);
}
