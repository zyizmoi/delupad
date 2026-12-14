// Turns the raw 2x app captures in captures/ into the composed shots in src/assets/shots/.
// Run: bun scripts/prepare-captures.mjs
import sharp from "sharp";
import { mkdir } from "node:fs/promises";

const IN = new URL("../captures/", import.meta.url).pathname;
const OUT = new URL("../src/assets/shots/", import.meta.url).pathname;
await mkdir(OUT, { recursive: true });

const done = [];
async function save(name, img) { const info = await img.png({ compressionLevel: 9 }).toFile(OUT + name + ".png"); done.push(name + " " + info.width + "x" + info.height); }

// Hero: the editor with one question open, whole frame. Captured from the dev web build of main 54108318e
// (FAST=1: the seeded sample reads, which name no model) on a cleared localhost origin.
await save("hero", sharp(IN + "raw-hero-open.png"));
// Graph: the graph pane without the sidebar (the pane starts at the sidebar's right edge).
for (const [src, name] of [["raw-graph.png", "graph"], ["raw-graph-tensions.png", "graph-tensions"]]) {
  const m = await sharp(IN + src).metadata();
  await save(name, sharp(IN + src).extract({ left: 498, top: 0, width: m.width - 498, height: m.height }));
}
// Phones get their own, readable pictures: one Graph area and the question sheet.
await save("graph-area", sharp(IN + "raw-graph-tensions.png").extract({ left: 800, top: 880, width: 675, height: 504 }));
await save("phone-sheet", sharp(IN + "raw-phone-sheet.png"));
console.log(done.join("\n"));
