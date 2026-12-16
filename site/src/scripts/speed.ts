// "Will it keep up?" (SpeedSlot.astro): four soft thoughts, one heavy page.
//
// The scene is a pure function of time. The thoughts' flight (the page hitting them, their
// hits on each other and on the section's edges) is worked out once, at build time of the
// scene, by the small solver in thoughts-sim.ts; every frame one ticker callback reads it at
// time T (seconds from the page's first touch), places the words and writes transforms.
// Nothing is tweened, nothing is measured per frame, no layout. Before the page arrives the
// thoughts bob; a thought's words leave a beat after it is first hit, from wherever it is then.
//
// One word stream: a thought's words leave one after another, down into the page's blank right
// gutter, and turn onto the writing line. The ticker is removed when the scene ends, so
// nothing runs afterwards.
import { gsap } from "gsap";
import { onGone } from "./seen";
import { back, FLIGHT, simulate, SHRINK, WORD_GAP } from "./thoughts-sim";

export interface SpeedScene { svg: SVGSVGElement; started: () => boolean; settle: () => void; dispose: () => void }

const NS = "http://www.w3.org/2000/svg";
const rnd = (n: number) => { const x = Math.sin(n * 12.9898 + 78.233) * 43758.5453; return x - Math.floor(x); };
const sm = (x: number) => (x <= 0 ? 0 : x >= 1 ? 1 : x * x * (3 - 2 * x));
const c01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);
const r2 = (n: number) => Math.round(n * 100) / 100;
const r5 = (n: number) => Math.round(n * 1e5) / 1e5; // scale and matrix terms multiply coordinates in the hundreds
const num = (v: string | undefined) => Number(v ?? 0);
const all = <T extends Element>(sel: string, scope: ParentNode) => Array.from(scope.querySelectorAll<T>(sel));
// Times in seconds from the page's first touch (T = 0). The thoughts pop in first, one after
// the other, and are read for a beat; the page shoots up and the rest follows from what hits
// what: a thought's words leave a beat after it is hit, and the last line is complete at
// about 1.1 s.
const LEAD = 0.05; // the page jumps this long before a line's last word lands, so the word lands on the rising line
const GROW = 0.12;
const REST = 0.3; // the phone page's last rise, under the text
const LEAD_IN = 0.7; // pop-ins and the beat to read, before the touch
const POP_GAP = 0.065, POP = 0.17;
/** Flattened by q along one line (wider across it) and drawn out by s along another. */
function strain(q: number, axis: number, s: number, way: number): [number, number, number] {
  let a = 1, b = 0, d = 1;
  const add = (deg: number, along: number, across: number) => {
    const c = Math.cos((deg * Math.PI) / 180), n = Math.sin((deg * Math.PI) / 180);
    a += along * c * c + across * n * n; b += (along - across) * c * n; d += along * n * n + across * c * c;
  };
  add(axis, -q, q * 0.7);
  add(way, s, -s * 0.55);
  return [a, b, d];
}
/** back.out(1.2): a gentler pop where the thoughts stand close (one column). */
const popSoft = (x: number) => back(x);
/** back.out(2.4): a thought popping in. */
const popIn = (x: number) => (x <= 0 ? 0 : x >= 1 ? 1 : 1 + 3.4 * (x - 1) ** 3 + 2.4 * (x - 1) ** 2);

interface Word {
  k: number; i: number; text: string; lx: number; ly: number; w: number; tx: number; dep: number; fl: number;
  el: SVGTextElement[]; path?: number[];
  /** Clear of its own thought, it passes under all of them. */
  under?: boolean;
}
interface Cloud {
  /** Where the thought is drawn this frame: its move from rest and its turn. */
  now: Pose;
  k: number; g: SVGGElement; pos: SVGGElement; shape: SVGPathElement; trail: SVGGElement;
  /** The dots' own group, in the layer under the thoughts; it moves as its thought does. */
  wrap: SVGGElement;
  cx: number; cy: number; hw: number; hh: number; fs: number; ph: number[];
  words: Word[]; gone: boolean; apLast: number; ap: number;
}

/** A thought at one moment: moved, turned, squashed or drawn out (a symmetric matrix [a, b, d])
 * and sized. */
interface Pose { x: number; y: number; r: number; size: number; q: number; axis: number; s: number; way: number; sq: [number, number, number]; tx: number; ty: number }

export function buildSpeed(slot: HTMLElement, svg: SVGSVGElement): SpeedScene | null {
  const st = num(svg.dataset.pageTop), low = num(svg.dataset.pageLow), speed = num(svg.dataset.speed), launch = num(svg.dataset.launch), over = num(svg.dataset.over);
  const hid = num(svg.dataset.hidden), step = num(svg.dataset.step), homeX = num(svg.dataset.homeX);
  const fs = num(svg.dataset.pageFs), sr = num(svg.dataset.sheetRight);
  const rise = num(svg.dataset.lift), base = st + num(svg.dataset.homeOff);
  /** How much higher the page rests than its four lifts take it (phones only). */
  const extra = low - 4 * rise - st;
  /** What moves down within the page as it opens out at the end (phones only). */
  const parts = all<SVGElement>("[data-dy]", svg).map((el) => ({ el, dy: num(el.dataset.dy) }));
  const lineDy = all<SVGTextElement>(".home-line", svg).map((el) => num(el.dataset.dy));
  /** Where list line k is at contact (the page low), once the lines above it have landed. */
  const lineAt = (k: number) => base + extra + (4 - k) * rise + k * step - (lineDy[k] ?? 0);
  const ymin = num(svg.dataset.ymin), vbw = num(svg.dataset.vbw), sc = vbw / 600;
  const sheet = svg.querySelector<SVGGElement>(".sheet");
  const caret = svg.querySelector<SVGRectElement>(".caret");
  const lightRect = svg.querySelector<SVGRectElement>(".clip-light");
  const darkRect = svg.querySelector<SVGRectElement>(".clip-dark");
  const flyLight = svg.querySelector<SVGGElement>(".fly-light");
  const flyDark = svg.querySelector<SVGGElement>(".fly-dark");
  const lines = all<SVGTextElement>(".home-line", svg);
  const bullets = all<SVGCircleElement>(".bullet", svg);
  if (!fs || !step || !sheet || !lightRect || !darkRect || !flyLight || !flyDark || lines.length !== 4 || bullets.length !== 4) return null;

  // --- Measure the real Newsreader text: where each page word starts and how wide it is. ---
  const pageWords = lines.map((line) => {
    const out: { text: string; x: number; w: number }[] = [];
    let off = 0;
    for (const text of (line.textContent ?? "").split(" ")) {
      const a = line.getStartPositionOfChar(off), z = line.getEndPositionOfChar(off + text.length - 1);
      out.push({ text, x: a.x, w: z.x - a.x });
      off += text.length + 1;
    }
    return out;
  });
  // The dive runs down the sheet's right-hand edge: wide, half beside the page on the night;
  // on the phone, just inside it (the screen's edge is close). Clear of the printed lines and
  // of the words of every thought, so it never crosses text.
  const out = sc > 0.95 ? 36 : -6;
  if (caret) caret.setAttribute("x", String(homeX + lines[3]!.getBBox().width + fs * 0.36));

  // --- The thoughts. ---
  const wide = sc > 0.95;
  // The small dots are drawn under every thought, so a knocked one never puts them over
  // another's words.
  let layer = svg.querySelector(".trail-layer");
  if (!layer) {
    layer = document.createElementNS(NS, "g");
    layer.setAttribute("class", "trail-layer");
    svg.querySelector(".thought-cloud")?.before(layer);
  }
  // A word that has got clear of its own thought passes under all of them, so it can never
  // lie on another's text.
  let under = svg.querySelector(".gone-light");
  if (!under) {
    under = document.createElementNS(NS, "g");
    under.setAttribute("class", "gone-light");
    layer.after(under);
  }
  // What goes into the page is gone: the thoughts and their dots end at its edge.
  const night = flyLight.getAttribute("clip-path")!;
  [layer, under, ...all(".thought-cloud", svg)].forEach((el) => el.setAttribute("clip-path", night));
  const dots = (g: SVGGElement, k: number) => {
    let wrap = layer.querySelector<SVGGElement>(`[data-k="${k}"]`);
    if (!wrap) {
      wrap = document.createElementNS(NS, "g");
      wrap.setAttribute("data-k", String(k));
      wrap.appendChild(g.querySelector(".trail")!);
      layer.appendChild(wrap);
    }
    return { wrap, trail: wrap.querySelector<SVGGElement>(".trail")! };
  };
  const clouds: Cloud[] = all<SVGGElement>(".thought-cloud", svg).map((g, k) => {
    const cx = num(g.dataset.cx), cy = num(g.dataset.cy);
    const cl: Cloud = {
      k, g, pos: g.querySelector(".cloud-pos")!, shape: g.querySelector(".cloud-shape")!, ...dots(g, k),
      cx, cy, hw: num(g.dataset.hw), hh: num(g.dataset.hh), fs: num(g.dataset.fs), ph: [0, 1, 2, 3, 4].map((i) => rnd(k * 13 + i) * 6.28),
      words: [], gone: false, apLast: -1, ap: 0, now: { x: 0, y: 0, r: 0, size: 1, q: 0, axis: 90, s: 0, way: 90, sq: [1, 0, 1], tx: 0, ty: 0 },
    };
    return cl;
  });
  if (clouds.length !== 4) return null;

  // One column wider than the capped page (a tablet): the room beside it belongs to the
  // thoughts too, so the walls stand further out.
  const ctm = svg.getScreenCTM(), outer = slot.parentElement;
  const side = !wide && ctm && outer ? Math.min(90, Math.max(0, (outer.clientWidth - slot.clientWidth) / 2 / ctm.a)) : 0;
  // The flight: worked out here, played back by time.
  const sim = simulate({
    bodies: clouds.map((cl, k) => ({ cx: cl.cx, cy: cl.cy, a: cl.hw, b: cl.hh, words: pageWords[k]!.length })),
    hidden: hid, low, lift: rise, speed, launch, over,
    minX: wide ? 20 : 24 - side, maxX: wide ? 615 : vbw - 20 + side, minY: ymin - (wide ? 0 : 2),
  });

  const ease = (x: number) => (x < 0.5 ? 0.5 * Math.pow(2 * x, 1.35) : 1 - 0.5 * Math.pow(2 * (1 - x), 1.8));
  clouds.forEach((cl) => {
    const k = cl.k;
    const flat: { text: string; x: number; y: number }[] = [];
    all<SVGTextElement>(".cloud-line", cl.g).forEach((line) => {
      let off = 0;
      for (const text of (line.textContent ?? "").split(" ")) {
        const p = line.getStartPositionOfChar(off);
        flat.push({ text, x: p.x, y: p.y });
        off += text.length + 1;
      }
    });
    const pw = pageWords[k]!;
    cl.words = pw.map((p, i) => {
      const o = flat[i] ?? { text: p.text, x: cl.cx, y: cl.cy };
      const el = [0, 1].map((n) => {
        const t = document.createElementNS(NS, "text");
        t.setAttribute("class", n ? "fly-word fly-word--dark" : "fly-word fly-word--light");
        t.setAttribute("style", `font-size:${fs}px`);
        t.textContent = p.text;
        (n ? flyDark : flyLight).appendChild(t);
        return t;
      });
      return { k, i, text: p.text, lx: o.x, ly: o.y, w: p.w, tx: p.x, dep: sim.dep[k]! + i * WORD_GAP, fl: FLIGHT, el };
    });
    // The last word leaves, and a beat later the thought breaks into its lobes.
  });
  const done_ = sim.done;
  const land_ = done_.map((t) => t - LEAD); // when each line's page jump starts
  const END = Math.max(done_[3]! + 0.55, sim.end + 0.05);
  const lift = (k: number, T: number) => rise * back((T - land_[k]!) / GROW);
  // The rest of the way up, once every thought is inside the page, so it meets none of them.
  const restAt = Math.max(sim.end, land_[3]!);
  const settled = (T: number) => (extra ? back((T - restAt) / REST) : 0);
  const topAt = (T: number) => sim.pageTop(T) - extra * settled(T);
  /** How far list line k has risen on top of its lifts: the page's climb, less its way down in the page. */
  const climb = (k: number, T: number) => (extra - lineDy[k]!) * settled(T);
  const openOut = (g: number) => parts.forEach(({ el, dy }) => el.setAttribute("transform", `translate(0 ${r2(dy * (g - 1))})`));

  // --- Words: out of the thought, down the gutter, and onto the writing line. ---
  const sg = Math.min(0.52, 60 / Math.max(...pageWords.flat().map((p) => p.w)));
  const bez = (p: number[], i: number, t: number) => {
    const m = 1 - t, a = m * m * m, b = 3 * m * m * t, c = 3 * m * t * t, d = t * t * t;
    return [a * p[i]! + b * p[i + 2]! + c * p[i + 4]! + d * p[i + 6]!, a * p[i + 1]! + b * p[i + 3]! + c * p[i + 5]! + d * p[i + 7]!];
  };
  const along = (p: number[], u: number) => (u < p[16]! ? bez(p, 0, u / p[16]!) : bez(p, 8, (u - p[16]!) / (1 - p[16]!)));

  // --- Per-frame state. ---
  let t0: number | null = null, going = false, done = false, shown = false;
  let revealed = 0, marked = 0, jolted = false;
  const sample = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
  /** Where thought `cl` is: the solver's place, plus its bobbing until the page arrives. */
  const place = (cl: Cloud, c: number, T: number): Pose => {
    sim.at(cl.k, T, sample);
    const f = 1 + cl.k * 0.13, calm = 1 - sm((T + 0.25) / 0.25), m = (wide ? 0.6 : 0.2) * sc * calm;
    const x = sample[0]! + (19 * Math.sin(2.6 * f * c + cl.ph[0]!) + 6 * Math.sin(5.3 * f * c + cl.ph[1]!)) * m;
    const y = sample[1]! + (14 * Math.sin(3.1 * f * c + cl.ph[2]!) + 5 * Math.sin(6.1 * f * c + cl.ph[3]!)) * m;
    const r = sample[2]! + (2.6 * Math.sin(2.3 * f * c + cl.ph[4]!) + 0.8 * Math.sin(5.7 * f * c + cl.ph[0]!)) * calm;
    const q = sample[3]!, axis = sample[4]!, long = sample[8]!, way = sample[9]!;
    return { x, y, r, q, axis, s: long, way, sq: strain(q, axis, long, way), tx: sample[5]!, ty: sample[6]!, size: sample[7]! };
  };
  /** Where a word still in its thought is at time T: its place, and the scale of its letters.
   * The words draw together as the thought gets smaller, and the lower line moves up to the
   * middle once the upper one has left. */
  const held = (cl: Cloud, w: Word, p: Pose, T: number, peel = 0) => {
    const first = cl.words[0]!.dep, upper = cl.words.filter((o) => o.ly < cl.cy).length;
    const gone = c01((T - first) / (cl.words.length * WORD_GAP)), size = 1 - SHRINK * gone;
    const low = w.ly < cl.cy ? 0 : (w.ly - cl.cy - cl.fs * 0.28) * sm(c01((T - first) / (upper * WORD_GAP + 0.06)));
    // A leaving word first slips out over the top (upper line) or underneath (lower line),
    // in the thought's own frame, so it passes no other word.
    const out_ = peel * (w.ly < cl.cy ? -1 : 1) * cl.hh * 1.05;
    const ox = (w.lx - cl.cx) * cl.ap * size, oy = (w.ly - low - cl.cy + out_) * cl.ap * size, a = (p.r * Math.PI) / 180;
    const rx = ox * Math.cos(a) - oy * Math.sin(a), ry = ox * Math.sin(a) + oy * Math.cos(a), [qa, qb, qd] = p.sq;
    return { x: cl.cx + p.x + qa * rx + qb * ry, y: cl.cy + p.y + qb * rx + qd * ry, size: size * cl.ap };
  };

  const PEEL = 0.11; // how long a word takes to get clear of its thought
  const clipY = (top: number) => {
    darkRect.setAttribute("y", String(r2(top)));
    lightRect.setAttribute("y", String(r2(top - 4400)));
  };

  const frame = (now: number) => {
    // The clock starts on the scene's first tick (an idle ticker's time can be stale).
    const first = t0 === null;
    t0 ??= now + LEAD_IN;
    const T = now - t0, c = T + LEAD_IN;
    const top = topAt(T);

    // The thoughts.
    for (const cl of clouds) {
      const ap = (wide ? popIn : popSoft)(c01((c - POP_GAP * cl.k) / POP));
      cl.ap = ap;
      cl.now = place(cl, c, T);
      if (cl.gone) continue;
      const { x, y, r, size, q, axis, s: long, way, tx, ty } = cl.now;
      if (size <= 0) {
        cl.gone = true;
        cl.g.setAttribute("visibility", "hidden");
        cl.wrap.setAttribute("visibility", "hidden");
        continue;
      }
      const z = ap * size;
      const at = `translate(${r2(x)} ${r2(y)}) rotate(${r2(r)} ${cl.cx} ${cl.cy})` + (z === 1 ? "" : ` translate(${cl.cx} ${cl.cy}) scale(${r5(z)}) translate(${-cl.cx} ${-cl.cy})`);
      cl.pos.setAttribute("transform", at);
      cl.wrap.setAttribute("transform", at);
      if (cl.apLast < 0 || (cl.apLast === 0) !== (ap === 0)) {
        const o = ap > 0 ? "1" : "0";
        cl.g.setAttribute("opacity", o);
        cl.wrap.setAttribute("opacity", o);
        cl.words.forEach((w) => w.el.forEach((e) => e.setAttribute("opacity", o)));
        cl.apLast = ap;
      }
      // The outline gives way and wobbles back (in the thought's own, turned frame).
      const [a, b, d] = strain(q, axis - r, long, way - r);
      cl.shape.setAttribute("transform", Math.abs(q) < 0.002 && long < 0.002 ? "" : `matrix(${r5(a)} ${r5(b)} ${r5(b)} ${r5(d)} ${r2(cl.cx - a * cl.cx - b * cl.cy)} ${r2(cl.cy - b * cl.cx - d * cl.cy)})`);
      cl.trail.setAttribute("transform", `translate(${r2(tx)} ${r2(ty)})`);
    }

    // The words.
    for (const cl of clouds) {
      for (const w of cl.words) {
        const t = T - w.dep;
        let x: number, y: number, s: number, rot: number, x0 = 1, sx = 1, th_ = 0, c2 = 0;
        const [qa, qb, qd] = cl.now.sq;
        if (t < w.fl) {
          if (t < PEEL) {
            const h = held(cl, w, cl.now, T, t <= 0 ? 0 : sm(t / PEEL));
            x = h.x; y = h.y; s = (cl.fs / fs) * h.size * (1 - 0.3 * sm(t / PEEL)); rot = cl.now.r; c2 = 1; x0 = 0;
          } else {
            if (!w.path) {
              // Clear of its thought, the word goes its own way, keeping the speed it has:
              // to the gutter, down, and onto the writing line.
              const at = (d: number) => held(cl, w, place(cl, w.dep + d + LEAD_IN, w.dep + d), w.dep + d, sm(d / PEEL));
              const from = at(PEEL), past = at(PEEL - 0.025);
              const fx = from.x, fy = from.y, vx = (fx - past.x) / 0.025, vy = (fy - past.y) / 0.025;
              const gxw = sr + out - w.w * sg - rnd(w.dep * 91) * 8;
              const land = lineAt(w.k);
              const gy = Math.max(land - fs * 3.4 - rnd(w.dep * 7) * 20, fy + fs);
              const p = [fx, fy, fx + vx * 0.07, fy + vy * 0.07, gxw, fy - fs * 0.5, gxw, gy,
                gxw, gy, gxw, land - 6, gxw - 44, land, w.tx, land, 0, from.size * 0.7 * cl.fs / fs, fx, fy];
              const len = (i: number) => Math.hypot(p[i + 2]! - p[i]!, p[i + 3]! - p[i + 1]!) + Math.hypot(p[i + 4]! - p[i + 2]!, p[i + 5]! - p[i + 3]!) + Math.hypot(p[i + 6]! - p[i + 4]!, p[i + 7]! - p[i + 5]!);
              p[16] = len(0) / (len(0) + len(8));
              w.path = p;
            }
            x0 = (t - PEEL) / (w.fl - PEEL);
            // a short tug first, then the whip, then the landing
            const u = ease(x0);
            const p = w.path, p16 = p[16]!, s0 = p[17]!;
            [x, y] = along(p, u);
            // for a moment the word still rides with its bubble (thrown, swaying) as it peels off
            c2 = 1 - sm((t - PEEL) / 0.1);
            const [x1, y1] = along(p, Math.min(1, u + 0.012));
            const d1 = Math.hypot(x1! - x!, y1! - y!) || 1;
            // (it leaves at the thought's own tilt and takes the path's as it goes)
            const g = sm(x0 / 0.3);
            rot = cl.now.r * (1 - g) + ((y1! - y!) / d1) * 14 * g;
            // Speed is felt: a fast word is drawn out along its way.
            sx = 1 + 0.12 * sm(((d1 / 0.012) * ((ease(Math.min(1, x0 + 0.03)) - u) / 0.03 / w.fl) - 1500) / 3000);
            th_ = (Math.atan2(y1! - y!, x1! - x!) * 180) / Math.PI;
            s = u < p16 * 0.5 ? s0 + (sg - s0) * sm(u / (p16 * 0.5)) : u < p16 + (1 - p16) * 0.3 ? sg : sg + (1 - sg) * sm((u - p16 - (1 - p16) * 0.3) / ((1 - p16) * 0.7));
          }
          // the last words of a line land as the page jumps: they arrive on the rising line
          if (w.k < 4) y -= (lift(w.k, T) + climb(w.k, T)) * sm((x0 - 0.7) / 0.3);
        } else {
          x = w.tx; y = lineAt(w.k) - lift(w.k, T) - climb(w.k, T); s = 1; rot = 0;
        }
        const mx = (w.w * s!) / 2, my = -fs * s! * 0.3;
        // A word is squashed with its thought, and loses that as it gets clear.
        const tf = (c2 ? `matrix(${r5(1 + (qa - 1) * c2)} ${r5(qb * c2)} ${r5(qb * c2)} ${r5(1 + (qd - 1) * c2)} ${r2(x!)} ${r2(y!)})` : `translate(${r2(x!)} ${r2(y!)})`) + (sx > 1.01 ? ` translate(${r2(mx)} ${r2(my)}) rotate(${r2(th_)}) scale(${r2(sx)} ${r2(1 / Math.sqrt(sx))}) rotate(${r2(-th_)}) translate(${r2(-mx)} ${r2(-my)})` : "") + ` rotate(${r2(rot!)}) scale(${r2(s!)})`;
        w.el[0]!.setAttribute("transform", tf);
        w.el[1]!.setAttribute("transform", tf);
        if (!w.under && t > PEEL * 0.7 && !cl.gone) {
          const dx = (x! - cl.cx - cl.now.x) / (cl.hw * cl.now.size), dy = (y! - cl.cy - cl.now.y) / (cl.hh * cl.now.size);
          if (dx * dx + dy * dy > 1.15) { w.under = true; under.appendChild(w.el[0]!); }
        }
      }
    }

    // The page and everything on it.
    openOut(settled(T));
    // The dark copies show only on the page, wherever it is, from the first frame on.
    clipY(top);
    if (T >= sim.start) {
      if (!shown) { sheet.style.visibility = "visible"; shown = true; }
      const tall = sim.stretch(T), cxm = sr / 2;
      sheet.setAttribute("transform", `translate(${r2(cxm)} ${r2(top)}) scale(${r5(1 - (tall - 1) * 0.3)} ${r5(tall)}) translate(${r2(-cxm)} ${-st})`);
    }
    // The drawing (not the text beside it) jolts at the hit.
    const kick = sim.jolt(T);
    if (kick || jolted) { svg.style.translate = kick ? `0 ${r2(kick)}px` : ""; jolted = kick !== 0; }
    // A line's bullet comes with its first word.
    while (marked < 4 && T >= sim.dep[marked]! + FLIGHT) bullets[marked++]!.style.opacity = "1";
    // Lines appear as their last word lands, exactly under it; the flying copies retire.
    while (revealed < 4 && T >= done_[revealed]!) {
      lines[revealed]!.style.opacity = "1";
      clouds[revealed]!.words.forEach((w) => w.el.forEach((e) => e.setAttribute("visibility", "hidden")));
      revealed++;
    }
    if (caret) caret.style.opacity = String(r2(sm((T - done_[3]! - 0.1) / 0.25)));
    if (first) slot.classList.add("is-playing");
    if (T > END) finish();
  };

  let unwatch = () => {};
  const finish = () => {
    if (done) return;
    done = true;
    stop();
    sheet.removeAttribute("transform");
    parts.forEach(({ el }) => el.removeAttribute("transform"));
    svg.style.translate = "";
    if (caret) caret.style.opacity = "";
    slot.classList.add("is-done");
  };
  const dispose = () => { done = true; stop(); };
  // Start once, when about 60 % of what there is to see of the drawing is on screen (the
  // thoughts reach above the slot on wide screens), at any window height; never before.
  const box = svg.viewBox.baseVal;
  const start = () => {
    if (going || done) return;
    going = true;
    gsap.ticker.add(frame);
    removeEventListener("scroll", look);
  };
  const look = () => {
    if (going || done) return;
    const r = slot.getBoundingClientRect(), u = r.height / box.height;
    const a = r.top + Math.min(0, ymin) * u, z = Math.max(r.bottom, r.top + (clouds[0]!.cy + clouds[0]!.hh) * u);
    const head = 64;
    if (Math.min(z, innerHeight) - Math.max(a, head) < 0.6 * Math.min(z - a, innerHeight - head)) return;
    start();
  };
  // Arriving here without scrolling here (a reload, back or forward, a link): a drawing partly
  // in view plays at once, one already passed shows finished. Never an empty space.
  const arrive = () => {
    if (done) return;
    const r = slot.getBoundingClientRect();
    if (r.bottom <= 64) finish();
    else if (r.top < innerHeight) start();
  };
  // The browser may put the old position back after the page is shown: until the visitor does
  // something, or a second has passed, a scroll is the browser's.
  const INPUTS = ["wheel", "touchstart", "pointerdown", "keydown"] as const;
  let restoring = 0;
  const settledIn = () => {
    clearTimeout(restoring);
    removeEventListener("scroll", arrive);
    INPUTS.forEach((e) => removeEventListener(e, settledIn));
  };
  const shownPage = () => {
    settledIn();
    arrive();
    addEventListener("scroll", arrive, { passive: true });
    INPUTS.forEach((e) => addEventListener(e, settledIn, { passive: true }));
    restoring = window.setTimeout(settledIn, 1000);
  };
  const stop = () => {
    gsap.ticker.remove(frame);
    removeEventListener("scroll", look);
    removeEventListener("resize", look);
    removeEventListener("pageshow", shownPage);
    settledIn();
    unwatch();
  };

  // Start state: the page below the section.
  openOut(0);
  sheet.setAttribute("transform", `translate(0 ${hid - st})`);
  clipY(hid);
  clouds.forEach((cl) => cl.g.setAttribute("opacity", "0"));
  const scene: SpeedScene = { svg, started: () => going, settle: finish, dispose };
  if (location.search.includes("speedqa")) (window as unknown as Record<string, unknown>).__sp = () => ({ T: t0 === null ? null : gsap.ticker.time - t0, words: clouds.flatMap((c) => c.words.map((w) => ({ k: w.k, dep: w.dep, fl: w.fl }))), alive: clouds.map((c) => !c.gone), END, contacts: sim.contacts, travel: sim.travel, impact: sim.impact, gone: sim.end, size: clouds.map((c) => [c.hw * 2, c.hh * 2]) });

  if (slot.getBoundingClientRect().bottom < 0) { finish(); return scene; }
  addEventListener("scroll", look, { passive: true });
  addEventListener("resize", look, { passive: true });
  addEventListener("pageshow", shownPage);
  // Off screen either way, a started scene stops: the finished page is what is left.
  const section = document.querySelector("#speed") ?? slot;
  unwatch = onGone(section, (r) => { if (r.bottom <= 0 || going) finish(); });
  // Built after the page was shown (it is built when near): if it is on screen already, the
  // visitor was put here.
  if (document.readyState === "complete") arrive();
  return scene;
}
