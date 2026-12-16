// The browser checks: one browser per engine, at most four pages at once.
import { closeAll } from "./browser/lib.mjs";
import { controls } from "./browser/controls.mjs";
import { keyboard, layout, reduced, stays } from "./browser/page.mjs";
import { scene } from "./browser/scene.mjs";
import { notes } from "./browser/notes.mjs";
import { idle, idleReduced, noScript, pair, reload, resize } from "./browser/arrive.mjs";

const all = process.argv.includes("--all");
const only = process.env.ONLY;
const checks = [];
const add = (name, fn, ...args) => checks.push({ name: `${name} ${args.join(" ")}`, run: () => fn(...args) });

// The longest first, so the four lanes end together.
for (const size of ["390", "1352"]) add("controls", controls, size);
for (const size of all ? ["390", "1352", "320", "768", "900", "1440"] : ["390", "1352"]) add("scene", scene, size);
if (all) for (const size of ["390", "1352"]) add("scene", scene, size, "webkit");
for (const size of all ? ["390", "1352", "320", "768", "900", "1440"] : ["390", "1352"]) add("layout", layout, size);
for (const size of all ? ["390", "1352", "320", "768"] : ["390"]) add("reduced", reduced, size);
for (const size of all ? ["390", "320", "768"] : ["390"]) add("stays", stays, size);
for (const size of all ? ["390", "1352", "320", "768"] : ["390", "1352"]) add("notes", notes, size);
for (const size of ["1352"]) add("keyboard", keyboard, size);
for (const size of all ? ["390", "1352"] : ["390"]) add("idle", idle, size);
add("idle reduced", idleReduced, "390");
for (const size of all ? ["390", "1352"] : ["1352"]) add("reload", reload, size);
if (all) for (const size of ["390", "1352"]) add("reload", reload, size, "webkit");
add("resize mid scene", resize, "390");
for (const size of all ? ["390", "1352"] : ["390"]) add("no script", noScript, size);
add("pair", pair, "1352");

const queue = checks.filter((c) => !only || c.name.includes(only));
let failed = 0;
const lane = async () => {
  for (let c = queue.shift(); c; c = queue.shift()) {
    const from = Date.now();
    let bad;
    try { bad = await c.run(); } catch (e) { bad = [String(e).split("\n")[0]]; }
    if (bad.length) failed++;
    console.log(`     ${bad.length ? "FAIL" : "ok  "} ${c.name.padEnd(18)} ${((Date.now() - from) / 1000).toFixed(1)} s${bad.map((b) => "\n            " + b).join("")}`);
  }
};
await Promise.all([lane(), lane(), lane(), lane()]);
await closeAll();
process.exit(failed ? 1 : 0);
