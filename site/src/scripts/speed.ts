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
import { ScrollTrigger } from "gsap/ScrollTrigger";
import { back, FLIGHT, simulate, WORD_GAP } from "./thoughts-sim";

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
const LEAD_IN = 0.7; // pop-ins and the beat to read, before the touch
const POP_GAP = 0.065, POP = 0.17;
/** back.out(1.2): a gentler pop where the thoughts stand close (one column). */
const popSoft = (x: number) => back(x);
/** back.out(2.4): a thought popping in. */
const popIn = (x: number) => (x <= 0 ? 0 : x >= 1 ? 1 : 1 + 3.4 * (x - 1) ** 3 + 2.4 * (x - 1) ** 2);

interface Word {
  k: number; i: number; text: string; lx: number; ly: number; w: number; tx: number; dep: number; fl: number;
  el: SVGTextElement[]; path?: number[];
}
interface Cloud {
  /** Where the thought is drawn this frame: its move from rest and its turn. */
  now: { x: number; y: number; r: number };
  k: number; g: SVGGElement; pos: SVGGElement; shape: SVGPathElement; trail: SVGGElement;
  shards: { el: SVGPathElement; cx: number; cy: number; a: number; sp: number; dl: number; life: number }[];
  cx: number; cy: number; hw: number; hh: number; fs: number; ph: number[];
  burst: number; words: Word[]; gone: boolean; apLast: number; ap: number; burstOn?: boolean;
}

export function buildSpeed(slot: HTMLElement, svg: SVGSVGElement): SpeedScene | null {
  const st = num(svg.dataset.pageTop), low = num(svg.dataset.pageLow), vmax = num(svg.dataset.vmax), settle = num(svg.dataset.settle);
  const hid = num(svg.dataset.hidden), step = num(svg.dataset.step), homeX = num(svg.dataset.homeX);
  const fs = num(svg.dataset.pageFs), sr = num(svg.dataset.sheetRight);
  const rise = num(svg.dataset.lift), base = st + num(svg.dataset.homeOff);
  /** Where list line k is at contact (the page low), once the lines above it have landed. */
  const lineAt = (k: number) => base + (4 - k) * rise + k * step;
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
  const clouds: Cloud[] = all<SVGGElement>(".thought-cloud", svg).map((g, k) => {
    const cx = num(g.dataset.cx), cy = num(g.dataset.cy);
    const shards = all<SVGPathElement>(".shard", g).map((el, i) => {
      const sx = num(el.getAttribute("cx") ?? undefined), sy = num(el.getAttribute("cy") ?? undefined);
      const out = Math.atan2(sy - cy, sx - cx) + (rnd(k * 9 + i) - 0.5) * 1.1;
      return { el, cx: sx, cy: sy, a: out, sp: (50 + rnd(k * 7 + i * 3) ** 2 * 480) * sc, dl: rnd(k * 3 + i * 11) * 0.06, life: 0.14 + rnd(k * 5 + i * 13) * 0.14 };
    });
    const cl: Cloud = {
      k, g, pos: g.querySelector(".cloud-pos")!, shape: g.querySelector(".cloud-shape")!, trail: g.querySelector(".trail")!, shards,
      cx, cy, hw: num(g.dataset.hw), hh: num(g.dataset.hh), fs: num(g.dataset.fs), ph: [0, 1, 2, 3, 4].map((i) => rnd(k * 13 + i) * 6.28),
      burst: 9, words: [], gone: false, apLast: -1, ap: 0, now: { x: 0, y: 0, r: 0 },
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
    hidden: hid, low, lift: rise, vmax, settle,
    minX: wide ? 20 : 24 - side, maxX: wide ? 615 : vbw - 20 + side, minY: ymin - (wide ? 10 : 2),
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
    cl.burst = sim.dep[k]! + (cl.words.length - 1) * WORD_GAP + 0.05;
  });
  const done_ = sim.done;
  const land_ = done_.map((t) => t - LEAD); // when each line's page jump starts
  const END = done_[3]! + 0.55;
  const lift = (k: number, T: number) => rise * back((T - land_[k]!) / GROW);
  const topAt = sim.pageTop;

  // --- Words: out of the thought, down the gutter, and onto the writing line. ---
  const sg = Math.min(0.52, 60 / Math.max(...pageWords.flat().map((p) => p.w)));
  const bez = (p: number[], i: number, t: number) => {
    const m = 1 - t, a = m * m * m, b = 3 * m * m * t, c = 3 * m * t * t, d = t * t * t;
    return [a * p[i]! + b * p[i + 2]! + c * p[i + 4]! + d * p[i + 6]!, a * p[i + 1]! + b * p[i + 3]! + c * p[i + 5]! + d * p[i + 7]!];
  };
  const along = (p: number[], u: number) => (u < p[16]! ? bez(p, 0, u / p[16]!) : bez(p, 8, (u - p[16]!) / (1 - p[16]!)));

  // --- Per-frame state. ---
  let t0: number | null = null, going = false, done = false, running = false, shown = false;
  let revealed = 0, marked = 0;
  const sample = [0, 0, 0, 0, 0, 0, 0];
  /** Where thought `cl` is drawn: the solver's place, plus its bobbing until the page arrives. */
  const place = (cl: Cloud, c: number, T: number) => {
    sim.at(cl.k, Math.min(T, cl.burst), sample);
    const f = 1 + cl.k * 0.13, calm = 1 - sm((T + 0.25) / 0.25), m = (wide ? 0.6 : 0.2) * sc * calm;
    const x = sample[0]! + (19 * Math.sin(2.6 * f * c + cl.ph[0]!) + 6 * Math.sin(5.3 * f * c + cl.ph[1]!)) * m;
    const y = sample[1]! + (14 * Math.sin(3.1 * f * c + cl.ph[2]!) + 5 * Math.sin(6.1 * f * c + cl.ph[3]!)) * m;
    const r = sample[2]! + (2.6 * Math.sin(2.3 * f * c + cl.ph[4]!) + 0.8 * Math.sin(5.7 * f * c + cl.ph[0]!)) * calm;
    return { x, y, r };
  };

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
      if (cl.gone) continue;
      const ap = (wide ? popIn : popSoft)(c01((c - POP_GAP * cl.k) / POP));
      cl.ap = ap;
      cl.now = place(cl, c, T);
      const { x, y, r } = cl.now;
      cl.pos.setAttribute("transform", `translate(${r2(x)} ${r2(y)}) rotate(${r2(r)} ${cl.cx} ${cl.cy})` + (ap === 1 ? "" : ` translate(${cl.cx} ${cl.cy}) scale(${r2(ap)}) translate(${-cl.cx} ${-cl.cy})`));
      if (cl.apLast < 0 || (cl.apLast === 0) !== (ap === 0)) {
        const o = ap > 0 ? "1" : "0";
        cl.g.setAttribute("opacity", o);
        cl.words.forEach((w) => w.el.forEach((e) => e.setAttribute("opacity", o)));
        cl.apLast = ap;
      }
      const tb2 = T - cl.burst;
      if (tb2 < 0) {
        // The outline squashes along the line of a hit and springs back; its words do not.
        const q = sample[3]! * (wide ? 1 : 0.2), axis = sample[4]!;
        cl.shape.setAttribute("transform", Math.abs(q) < 0.002 ? "" : `translate(${cl.cx} ${cl.cy}) rotate(${r2(axis - r)}) scale(${r5(1 - q)} ${r5(1 + q * 0.6)}) rotate(${r2(r - axis)}) translate(${-cl.cx} ${-cl.cy})`);
        cl.trail.setAttribute("transform", `translate(${r2(sample[5]!)} ${r2(sample[6]!)})`);
      } else if (tb2 < 0.34) {
        if (!cl.burstOn) {
          // The thought lets go: its outline goes and its lobes, each its own size, fly off the
          // way they were facing.
          cl.burstOn = true;
          cl.shape.setAttribute("visibility", "hidden");
          cl.trail.setAttribute("visibility", "hidden");
          cl.shards.forEach((s) => s.el.setAttribute("visibility", "visible"));
        }
        for (const s of cl.shards) {
          const t3 = Math.max(0, tb2 - s.dl), dd = (s.sp * (1 - Math.exp(-9 * t3))) / 9;
          s.el.setAttribute("transform", `translate(${r2(s.cx + Math.cos(s.a) * dd)} ${r2(s.cy + Math.sin(s.a) * dd - 0.12 * dd)}) scale(${r2(1 - sm(t3 / s.life))}) translate(${-s.cx} ${-s.cy})`);
          s.el.setAttribute("stroke-opacity", String(r2(sm(t3 / 0.05))));
        }
      } else {
        cl.g.setAttribute("visibility", "hidden");
        cl.gone = true;
      }
    }

    // The words.
    for (const cl of clouds) {
      const { x: nx, y: ny, r: nr } = cl.now, a1 = (nr * Math.PI) / 180, cs = Math.cos(a1), sn = Math.sin(a1);
      for (const w of cl.words) {
        const t = T - w.dep;
        let x: number, y: number, s: number, rot: number, x0 = 1, sx = 1, th_ = 0;
        if (t < w.fl) {
          // Where the word sits in its thought right now.
          const ox = (w.lx - cl.cx) * cl.ap, oy = (w.ly - cl.cy) * cl.ap;
          const hx = cl.cx + ox * cs - oy * sn + nx, hy = cl.cy + ox * sn + oy * cs + ny;
          if (t < 0) {
            x = hx; y = hy; s = (cl.fs / fs) * cl.ap; rot = nr;
          } else {
            if (!w.path) {
              // The route is fixed when the word leaves, from where it is at that very moment:
              // out and down into the gutter, never up across another thought, the dive, and an
              // elbow onto the writing line.
              const from = place(cl, w.dep + LEAD_IN, w.dep), a2 = (from.r * Math.PI) / 180;
              const fx = cl.cx + (w.lx - cl.cx) * Math.cos(a2) - (w.ly - cl.cy) * Math.sin(a2) + from.x;
              const fy = cl.cy + (w.lx - cl.cx) * Math.sin(a2) + (w.ly - cl.cy) * Math.cos(a2) + from.y;
              const gxw = sr + out - w.w * sg - rnd(w.dep * 91) * 8;
              const land = lineAt(w.k);
              const gy = Math.max(land - fs * 3.4 - rnd(w.dep * 7) * 20, fy + 30);
              const p = [fx, fy, fx + (gxw - fx) * 0.55, fy - 4, gxw, fy + 16, gxw, gy,
                gxw, gy, gxw, land - 6, gxw - 44, land, w.tx, land, 0, cl.fs / fs, fx, fy];
              const len = (i: number) => Math.hypot(p[i + 2]! - p[i]!, p[i + 3]! - p[i + 1]!) + Math.hypot(p[i + 4]! - p[i + 2]!, p[i + 5]! - p[i + 3]!) + Math.hypot(p[i + 6]! - p[i + 4]!, p[i + 7]! - p[i + 5]!);
              p[16] = len(0) / (len(0) + len(8));
              w.path = p;
            }
            x0 = t / w.fl;
            // a short tug first, then the whip, then the landing
            const u = ease(x0);
            const p = w.path, p16 = p[16]!, s0 = p[17]!;
            [x, y] = along(p, u);
            // for a moment the word still rides with its bubble (thrown, swaying) as it peels off
            const f = Math.max(0, 1 - x0 / 0.3) ** 2;
            if (f) { x += (hx - p[18]!) * f; y += (hy - p[19]!) * f; }
            const [x1, y1] = along(p, Math.min(1, u + 0.012));
            const d1 = Math.hypot(x1! - x!, y1! - y!) || 1;
            rot = ((y1! - y!) / d1) * 14;
            // Speed is felt: a fast word is drawn out along its way.
            sx = 1 + 0.3 * sm(((d1 / 0.012) * ((ease(Math.min(1, x0 + 0.03)) - u) / 0.03 / w.fl) - 1500) / 3000);
            th_ = (Math.atan2(y1! - y!, x1! - x!) * 180) / Math.PI;
            s = u < p16 * 0.5 ? s0 + (sg - s0) * sm(u / (p16 * 0.5)) : u < p16 + (1 - p16) * 0.3 ? sg : sg + (1 - sg) * sm((u - p16 - (1 - p16) * 0.3) / ((1 - p16) * 0.7));
          }
          // the last words of a line land as the page jumps: they arrive on the rising line
          if (w.k < 4) y -= lift(w.k, T) * sm((x0 - 0.7) / 0.3);
        } else {
          x = w.tx; y = lineAt(w.k) - lift(w.k, T); s = 1; rot = 0;
        }
        const mx = (w.w * s!) / 2, my = -fs * s! * 0.3;
        const tf = `translate(${r2(x!)} ${r2(y!)})` + (sx > 1.01 ? ` translate(${r2(mx)} ${r2(my)}) rotate(${r2(th_)}) scale(${r2(sx)} ${r2(1 / Math.sqrt(sx))}) rotate(${r2(-th_)}) translate(${r2(-mx)} ${r2(-my)})` : "") + ` rotate(${r2(rot!)}) scale(${r2(s!)})`;
        w.el[0]!.setAttribute("transform", tf);
        w.el[1]!.setAttribute("transform", tf);
      }
    }

    // The page and everything on it.
    if (T >= sim.start) {
      if (!shown) { sheet.style.visibility = "visible"; shown = true; }
      const e = (1 - c01((T - sim.start) / 0.4)) ** 2, cxm = sr / 2;
      sheet.setAttribute("transform", `translate(${r2(cxm)} ${r2(top)}) rotate(${r5(1.3 * e)}) scale(${r5(1 - 0.012 * e)} ${r5(1 + 0.04 * e)}) translate(${r2(-cxm)} ${-st})`);
      clipY(top);
    }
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

  const triggers: ScrollTrigger[] = [];
  const finish = () => {
    if (done) return;
    done = true;
    stop();
    sheet.removeAttribute("transform");
    if (caret) caret.style.opacity = "";
    slot.classList.add("is-done");
  };
  const dispose = () => { done = true; stop(); };
  // Start once, when about 60 % of what there is to see of the drawing is on screen (the
  // thoughts reach above the slot on wide screens), at any window height; never before.
  const box = svg.viewBox.baseVal;
  const look = () => {
    if (going || done) return;
    const r = slot.getBoundingClientRect(), u = r.height / box.height;
    const a = r.top + Math.min(0, ymin) * u, z = Math.max(r.bottom, r.top + (clouds[0]!.cy + clouds[0]!.hh) * u);
    const head = 64;
    if (Math.min(z, innerHeight) - Math.max(a, head) < 0.6 * Math.min(z - a, innerHeight - head)) return;
    going = true;
    gsap.ticker.add(frame);
    removeEventListener("scroll", look);
  };
  const stop = () => {
    gsap.ticker.remove(frame);
    removeEventListener("scroll", look);
    removeEventListener("resize", look);
    triggers.forEach((t) => t.kill());
  };

  // Start state: the page below the section.
  sheet.setAttribute("transform", `translate(0 ${hid - st})`);
  clouds.forEach((cl) => { cl.g.setAttribute("opacity", "0"); cl.shards.forEach((s) => s.el.setAttribute("visibility", "hidden")); });
  const scene: SpeedScene = { svg, started: () => going, settle: finish, dispose };
  if (location.search.includes("speedqa")) (window as unknown as Record<string, unknown>).__sp = () => ({ T: t0 === null ? null : gsap.ticker.time - t0, words: clouds.flatMap((c) => c.words.map((w) => ({ k: w.k, dep: w.dep, fl: w.fl }))), alive: clouds.map((c) => !c.gone), END, contacts: sim.contacts });

  if (slot.getBoundingClientRect().bottom < 0) { finish(); return scene; }
  addEventListener("scroll", look, { passive: true });
  addEventListener("resize", look, { passive: true });
  // Off screen either way, a started scene stops: the finished page is what is left.
  triggers.push(ScrollTrigger.create({ trigger: "#speed", start: "top bottom", end: "bottom top", onLeave: finish, onLeaveBack: () => { if (going) finish(); } }));
  look();
  return scene;
}
