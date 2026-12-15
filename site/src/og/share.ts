// The link preview picture (og:image, twitter:image), drawn at build time with Satori and resvg so it never drifts
// from the page: the same faces, the pear highlighter, the sleeping pad and one real question from the page.
// 1200 x 630; everything that matters sits inside the central 1000 x 500 because some apps crop the edges.
// Colours are the tokens in src/styles/tokens.css, converted from OKLCH to sRGB hex (Satori and resvg take sRGB).
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import satori from "satori";
import { Resvg } from "@resvg/resvg-js";
import sharp from "sharp";

export const SHARE = { width: 1200, height: 630 } as const;
export const SHARE_ALT =
  "Delupad's sleeping pad and the words You write. It asks. Beside them a sentence from a draft is underlined, and a question card asks: Unstated assumption. This counts on the new homes going to people who need them. How would you make sure they do?";

const color = {
  paper: "#f9f6f1", // --color-paper
  raised: "#fdfcf8", // --color-raised
  rule2: "#c2bdb4", // --color-rule-2
  ink: "#1c1712", // --color-ink
  ink2: "#443f39", // --color-ink-2
  pear: "#ede94e", // --color-pear
  pearEdge: "#c9c510", // --color-pear-edge
  pearMark: "#f3ec76", // --color-pear-mark
  pearInk: "#292807", // --color-pear-ink
  assume: "#d27904", // --color-assume
  assumeTint: "#fee9d0", // --color-assume-tint
  assumeInk: "#713a00", // --color-assume-ink
  shadow: "rgba(28, 23, 18, 0.16)", // --shadow-color
} as const;

type Node = { type: string; props: Record<string, unknown> };
const h = (type: string, style: Record<string, unknown>, ...children: (Node | string)[]): Node => ({
  type,
  props: { style, children: children.length === 1 ? children[0] : children },
});

// The pad from src/components/Logo.astro, asleep: shut eyes and a small round mouth.
const pad = (size: number) =>
  "data:image/svg+xml;base64," +
  Buffer.from(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="28 28 200 200" width="${size}" height="${size}"><path fill="${color.pear}" d="M74 28 H164 L228 92 V182 A46 46 0 0 1 182 228 H74 A46 46 0 0 1 28 182 V74 A46 46 0 0 1 74 28 Z"/><path fill="${color.pearEdge}" d="M164 28 L228 92 H182 A18 18 0 0 1 164 74 Z"/><path fill="${color.pearInk}" d="M63 120 A30 30 0 0 0 123 120 A8 8 0 0 0 107 120 A14 14 0 0 1 79 120 A8 8 0 0 0 63 120 Z M133 120 A30 30 0 0 0 193 120 A8 8 0 0 0 177 120 A14 14 0 0 1 149 120 A8 8 0 0 0 133 120 Z M117 180 A11 12 0 1 0 139 180 A11 12 0 1 0 117 180 Z"/></svg>`,
  ).toString("base64");

const claim = (text: string) =>
  h("div", { display: "flex", alignSelf: "flex-start", background: color.assumeTint, borderBottom: `3px dashed ${color.assume}`, padding: "0 4px" }, text);

function picture(): Node {
  const left = h(
    "div",
    { display: "flex", flexDirection: "column", width: 450, paddingLeft: 12 },
    h("div", { display: "flex", paddingBottom: 30, paddingLeft: 4 }, h("img", { width: 104, height: 104, transform: "rotate(-8deg)" }, "")),
    h("div", { display: "flex", fontSize: 100, fontWeight: 800, letterSpacing: -4.5, lineHeight: 0.94, color: color.ink }, "You write."),
    h(
      "div",
      { display: "flex", paddingTop: 8, transform: "translateX(-12px)" },
      h("div", { display: "flex", fontSize: 100, fontWeight: 800, letterSpacing: -4.5, lineHeight: 0.94, color: color.pearInk, background: color.pearMark, borderRadius: 10, padding: "4px 12px 10px" }, "It asks."),
    ),
    h("div", { display: "flex", paddingTop: 30, fontSize: 28, fontWeight: 500, letterSpacing: -0.3, maxWidth: 370, lineHeight: 1.3, color: color.ink2 }, "A writing app with a reader that pushes back"),
  );
  ((left.props.children as Node[])[0]!.props.children as Node).props.src = pad(104);

  const draft = h(
    "div",
    { display: "flex", flexDirection: "column", gap: 6, width: 400, padding: "26px 28px 60px", background: color.raised, borderRadius: 22, boxShadow: `0 24px 60px -20px ${color.shadow}`, fontFamily: "Newsreader", fontSize: 30, lineHeight: 1.25, color: color.ink },
    claim("Rents only fall when"),
    claim("cities build more."),
  );
  const card = h(
    "div",
    { display: "flex", flexDirection: "column", width: 392, transform: "translate(48px, -42px)", padding: "22px 26px 26px", background: color.raised, border: `2px solid ${color.rule2}`, borderRadius: 18, boxShadow: `0 24px 60px -18px ${color.shadow}` },
    h(
      "div",
      { display: "flex", alignItems: "center", gap: 12, fontSize: 28, fontWeight: 700, color: color.assumeInk },
      h("div", { display: "flex", width: 26, height: 26, borderRadius: 13, border: `3.5px dashed ${color.assume}` }, ""),
      "Unstated assumption",
    ),
    h("div", { display: "flex", paddingTop: 12, fontSize: 30, fontWeight: 600, letterSpacing: -0.5, lineHeight: 1.2, color: color.ink }, "This counts on the new homes going to people who need them."),
    h("div", { display: "flex", paddingTop: 6, fontSize: 25, lineHeight: 1.3, color: color.ink2 }, "How would you make sure they do?"),
  );
  // The card is lifted onto the draft with a translate, which takes no room; the padding keeps the pair centred.
  const right = h("div", { display: "flex", flexDirection: "column", paddingTop: 42, paddingRight: 48 }, draft, card);

  return h(
    "div",
    { display: "flex", alignItems: "center", justifyContent: "center", gap: 48, width: SHARE.width, height: SHARE.height, background: color.paper, fontFamily: "Bricolage Grotesque" },
    left,
    right,
  );
}

const font = (pkg: string, name: string, weight: number) =>
  readFile(join(process.cwd(), "node_modules", "@fontsource", pkg, "files", `${pkg}-latin-${weight}-normal.woff2`)).then((data: Buffer) => ({ name, data, weight: weight as 400, style: "normal" as const }));

/** The share picture as an sRGB PNG. */
export async function sharePng(): Promise<Buffer> {
  const fonts = await Promise.all([
    font("bricolage-grotesque", "Bricolage Grotesque", 500),
    font("bricolage-grotesque", "Bricolage Grotesque", 600),
    font("bricolage-grotesque", "Bricolage Grotesque", 700),
    font("bricolage-grotesque", "Bricolage Grotesque", 800),
    font("newsreader", "Newsreader", 400),
  ]);
  const svg = await satori(picture() as never, { width: SHARE.width, height: SHARE.height, fonts });
  const png = new Resvg(svg, { fitTo: { mode: "width", value: SHARE.width }, font: { loadSystemFonts: false } }).render().asPng();
  // sRGB, no alpha, compressed: well under the 300 KB that some apps refuse.
  return sharp(png).flatten({ background: color.paper }).toColourspace("srgb").png({ compressionLevel: 9, adaptiveFiltering: true }).toBuffer();
}