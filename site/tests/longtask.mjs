// No task over 100 ms while the page loads and is scrolled, in real time and on its own.
// A busy machine makes this meaningless, so over a load of 12 it is reported, not judged.
import { loadavg } from "node:os";
import { closeAll, open } from "./browser/lib.mjs";

const limit = Number(process.env.LOAD_LIMIT ?? 12);
const load = loadavg()[0];
let worst = [];
for (const size of ["1440", "390"]) {
  const { page, ctx, height } = await open(size, { clock: false, path: "" });
  const long = await page.evaluate(async (height) => {
    const found = [];
    new PerformanceObserver((l) => l.getEntries().forEach((e) => found.push(Math.round(e.duration)))).observe({ type: "longtask", buffered: true });
    for (let y = 0; y < document.documentElement.scrollHeight; y += height * 0.4) { scrollTo(0, y); await new Promise((r) => setTimeout(r, 90)); }
    await new Promise((r) => setTimeout(r, 1200));
    return found.filter((d) => d > 100);
  }, height);
  if (long.length) worst.push(`${size}: ${long.join(", ")} ms`);
  await ctx.close();
}
await closeAll();
const judged = load <= limit;
console.log(`     load ${load.toFixed(1)}: ${worst.length ? "long tasks " + worst.join("; ") : "no long task over 100 ms"}${judged ? "" : ` (not judged: load over ${limit})`}`);
process.exit(worst.length && judged ? 1 : 0);
