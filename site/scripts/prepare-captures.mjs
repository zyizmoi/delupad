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
// Phones get their own picture: the question sheet. (The phone Graph is an SVG in index.astro.)
// Phones get two tight crops of the 3x phone capture instead of the whole screen: the underlined
// paragraph, and the question below its kind chips (the app clips its own chip row) down to the buttons.
// Each ends on whole lines and whole controls.
await save("real-para", sharp(IN + "raw-phone-sheet.png").extract({ left: 60, top: 770, width: 1110, height: 280 }));
await save("real-sheet", sharp(IN + "raw-phone-sheet.png").extract({ left: 0, top: 1329, width: 1170, height: 796 }));
console.log(done.join("\n"));
