// The small app's card and map: no hole under a short note, and nothing gets lost on the map.
import { frame, goTo, open, run, settle } from "./lib.mjs";

export async function notes(size) {
  const { page, ctx, errors, phone, width } = await open(size);
  const bad = [];
  await goTo(page, ".bench__map");
  const names = await page.evaluate(() => [...document.querySelectorAll(".node")].map((n) => n.dataset.go));
  const heights = new Set();
  for (const name of names) {
    const top = await page.evaluate((n) => {
      const top = document.querySelector(".bench__map").getBoundingClientRect().top;
      document.querySelector(`.node[data-go="${n}"]`).click();
      return top;
    }, name);
    await frame(page);
    await run(page, 500);
    await settle(page);
    const now = await page.evaluate(() => {
      const card = document.querySelector(".bench__note"), box = card.getBoundingClientRect();
      const last = Math.max(...[...card.children].filter((e) => e.getClientRects().length).map((e) => e.getBoundingClientRect().bottom));
      return { hole: Math.round(box.bottom - parseFloat(getComputedStyle(card).paddingBottom) - last), height: Math.round(box.height), top: document.querySelector(".bench__map").getBoundingClientRect().top };
    });
    heights.add(now.height);
    if (width < 960 && now.hole > 2) bad.push(`"${name}" leaves ${now.hole} px empty under it`);
    if (Math.abs(now.top - top) > 2) bad.push(`opening "${name}" moves the map ${Math.round(now.top - top)} px`);
  }
  if (width >= 960 && heights.size > 1) bad.push("beside the map the card changes height: " + [...heights]);

  const at = (n) => page.evaluate((n) => {
    const node = document.querySelector(`.node[data-go="${n}"]`), d = node.querySelector("i").getBoundingClientRect(), l = node.querySelector("span").getBoundingClientRect(), m = document.querySelector(".bench__map").getBoundingClientRect();
    return { x: d.left + d.width / 2, y: d.top + d.height / 2, left: node.style.left, top: node.style.top, map: { left: m.left, top: m.top, right: m.right, bottom: m.bottom }, inside: l.left >= m.left && l.right <= m.right && l.bottom <= m.bottom && d.top >= m.top };
  }, n);
  await goTo(page, ".bench__map", 300);
  if (phone) {
    // A finger that lands on a note scrolls the page; the note stays where it is.
    const from = await at("Evening runs"), y = await page.evaluate(() => scrollY);
    const cdp = await ctx.newCDPSession(page);
    await cdp.send("Input.synthesizeScrollGesture", { x: from.x, y: from.y, yDistance: -150, gestureSourceType: "touch", speed: 1600 });
    const to = await at("Evening runs");
    if ((await page.evaluate(() => scrollY)) - y < 100) bad.push("a swipe that starts on a note does not scroll the page");
    if (to.left !== from.left || to.top !== from.top) bad.push("a swipe drags a note away");
  } else {
    // Dragged past every corner, a note keeps its dot and its name inside the map.
    for (const [cx, cy] of [["left", "top"], ["right", "top"], ["right", "bottom"], ["left", "bottom"]]) {
      const from = await at("Running kit");
      await page.mouse.move(from.x, from.y);
      await page.mouse.down();
      await page.mouse.move(from.map[cx], from.map[cy], { steps: 6 });
      await page.mouse.up();
      const to = await at("Running kit");
      if (to.left === from.left && to.top === from.top) bad.push("dragging moves nothing");
      if (!to.inside) bad.push(`dragged to the ${cy} ${cx}, the name is cut off`);
    }
  }
  await ctx.close();
  return bad.concat(errors);
}
