// Turns the raw 2x app captures in captures/ into the composed shots in src/assets/shots/.
// Run: bun scripts/prepare-captures.mjs
import sharp from "sharp";
import { mkdir } from "node:fs/promises";

const IN = new URL("../captures/", import.meta.url).pathname;
const OUT = new URL("../src/assets/shots/", import.meta.url).pathname;
await mkdir(OUT, { recursive: true });

async function pixels(file) {
  const { data, info } = await sharp(IN + file).removeAlpha().raw().toBuffer({ resolveWithObject: true });
  const lum = (x, y) => { const i = (y * info.width + x) * 3; return (data[i] * 299 + data[i + 1] * 587 + data[i + 2] * 114) / 1000; };
  const rgb = (x, y) => { const i = (y * info.width + x) * 3; return { r: data[i], g: data[i + 1], b: data[i + 2] }; };
  return { ...info, lum, rgb };
}

const done = [];
async function save(name, img) { const info = await img.png({ compressionLevel: 9 }).toFile(OUT + name + ".png"); done.push(name + " " + info.width + "x" + info.height); }

// Hero: the editor with one question open. The seeded demo note prints "mock" where the model name goes; cover that one word.
{
  const f = "raw-hero-open.png";
  const p = await pixels(f);
  const c = p.rgb(2420, 1222);
  const patch = await sharp({ create: { width: 110, height: 40, channels: 3, background: c } }).png().toBuffer();
  await save("hero", sharp(IN + f).composite([{ input: patch, left: 2254, top: 1202 }]));
}
// Getting started: the panel alone, cut at its own edge (measured on the capture).
await save("started", sharp(IN + "raw-started.png").extract({ left: 722, top: 347, width: 1436, height: 1138 }));
// Graph: the graph pane without the sidebar (the pane starts at the sidebar's right edge).
for (const [src, name] of [["raw-graph.png", "graph"], ["raw-graph-tensions.png", "graph-tensions"]]) {
  const m = await sharp(IN + src).metadata();
  await save(name, sharp(IN + src).extract({ left: 498, top: 0, width: m.width - 498, height: m.height }));
}
await save("focus", sharp(IN + "raw-focus.png"));
// Phones get their own, readable pictures: one Graph area, Focus mode on a phone (cut in the gap after a paragraph), and Home.
await save("graph-area", sharp(IN + "raw-graph-tensions.png").extract({ left: 819, top: 936, width: 675, height: 504 }));
await save("phone-focus", sharp(IN + "raw-phone-focus.png").extract({ left: 0, top: 0, width: 1170, height: 2090 }));
await save("phone-home", sharp(IN + "raw-phone-home.png"));
await save("phone", sharp(IN + "raw-phone.png"));
await save("phone-sheet", sharp(IN + "raw-phone-sheet.png"));
console.log(done.join("\n"));
