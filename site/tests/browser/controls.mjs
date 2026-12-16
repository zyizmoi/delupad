// Every control changes something in view (or goes somewhere), and what was pressed stays put.
import { frame, open, run, settle, visitAll } from "./lib.mjs";

const SELECTOR = 'a[href], button, input, summary, [role="button"], [role="tab"], [role="option"]';

export async function controls(size) {
  const { page, ctx, errors, height, phone, width } = await open(size);
  await visitAll(page, height);
  const count = await page.evaluate((sel) => {
    window.__list = () => [...document.querySelectorAll(sel)].filter((e) => {
      const r = e.getBoundingClientRect(), s = getComputedStyle(e);
      return r.width > 1 && r.height > 1 && s.visibility !== "hidden" && s.display !== "none" && !e.closest("[hidden], [inert], .sr, .skip");
    });
    return window.__list().length;
  }, SELECTOR);
  const bad = [];
  for (let i = 0; i < count; i++) {
    const found = await page.evaluate((i) => {
      const e = window.__list()[i];
      if (!e) return false;
      window.__e = e;
      e.scrollIntoView({ block: "center", behavior: "instant" });
      return true;
    }, i);
    if (!found) break;
    // A link to another site goes somewhere by definition; pressing it would leave the page.
    if (await page.evaluate(() => /^(https?:|mailto:)/.test(window.__e.getAttribute("href") ?? ""))) continue;
    await frame(page);
    await run(page, 500);
    await settle(page);
    // What changes by itself (the question player) does not count for a press.
    const watch = () => page.evaluate(() => {
      window.__seen = new Set();
      window.__mo?.disconnect();
      window.__mo = new MutationObserver((list) => list.forEach((m) => { const e = m.target.nodeType === 1 ? m.target : m.target.parentElement; if (e) window.__seen.add(e); }));
      window.__mo.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
    });
    await watch();
    await run(page, 300);
    const before = await page.evaluate(() => {
      const e = window.__e, r = e.getBoundingClientRect();
      window.__noise = window.__seen;
      // A press may replace the control (a link inside a note, a note on the map): then the map,
      // or else its section, must stay.
      window.__chain = [e, e.closest(".bench__map"), e.closest("section, header, footer")].filter(Boolean).map((n) => [n, n.getBoundingClientRect().top]);
      let at = null;
      for (const [fx, fy] of [[0.5, 0.5], [0.2, 0.5], [0.8, 0.5], [0.5, 0.2], [0.5, 0.8]]) {
        const x = r.left + r.width * fx, y = r.top + r.height * fy, hit = document.elementFromPoint(x, y);
        if (hit && (e === hit || e.contains(hit))) { at = { x, y }; break; }
      }
      const on = e.matches('[aria-pressed="true"], [aria-selected="true"], [aria-current="true"]');
      return { at, on, y: scrollY, url: location.href, name: (e.textContent.trim() || e.getAttribute("aria-label") || e.getAttribute("placeholder") || e.tagName).replace(/\s+/g, " ").slice(0, 40), href: e.getAttribute("href"), own: e.matches("input"), inAsks: Boolean(e.closest("[data-asks]")) };
    });
    if (!before.at) { bad.push(`"${before.name}" is covered and cannot be pressed`); continue; }
    await watch();
    if (phone) await page.touchscreen.tap(before.at.x, before.at.y); else await page.mouse.click(before.at.x, before.at.y);
    await run(page, 300);
    await settle(page);
    const after = await page.evaluate(() => {
      const e = window.__e;
      const changed = [...window.__seen].filter((n) => {
        if (window.__noise.has(n) || e.contains(n) || n.closest(".sr")) return false;
        const r = n.getBoundingClientRect();
        return r.width > 1 && r.height > 1 && r.bottom > 0 && r.top < innerHeight;
      }).length;
      const still = window.__chain.find(([n]) => n.isConnected);
      return { changed, y: scrollY, url: location.href, moved: still ? Math.round(still[0].getBoundingClientRect().top - still[1]) : 0, own: e.matches("input") && (document.activeElement === e || e.type === "checkbox") };
    });
    const went = after.url !== before.url || Math.abs(after.y - before.y) > 4;
    const link = before.href !== null;
    // Allowed to change nothing: what is already chosen, a field or box (itself), a link to where you are.
    if (!after.changed && !(link && (went || before.href === "#top" || before.href?.startsWith("#"))) && !went && !before.on && !after.own) bad.push(`"${before.name}" changes nothing in view`);
    // In two columns the question card slides level with its underline, by design.
    if (!link && Math.abs(after.moved) > 2 && !(before.inAsks && width >= 960)) bad.push(`"${before.name}" moves ${after.moved} px under the pointer`);
    if (after.url.split("#")[0] !== before.url.split("#")[0]) { bad.push(`"${before.name}" left the page`); break; }
  }
  await ctx.close();
  if (count < 30) bad.push("only " + count + " controls found");
  return bad.concat(errors.filter((e) => !e.startsWith("asked another host")));
}
