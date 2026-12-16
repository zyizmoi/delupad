// Layout, the question card, the small app by keyboard, and reduced motion.
import { frame, goTo, open, run, settle, until, visitAll } from "./lib.mjs";

/** No sideways scroll, and everything that enters has entered. */
export async function layout(size) {
  const { page, ctx, errors, height } = await open(size);
  await visitAll(page, height);
  const bad = await page.evaluate(() => {
    const out = [];
    const over = document.documentElement.scrollWidth - innerWidth;
    if (over > 0) out.push("sideways scroll of " + over + " px");
    // The page clips what sticks out, so scrollWidth alone never shows it: look for text and
    // controls past an edge, unless a box of their own clips or scrolls them.
    for (const e of document.querySelectorAll("h1, h2, h3, p, li, td, a[href], button, input")) {
      const r = e.getBoundingClientRect();
      if (r.width < 2 || (r.right <= innerWidth + 1 && r.left >= -1) || getComputedStyle(e).visibility === "hidden" || e.closest(".sr, .skip, [inert]")) continue;
      let boxed = false;
      for (let n = e.parentElement; n && n !== document.body && !boxed; n = n.parentElement) boxed = getComputedStyle(n).overflowX !== "visible";
      if (!boxed) { out.push(`"${(e.textContent || e.tagName).trim().slice(0, 30)}" sticks out sideways`); break; }
    }
    for (const e of document.querySelectorAll("h1, h2, h3, p, li, td")) {
      if (!e.getClientRects().length || e.closest(".asks .note:not(.is-active)") || (e.classList.contains("draft__p") && !e.classList.contains("is-shown"))) continue;
      let o = 1;
      for (let n = e; n; n = n.parentElement) o *= Number(getComputedStyle(n).opacity);
      if (o < 0.999) { out.push(`"${e.textContent.trim().slice(0, 30)}" stays at opacity ${o.toFixed(2)}`); break; }
    }
    return out;
  });
  await ctx.close();
  return bad.concat(errors);
}

/** One column: stepping through the four questions moves no button. */
export async function stays(size) {
  const { page, ctx, errors } = await open(size);
  await goTo(page, "[data-asks]");
  const places = new Set();
  for (let i = 0; i < 5; i++) {
    await settle(page);
    places.add(await page.evaluate(() => JSON.stringify([...document.querySelectorAll("[data-asks] [role=tab], [data-next]")].map((e) => [Math.round(e.getBoundingClientRect().left), Math.round(e.getBoundingClientRect().top + scrollY)]))));
    await page.evaluate(() => document.querySelector("[data-next]").click());
    await frame(page);
    await run(page, i % 2 ? 700 : 4000);
  }
  await ctx.close();
  return (places.size > 1 ? ["the question tabs or Next move as the question changes"] : []).concat(errors);
}

/** The question tabs, find, @ and # by keyboard. */
export async function keyboard(size) {
  const { page, ctx, errors } = await open(size);
  const bad = [];
  const at = (sel) => goTo(page, sel, 600);
  const want = async (what, state) => { try { await until(page, state, null, 3000); } catch { bad.push(what); } };
  await at("[data-asks]");
  await page.focus("#t-0");
  await page.keyboard.press("ArrowRight");
  await want("ArrowRight does not reach the next question", () => document.querySelector(".note.is-active").id === "q-1" && document.activeElement.id === "t-1");
  await at("#b-find");
  await page.fill("#b-find", "run");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await want("find + Enter does not open the highlighted note", () => document.querySelector("[data-b-title]").textContent === "Evening runs");
  await at("#b-in");
  await page.fill("#b-in", "See @station");
  await page.keyboard.press("Enter");
  await want("@ does not link a note", () => [...document.querySelectorAll(".bench__note .cite")].some((e) => e.textContent === "Station flat"));
  await page.fill("#b-in", "Weekend #winter");
  await page.keyboard.press("Enter");
  await want("# does not add a tag", () => document.querySelector("[data-b-tags]").textContent.includes("#winter"));
  await ctx.close();
  return bad.concat(errors);
}

/** Reduced motion: everything finished and still, and the switches work. */
export async function reduced(size) {
  const { page, ctx, errors, height } = await open(size, { reduced: true });
  const bad = await page.evaluate(() => {
    const out = [];
    const shown = (e) => getComputedStyle(e).display !== "none" && getComputedStyle(e).visibility !== "hidden" && Number(getComputedStyle(e).opacity) === 1;
    if (document.documentElement.classList.contains("motion")) out.push("the motion class is on");
    if (!document.querySelector("[data-play]").hidden) out.push("Play shows");
    const svg = [...document.querySelectorAll(".cloud-svg")].find((s) => s.clientWidth > 0);
    if (![...svg.querySelectorAll(".sheet, .home-line, .bullet")].every(shown)) out.push("the pad is not finished");
    if ([...svg.querySelectorAll(".thought-cloud")].some((e) => e.getClientRects().length && getComputedStyle(e).display !== "none")) out.push("thoughts show");
    return out;
  });
  await visitAll(page, height);
  await goTo(page, "[data-asks]");
  for (let i = 0; i < 4; i++) {
    await page.evaluate(() => document.querySelector("[data-next]").click());
    // The white card must cover its text at once (it once did not, for a moment).
    const short = await page.evaluate(() => {
      const card = document.querySelector(".note.is-active");
      const surface = card.getBoundingClientRect().width && getComputedStyle(card, "::before").content !== "none" ? card : card.closest(".asks__panel");
      const top = surface.getBoundingClientRect().top, h = parseFloat(getComputedStyle(surface, "::before").height);
      const bottom = Math.max(...[...card.querySelectorAll(".note__kind, .note__quote, .note__q, .thread__you, .thread__them")].map((e) => e.getBoundingClientRect().bottom));
      return Math.round(bottom - (top + h));
    });
    if (short > 2) { bad.push(`the question card ends ${short} px above its text`); break; }
  }
  await page.evaluate(() => document.querySelector('[data-gx-btn="ten"]').click());
  if ((await page.evaluate(() => document.querySelector("[data-gx]").dataset.mode)) !== "ten") bad.push("the graph switch does nothing");
  await ctx.close();
  return bad.concat(errors);
}
