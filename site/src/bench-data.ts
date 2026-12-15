// The small Delupad in the "without AI" section: eight everyday notes, their links, tags and map
// positions, plus the three questions a visitor can put in a note. The page renders the opening
// state from this data (so the finished page is there with no script), and bench.ts re-renders
// from its own copy as the visitor works. One person, one week: to-dos, trains and running.

export interface Block {
  /** Plain paragraph text. */
  t?: string;
  /** To-do text (with `d` done). */
  td?: string;
  d?: boolean;
  /** Wikilink target named at the end of `t`. */
  l?: string;
  /** Added by the visitor (a chosen question, a typed line, a new link or tag): shown highlighted. */
  mine?: boolean;
}

export interface BenchNote {
  /** Map position, percent of the bench map. */
  x: number;
  y: number;
  tags: string[];
  /** Tag the visitor added, highlighted in the file view. */
  mineTag?: string;
  b: Block[];
}

export type AskKey = "work" | "torch" | "rent";
/** [question put in the open note, the same question in different words, the note it was found in, when] */
export const PAIRS: Record<AskKey, [string, string, string, string]> = {
  work: ["Is it easier to run before work or after work?", "Is running before work easier than running after work?", "Evening runs", "in October"],
  torch: ["Is a brighter headtorch worth it for running in the dark?", "Do I need a brighter headtorch to run in the dark?", "Running kit", "in November"],
  rent: ["Should I pay more rent for a flat near the station?", "Is it worth paying more rent to live near the station?", "Station flat", "in December"],
};
export const ASK_KEYS = Object.keys(PAIRS) as AskKey[];

export const NOTES: Record<string, BenchNote> = {
  "This week": {
    x: 50, y: 40, tags: ["home"],
    b: [
      { td: "Book the train for Thursday" },
      { td: "Wash running kit before Sunday" },
      { td: "Ring the dentist", d: true },
      { t: "Train times are in", l: "Trains to work" },
      { t: "Sunday is 9 km for the", l: "Spring 10k" },
    ],
  },
  "Morning runs": {
    x: 15, y: 39, tags: ["running"],
    b: [
      { t: "Tuesday is a short loop by the canal and Thursday is hills in the park. Run before work, every time." },
      { t: "Training for the", l: "Spring 10k" },
      { t: "For dark mornings, see", l: "Winter training" },
    ],
  },
  "Evening runs": {
    x: 51, y: 68, tags: ["running"],
    b: [
      { t: "I run better after work." },
      { t: "Is running before work easier than running after work?" },
      { t: "Getting dark by half six now. More in", l: "Winter training" },
    ],
  },
  "Winter training": {
    x: 19, y: 85, tags: ["winter"],
    b: [
      { t: "Ice on the canal bridge on 2 December, so I ran round the park instead." },
      { t: "Gloves and layers are listed in", l: "Running kit" },
    ],
  },
  "Spring 10k": {
    x: 24, y: 15, tags: [],
    b: [
      { t: "Sunday 26 April. Entry was £30." },
      { t: "Long run every Sunday, up to 10 km by the end of March." },
    ],
  },
  "Running kit": {
    x: 81, y: 85, tags: ["winter"],
    b: [
      { t: "Headtorch takes three AAA batteries. Gloves are in the hall drawer." },
      { t: "Do I need a brighter headtorch to run in the dark?" },
    ],
  },
  "Trains to work": {
    x: 60, y: 11, tags: ["home"],
    b: [{ t: "The 08:12 gets in at 08:47. The 07:42 is usually emptier." }],
  },
  "Station flat": {
    x: 84, y: 38, tags: ["home"],
    b: [
      { t: "Saw it on Saturday 6 December. Six minutes’ walk to the platform." },
      { t: "Is it worth paying more rent to live near the station?" },
      { t: "Times are in", l: "Trains to work" },
    ],
  },
};

/** The opening state: "This week" is open, with the running question already put in it. */
export const OPEN_AT_START = "This week";
export const ASK_AT_START: AskKey = "work";

export interface Asked { n: string; k: AskKey }

/** A fresh copy of the notes with the opening question put in its note, as ask() leaves it. */
export function startNotes(): Record<string, BenchNote> {
  const notes = structuredClone(NOTES);
  notes[OPEN_AT_START]!.b.push({ t: PAIRS[ASK_AT_START][0], mine: true });
  return notes;
}
export const ASKED_AT_START: Asked[] = [{ n: OPEN_AT_START, k: ASK_AT_START }];

export const esc = (s: string): string =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const tick = (s: string): string => esc(s).replace(/’/g, "'");
const hi = (s: string, mine?: boolean): string => (mine ? `<mark>${s}</mark>` : s);

/** The open note as its Markdown file reads, with the visitor's own additions highlighted. */
export function rawHtml(notes: Record<string, BenchNote>, open: string, typed = ""): string {
  const n = notes[open]!;
  let o = "";
  if (n.tags.length) o += `---\ntags: [${n.tags.map((t) => hi(tick(t), n.mineTag === t)).join(", ")}]\n---\n\n`;
  o += `# ${tick(open)}\n\n`;
  n.b.forEach((b, i) => {
    o += b.td !== undefined
      ? `- [${b.d ? "x" : " "}] ${tick(b.td)}${n.b[i + 1]?.td !== undefined ? "\n" : "\n\n"}`
      : `${hi(tick(b.t ?? "") + (b.l ? `${b.t ? " " : ""}[[${b.l}]]` : ""), b.mine)}\n\n`;
  });
  const v = typed.trim();
  if (v) o += hi(tick(v), true);
  // tick() already escaped every piece of note text; the only markup here is the literal
  // frontmatter and the <mark> pairs hi() added, so the string is safe as HTML as it stands.
  return o.trim();
}

/** The folder tree under Notes/, with the open note's file highlighted. */
export function treeHtml(notes: Record<string, BenchNote>, open: string): string {
  const files = Object.keys(notes).sort().map((x) =>
    x === open ? `<li class="tree__hit"><span class="mark mark--file" style="--d:1">${esc(x)}.md</span></li>` : `<li>${esc(x)}.md</li>`);
  return `<li class="tree__sub">Essays/<ul><li>A home for everyone.md</li><li>Leave the fields alone.md</li></ul></li>${files.join("")}`;
}

/** The open note's body: to-dos tick, links open their note, the visitor's words stay highlighted. */
export function bodyHtml(notes: Record<string, BenchNote>, open: string): string {
  const n = notes[open]!;
  return n.b.map((b, i) => {
    if (b.td !== undefined) {
      return `<label class="todo"><input type="checkbox" data-td="${i}"${b.d ? " checked" : ""}><span class="todo__box" aria-hidden="true"><svg viewBox="0 0 16 16"><path d="M3.500 8.500l3 3 6-7"/></svg></span><span class="todo__t">${esc(b.td)}</span></label>`;
    }
    const text = b.mine && !b.l ? `<span class="is-added">${esc(b.t ?? "")}</span>` : esc(b.t ?? "");
    return `<p class="w-p">${text}${b.l ? `${b.t ? " " : ""}<button type="button" class="cite" data-go="${esc(b.l)}"><span>${esc(b.l)}</span></button>` : ""}</p>`;
  }).join("");
}

export interface Edge { a: string; b: string; t: "l" | "tag" | "q"; mine: boolean; key: string }

/** Every line on the bench map: links win over shared tags, a found question wins over both. */
export function edgesOf(notes: Record<string, BenchNote>, asked: Asked[]): Edge[] {
  const names = Object.keys(notes);
  const byKey = new Map<string, Edge>();
  const put = (a: string, b: string, t: Edge["t"], mine = false) => {
    const key = [a, b].sort().join("|");
    const old = byKey.get(key);
    if (!old || t === "q" || (old.t === "tag" && t === "l")) byKey.set(key, { a, b, t, mine: mine || (old?.mine ?? false), key });
  };
  names.forEach((a, i) => {
    names.slice(i + 1).forEach((b) => {
      const shared = notes[a]!.tags.filter((t) => notes[b]!.tags.includes(t));
      if (shared.length) put(a, b, "tag", notes[a]!.mineTag === shared[0] || notes[b]!.mineTag === shared[0]);
    });
  });
  names.forEach((a) => notes[a]!.b.forEach((x) => { if (x.l) put(a, x.l, "l", !!x.mine); }));
  asked.forEach((q) => put(q.n, PAIRS[q.k][2], "q", true));
  return [...byKey.values()];
}

export function linesHtml(notes: Record<string, BenchNote>, asked: Asked[], fresh = ""): string {
  return edgesOf(notes, asked).map((e) =>
    `<path class="${e.t === "tag" ? "is-tag " : ""}${e.mine ? "is-mine " : ""}${e.key === fresh ? "is-fresh" : ""}" d="M${notes[e.a]!.x} ${notes[e.a]!.y} L${notes[e.b]!.x} ${notes[e.b]!.y}"/>`).join("");
}

export function nodesHtml(notes: Record<string, BenchNote>, asked: Asked[], open: string): string {
  const tiles = edgesOf(notes, asked).filter((e) => e.t !== "l").map((e) =>
    `<b class="mtile${e.t === "q" ? " is-q" : ""}" aria-hidden="true" style="left:${(notes[e.a]!.x + notes[e.b]!.x) / 2}%;top:${(notes[e.a]!.y + notes[e.b]!.y) / 2}%">${e.t === "q" ? "?" : "#"}</b>`).join("");
  const nodes = Object.keys(notes).map((n) =>
    `<button type="button" class="node" data-go="${esc(n)}" style="left:${notes[n]!.x}%;top:${notes[n]!.y}%"${n === open ? ' aria-current="true"' : ""}><i></i><span>${esc(n)}</span></button>`).join("");
  return tiles + nodes;
}

/** The two questions that mean the same thing, with a way into the older note. */
export function pairHtml(q: AskKey, open: string): string {
  const p = PAIRS[q];
  const slip = (text: string, from: string, btn = "") =>
    `<blockquote class="slip"><p class="slip__q">${esc(text)}</p><cite class="slip__from">${esc(from)}</cite>${btn}</blockquote>`;
  return `<div class="twoq is-new">${slip(p[0], `${open} · today`)}<div class="rope" aria-hidden="true"><span class="tile">?</span></div>${slip(p[1], `${p[2]} · ${p[3]}`, `<button type="button" data-go="${esc(p[2])}">Open this note</button>`)}</div>`;
}

export const linksOf = (notes: Record<string, BenchNote>, n: string): string[] =>
  notes[n]!.b.filter((b) => b.l).map((b) => b.l!);

export const noteText = (notes: Record<string, BenchNote>, n: string): string[] =>
  notes[n]!.b.map((b) => b.td ?? (b.t ?? "") + (b.l ? ` ${b.l}` : ""));
