// "Will it keep up?" (SpeedSlot.astro): four soft thoughts, one heavy page.
//
// The scene is a pure function of time. Every frame one ticker callback works out where each
// thought, word, the page, its lines and its dog ear are at time T (seconds from the page's
// contact with the lowest thought) and writes a few transform and path attributes; nothing is
// tweened, nothing is measured per frame, no layout. Ambient bobbing runs from the thoughts'
// first frame and never stops while they live. Knocks are closed-form damped springs added
// per bubble (a throw, a bump, a squash and a jelly wobble of each lobe, out of step), so a
// bubble keeps moving after the page has arrived and is bumped again at every landing.
//
// One word stream: a thought's words leave one after another along a round sweep (different
// for each thought) into the page's blank right gutter, dive, and turn onto the writing line;
// the next thought starts while the last words are still in the air. The ticker is removed
// when the scene ends, so nothing runs afterwards.
import { gsap } from "gsap";
import { ScrollTrigger } from "gsap/ScrollTrigger";

export interface SpeedScene { svg: SVGSVGElement; started: () => boolean; settle: () => void; dispose: () => void }

const NS = "http://www.w3.org/2000/svg";
const rnd = (n: number) => { const x = Math.sin(n * 12.9898 + 78.233) * 43758.5453; return x - Math.floor(x); };
const sm = (x: number) => (x <= 0 ? 0 : x >= 1 ? 1 : x * x * (3 - 2 * x));
const c01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);
const r2 = (n: number) => Math.round(n * 100) / 100;
const r5 = (n: number) => Math.round(n * 1e5) / 1e5; // scale and matrix terms multiply coordinates in the hundreds
const num = (v: string | undefined) => Number(v ?? 0);
const all = <T extends Element>(sel: string, scope: ParentNode) => Array.from(scope.querySelectorAll<T>(sel));
/** A damped spring from rest with initial speed v, heading for home H (0 = a plain knock). */
const spring = (t: number, H: number, v: number, a: number, b: number) =>
  t <= 0 ? 0 : H - Math.exp(-a * t) * (H * Math.cos(b * t) + ((a * H - v) / b) * Math.sin(b * t));
/** back.out(1.2): the page's small spring when a line lands. */
const back = (x: number) => (x <= 0 ? 0 : x >= 1 ? 1 : 1 + 2.2 * (x - 1) ** 3 + 1.2 * (x - 1) ** 2);

// Times in seconds from contact. Words of thought k leave at DEP[k] + i * IV[k], fly FL[k], and
// the line is complete when the last one lands. Tempo rises; each thought starts while the
// one before is still in the air; between landings the page has 0.1 s or more to lift a line.
const IV = [0.064, 0.048, 0.042, 0.036];
const FL = [0.44, 0.5, 0.46, 0.42];
const GAP = 0.07; // a line has this long to lift before the next thought's first word runs onto the writing line
const LEAD = 0.07; // the page jumps this long before a line's last word lands, so the word lands on the rising line
const DEP = [0, 0, 0, 0]; // set below from the geometry
// The direction a thought's words first swing out (up, clear of the words still waiting) and
// how high they climb before they bend: a different round sweep for each thought.
const SWING = [-92, -104, -84, -76];
const CLIMB = [70, 125, 100, 150];
const GROW = 0.2;
const BOB = 0.95; // bubbles alone, before contact

interface Ev { t: number; hx: number; vx: number; hy: number; vy: number; vr: number; q: number; ax: number; ay: number; anchor?: number }
interface Word {
  k: number; i: number; text: string; lx: number; ly: number; w: number; tx: number; dep: number; fl: number;
  el: SVGTextElement[]; path?: number[];
}
interface Cloud {
  k: number; g: SVGGElement; pos: SVGGElement; shape: SVGPathElement; trail: SVGGElement;
  shards: { el: SVGPathElement; cx: number; cy: number; a: number; sp: number; spin: number; dl: number; life: number }[];
  pts: number[][]; u: number[][]; om: number[]; ps: number[]; cx: number; cy: number; hh: number; top: number; bottom: number; fs: number;
  a: number; b: number; ph: number[]; ev: Ev[]; burst: number; words: Word[]; gone: boolean; apLast: number; ap: number; burstOn?: boolean;
}

export function buildSpeed(slot: HTMLElement, svg: SVGSVGElement): SpeedScene | null {
  const st = num(svg.dataset.pageTop), low = num(svg.dataset.pageLow), land = num(svg.dataset.land);
  const hid = num(svg.dataset.hidden), step = num(svg.dataset.step), homeX = num(svg.dataset.homeX);
  const fs = num(svg.dataset.pageFs), sr = num(svg.dataset.sheetRight), fold = num(svg.dataset.fold);
  const ymin = num(svg.dataset.ymin), sc = num(svg.dataset.vbw) / 600;
  const sheet = svg.querySelector<SVGGElement>(".sheet");
  const ear = svg.querySelector<SVGPathElement>(".sheet-ear");
  const caret = svg.querySelector<SVGRectElement>(".caret");
  const lightRect = svg.querySelector<SVGRectElement>(".clip-light");
  const darkRect = svg.querySelector<SVGRectElement>(".clip-dark");
  const flyLight = svg.querySelector<SVGGElement>(".fly-light");
  const flyDark = svg.querySelector<SVGGElement>(".fly-dark");
  const lines = all<SVGTextElement>(".home-line", svg);
  if (!fs || !step || !sheet || !ear || !lightRect || !darkRect || !flyLight || !flyDark || lines.length !== 4) return null;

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
  const maxLine = Math.max(...lines.map((line) => line.getBBox().width));
  // The dive runs down the sheet's right-hand edge: wide, half beside the page on the night;
  // on the phone, just inside it (the screen's edge is close). Clear of the printed lines and
  // of the words of every thought, so it never crosses text.
  const out = sc > 0.95 ? 36 : -6;
  const gx = sr + out - 30; // a nominal middle of the dive, for the first guesses of the schedule
  if (caret) caret.setAttribute("x", String(homeX + lines[3]!.getBBox().width + fs * 0.36));

  // --- The thoughts. ---
  const clouds: Cloud[] = all<SVGGElement>(".thought-cloud", svg).map((g, k) => {
    const pts = (g.dataset.pts ?? "").split(" ").map((p) => p.split(",").map(Number));
    const cx = num(g.dataset.cx), cy = num(g.dataset.cy);
    const shards = all<SVGPathElement>(".shard", g).map((el, i) => {
      const sx = num(el.getAttribute("cx") ?? undefined), sy = num(el.getAttribute("cy") ?? undefined);
      const out = Math.atan2(sy - cy, sx - cx) + (rnd(k * 9 + i) - 0.5) * 1.1;
      return { el, cx: sx, cy: sy, a: out, sp: (50 + rnd(k * 7 + i * 3) ** 2 * 480) * sc, spin: 0, dl: rnd(k * 3 + i * 11) * 0.06, life: 0.14 + rnd(k * 5 + i * 13) * 0.14 };
    });
    const cl: Cloud = {
      k, g, pos: g.querySelector(".cloud-pos")!, shape: g.querySelector(".cloud-shape")!, trail: g.querySelector(".trail")!, shards,
      pts, cx, cy, hh: num(g.dataset.hh), top: num(g.dataset.top), bottom: num(g.dataset.bottom), fs: num(g.dataset.fs),
      u: pts.map(([x, y]) => { const d = Math.hypot(x! - cx, y! - cy) || 1; return [(x! - cx) / d, (y! - cy) / d]; }),
      om: pts.map((_, j) => 18 + rnd(k * 31 + j) * 20), ps: pts.map((_, j) => rnd(k * 17 + j + 3) * 6.28),
      a: 8 + k * 0.8, b: 11 + k * 1.5, ph: [0, 1, 2, 3, 4].map((i) => rnd(k * 13 + i) * 6.28), ev: [],
      burst: 9, words: [], gone: false, apLast: -1, ap: 0,
    };
    return cl;
  });
  if (clouds.length !== 4 || clouds.some((c) => c.pts.length < 5)) return null;

  // The schedule. The first thought leaves at contact; each next one starts so that its first
  // word turns onto the writing line GAP after the line before has landed (so the page has
  // lifted it), while the words before it are still in the air.
  const ease = (x: number) => (x < 0.5 ? 0.5 * Math.pow(2 * x, 1.35) : 1 - 0.5 * Math.pow(2 * (1 - x), 1.8));
  const easeInv = (u: number) => { let a = 0, b = 1; for (let i = 0; i < 24; i++) { const m = (a + b) / 2; if (ease(m) < u) a = m; else b = m; } return a; };
  let prevLand = 0;
  for (let k = 0; k < 4; k++) {
    if (k) {
      const cl = clouds[k]!, gy = st + (4 - k) * step - fs * 1.1 - 10;
      const len1 = 1.2 * Math.hypot(gx - cl.cx, gy - cl.cy) + 80, len2 = land - 50 - gy;
      const run = (len1 + len2) / (len1 + len2 + 50 + (gx - homeX));
      DEP[k] = prevLand + GAP - FL[k]! * easeInv(run);
    }
    prevLand = DEP[k]! + 4 * IV[k]! + FL[k]! - LEAD;
  }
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
      return { k, i, text: p.text, lx: o.x, ly: o.y, w: p.w, tx: p.x, dep: DEP[k]! + i * IV[k]!, fl: FL[k]!, el };
    });
    // The last word leaves, and a beat later the thought breaks into its lobes.
    cl.burst = DEP[k]! + (cl.words.length - 1) * IV[k]! + 0.1;
  });
  const done_ = clouds.map((cl) => { const w = cl.words[cl.words.length - 1]!; return w.dep + w.fl; });
  const land_ = done_.map((t) => t - LEAD); // when each line's page jump starts
  const END = done_[3]! + 0.55;
  const lift = (k: number, T: number) => step * back((T - land_[k]!) / GROW);

  // --- Knocks. The page's hit throws the lowest thought up and bumps the next, which tips and
  // swerves away; the impulse runs up the chain, later and weaker. Every landing bumps the
  // thoughts that are left again. ---
  const th = clouds.map((c) => num(c.g.dataset.throw));
  const kick = (cl: Cloud, t: number, hx: number, vx: number, hy: number, vy: number, vr: number, q: number, anchor = 0) => {
    const n = Math.hypot(vx, vy) || 1;
    cl.ev.push({ t, hx: hx * sc, vx: vx * sc, hy, vy: vy * sc, vr, q, ax: anchor ? 0 : vx / n, ay: anchor ? 1 : vy / n, anchor });
  };
  // Every thought is thrown, one after the other as if they touched: up and to its free side,
  // a turn, a squash against the next, then its own spring back (and on).
  const wide = sc > 0.95;
  const hxs = wide ? [16, -26, 40, -22] : [10, 36, -30, 50];
  const vrs = [150, -330, 290, -260], qs = [0.2, 0.3, 0.26, 0.24], t_ = [0, 0.055, 0.115, 0.18];
  clouds.forEach((cl, k) => kick(cl, t_[k]!, hxs[k]!, hxs[k]! * 9, -th[k]!, -th[k]! * (k ? 8 : 4.6), vrs[k]!, qs[k]!, k ? 0 : 1));
  // Every landing and every burst pushes the thoughts still there, nearer ones harder.
  const bump = (at: number, k: number, f: number) => {
    for (let j = k + 1; j < 4; j++) {
      const s = (j + k) % 2 ? 1 : -1, d = j - k;
      kick(clouds[j]!, at + 0.025 * d, 0, (760 * s * f) / d, 0, (-1100 * f) / d, 180 * s * f, 0.1 / d);
    }
  };
  land_.forEach((tl, k) => bump(tl, k, 1));
  clouds.forEach((cl, k) => bump(cl.burst, k, 0.6));

  // --- The page. ---
  const b0 = clouds[0]!.bottom;
  const u0 = 1 - Math.pow((b0 - low) / (hid - low), 0.25);
  const arrive = 0.32 * (1 - u0); // when the rise ends (the settle follows)
  const topAt = (T: number) => {
    const u = c01(u0 + T / 0.32);
    let y = low + (hid - low) * (1 - u) ** 4;
    const t = T - arrive;
    if (t > 0) y -= 5 * Math.exp(-16 * t) * Math.sin(34 * t);
    for (const l of land_) y -= step * back((T - l) / GROW);
    return y;
  };
  const flap = (t: number) => (t > 0 && t < 0.6 ? Math.exp(-6.5 * t) * Math.abs(Math.sin(15 * t)) : 0);

  // --- Words: a round sweep per thought into the gutter, down it, and onto the writing line. ---
  const sg = Math.min(0.52, 60 / Math.max(...pageWords.flat().map((p) => p.w)));
  const bez = (p: number[], i: number, t: number) => {
    const m = 1 - t, a = m * m * m, b = 3 * m * m * t, c = 3 * m * t * t, d = t * t * t;
    return [a * p[i]! + b * p[i + 2]! + c * p[i + 4]! + d * p[i + 6]!, a * p[i + 1]! + b * p[i + 3]! + c * p[i + 5]! + d * p[i + 7]!];
  };
  const along = (p: number[], u: number) => (u < p[16]! ? bez(p, 0, u / p[16]!) : bez(p, 8, (u - p[16]!) / (1 - p[16]!)));

  // --- Per-frame state. ---
  let t0: number | null = null, tb = -1, done = false, running = false, shown = false;
  let revealed = 0;
  const body = (cl: Cloud, c: number, T: number) => {
    const f = 1 + cl.k * 0.13;
    let x = (19 * Math.sin(2.6 * f * c + cl.ph[0]!) + 6 * Math.sin(5.3 * f * c + cl.ph[1]!)) * sc;
    let y = (14 * Math.sin(3.1 * f * c + cl.ph[2]!) + 5 * Math.sin(6.1 * f * c + cl.ph[3]!)) * sc;
    let r = 3.6 * Math.sin(2.3 * f * c + cl.ph[4]!) + 1.2 * Math.sin(5.7 * f * c + cl.ph[0]!);
    const sq: number[][] = [];
    for (const e of cl.ev) {
      const t = T - e.t;
      if (t <= 0) continue;
      x += spring(t, e.hx, e.vx, cl.a, cl.b);
      y += spring(t, e.hy, e.vy, cl.a, cl.b);
      r += spring(t, 0, e.vr, cl.a, cl.b);
      if (t < 0.9) sq.push([e.q * Math.exp(-8 * t) * Math.sin(31 * t), e.ax, e.ay, e.anchor ?? 0, t, e.q]);
    }
    let anch = 0;
    for (const s of sq) if (s[3]) anch += s[0]! * cl.hh;
    // Leaning towards the page just before its words go (and a pull on the outline).
    const lean = sm((T - DEP[cl.k]! + 0.34) / 0.34) * (1 - sm((T - cl.burst) / 0.1));
    const tx = gx - cl.cx, ty = land - cl.cy, tn = Math.hypot(tx, ty) || 1;
    x += (lean * 26 * tx * sc) / tn;
    y += (lean * 16 * ty * sc) / tn;
    r += lean * (tx > 0 ? 5 : -5);
    return { x, y, r, sq, lean, anch, dx: tx / tn, dy: ty / tn };
  };

  const clipY = (top: number) => {
    darkRect.setAttribute("y", String(r2(top)));
    lightRect.setAttribute("y", String(r2(top - 4400)));
  };

  const frame = (now: number) => {
    if (tb < 0) tb = now;
    const c = now - tb;
    const T = t0 === null ? -9 : now - t0;
    const top = T < -1 ? low + (hid - low) : topAt(T);

    // The thoughts.
    for (const cl of clouds) {
      if (cl.gone) continue;
      const ap = sm((c - 0.1 * ((cl.k * 3) % 4) - 0.05) / 0.6);
      cl.ap = ap;
      const bd = body(cl, c, T);
      let y = bd.y + (1 - ap) * 18 * sc;
      // The page is a floor: it never covers a thought, it pushes it. And the section's top
      // edge (on the phone, the text above) is a ceiling.
      const bot = cl.bottom + y + bd.anch;
      if (bot > top - 1.5) y -= (bot - top + 1.5) * 0.55;
      const lim = top - 1.5 - y;
      if (cl.top + y < ymin) y = ymin - cl.top;
      cl.pos.setAttribute("transform", `translate(${r2(bd.x)} ${r2(y)}) rotate(${r2(bd.r)} ${cl.cx} ${cl.cy})`);
      if (cl.apLast !== ap) {
        const o = String(r2(c01(ap * 1.6)));
        cl.g.setAttribute("opacity", o);
        if (ap < 1 || cl.apLast < 1) cl.words.forEach((w) => w.el.forEach((e) => e.setAttribute("opacity", o)));
        cl.apLast = ap;
      }
      const tb2 = T - cl.burst;
      if (tb2 < 0) {
        // Outline: points round the thought, each breathing out of step, wobbling after every
        // knock, squashed along the knock's axis; text and trail are not.
        let d = "";
        const n = cl.pts.length, P: number[][] = [];
        for (let j = 0; j < n; j++) {
          const [px, py] = cl.pts[j]!, [ux, uy] = cl.u[j]!;
          let k = (0.8 + 0.2 * ap) * (1 + 0.04 * Math.sin(cl.om[j]! * 0.2 * c + cl.ps[j]!));
          for (const s of bd.sq) k += s[5]! * 0.32 * Math.exp(-4.5 * s[4]!) * Math.sin(cl.om[j]! * s[4]! + cl.ps[j]!);
          const pull = Math.max(0, ux! * bd.dx + uy! * bd.dy);
          k += bd.lean * 0.3 * pull * pull;
          let vx = (px! - cl.cx) * k, vy = (py! - cl.cy) * k, ay = 0;
          for (const s of bd.sq) {
            const al = vx * s[1]! + vy * s[2]!, q = s[0]!;
            vx += q * (0.5 * vx - 1.5 * al * s[1]!);
            vy += q * (0.5 * vy - 1.5 * al * s[2]!);
            if (s[3]) ay += q * cl.hh;
          }
          // The page's edge flattens what it presses on, and the lobes bulge to the sides.
          let qy = cl.cy + vy + ay, qx = cl.cx + vx;
          if (qy > lim) { qx += Math.sign(vx) * (qy - lim) * 0.45; qy = lim; }
          P.push([qx, qy]);
        }
        for (let j = 0; j < n; j++) {
          const p = P[j]!, q = P[(j + 1) % n]!, r = 0.58 * Math.hypot(q[0]! - p[0]!, q[1]! - p[1]!);
          d += (j ? "" : `M${r2(p[0]!)} ${r2(p[1]!)}`) + `A${r2(r)} ${r2(r)} 0 0 1 ${r2(q[0]!)} ${r2(q[1]!)}`;
        }
        cl.shape.setAttribute("d", d + "Z");
        const tl = body(cl, c - 0.04, T - 0.08);
        cl.trail.setAttribute("transform", `translate(${r2(2.4 * Math.sin(1.3 * c + cl.ph[0]!) + (tl.x - bd.x) * 0.9)} ${r2(2 * Math.sin(1.7 * c + cl.ph[1]!) + (tl.y - bd.y) * 0.9)})`);
      } else if (tb2 < 0.34) {
        if (!cl.burstOn) {
          // The thought lets go: its outline goes slack (a plain polygon, no edge) and shrinks
          // while the lobes, each its own size, fly off the way they were facing.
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
      const lag = body(cl, c - 0.1, T);
      const k0 = (lag.r * Math.PI) / 180, cs = Math.cos(k0), sn = Math.sin(k0);
      const rise = (1 - cl.ap) * 18 * sc;
      for (const w of cl.words) {
        const t = T - w.dep;
        let x: number, y: number, s: number, rot: number, x0 = 1;
        if (t < w.fl) {
          // Where the word sits in its thought right now (swaying a beat behind the body).
          const ox = w.lx - cl.cx, oy = w.ly - cl.cy;
          const hx = cl.cx + ox * cs - oy * sn + lag.x, hy = cl.cy + ox * sn + oy * cs + lag.y + rise;
          if (t < 0) {
            x = hx; y = hy; s = (cl.fs / fs) * (0.8 + 0.2 * cl.ap); rot = lag.r * 0.6;
          } else {
            if (!w.path) {
              // The route is fixed when the word leaves, from where it is then: a swing out of
              // the bubble, a turn into the gutter (heading down), the dive, and an elbow onto
              // the writing line.
              const gxw = sr + out - w.w * sg - rnd(w.dep * 91) * 8;
              const gy = st + (4 - w.k) * step - fs * 1.1 - rnd(w.dep * 7) * 20;
              // the words of one thought fan out a little, so a swarm, not a stack
              const a = ((SWING[w.k]! + (w.i - 2) * 4) * Math.PI) / 180, l1 = (0.3 * Math.hypot(gxw - hx, gy - hy) + CLIMB[w.k]!) * (0.96 + 0.03 * w.i), l2 = 0.4 * Math.abs(gy - hy) + 40;
              const top = ymin + 30 * sc;
              const p = [hx, hy, hx + Math.cos(a) * l1, Math.max(top, hy + Math.sin(a) * l1), gxw, Math.max(top, gy - l2), gxw, gy,
                gxw, gy, gxw, land - 6, gxw - 44, land, w.tx, land, 0, cl.fs / fs, hx, hy];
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
            rot = ((y1! - y!) / (Math.hypot(x1! - x!, y1! - y!) || 1)) * 14;
            s = u < p16 * 0.5 ? s0 + (sg - s0) * sm(u / (p16 * 0.5)) : u < p16 + (1 - p16) * 0.3 ? sg : sg + (1 - sg) * sm((u - p16 - (1 - p16) * 0.3) / ((1 - p16) * 0.7));
          }
          // the last words of a line land as the page jumps: they arrive on the rising line
          if (w.k < 4) y -= lift(w.k, T) * sm((x0 - 0.7) / 0.3);
        } else {
          x = w.tx; y = land - lift(w.k, T); s = 1; rot = 0;
        }
        const tf = `translate(${r2(x!)} ${r2(y!)}) rotate(${r2(rot!)}) scale(${r2(s!)})`;
        w.el[0]!.setAttribute("transform", tf);
        w.el[1]!.setAttribute("transform", tf);
      }
    }

    // The page, its lines and its ear.
    if (T > -1) {
      if (!shown) { sheet.style.visibility = "visible"; shown = true; }
      const u = c01(u0 + T / 0.32), e = (1 - u) ** 2, cxm = sr / 2;
      sheet.setAttribute("transform", `translate(${r2(cxm)} ${r2(top)}) rotate(${r5(1.3 * e)}) scale(${r5(1 - 0.012 * e)} ${r5(1 + 0.04 * e)}) translate(${r2(-cxm)} ${-st})`);
      clipY(top);
      // The ear turns about the crease: a scale across it (A and B stay where they are), so it
      // opens a little after the page's arrival and after each landing, and ends exactly shut.
      let fl = 1.5 * flap(T - arrive + 0.02);
      for (const l of land_) fl += 0.8 * flap(T - l);
      const k = Math.cos(Math.min(fl, 1.3)) - 1, q = (st - sr + fold) / 2;
      ear.setAttribute("transform", fl > 0.002 ? `matrix(${r5(1 + k / 2)} ${r5(-k / 2)} ${r5(-k / 2)} ${r5(1 + k / 2)} ${r5(k * q)} ${r5(-k * q)})` : "");
      lines.forEach((line, i) => {
        let y = (4 - i) * step;
        for (let k = i; k < 4; k++) y -= lift(k, T);
        line.setAttribute("transform", `translate(0 ${r2(y)})`);
      });
    }
    // Lines appear as their last word lands, exactly under it; the flying copies retire.
    while (revealed < 4 && T >= done_[revealed]!) {
      lines[revealed]!.style.opacity = "1";
      clouds[revealed]!.words.forEach((w) => w.el.forEach((e) => e.setAttribute("visibility", "hidden")));
      revealed++;
    }
    if (caret) caret.style.opacity = String(r2(sm((T - done_[3]! - 0.1) / 0.25)));
    if (T > END) finish();
  };

  const run = (on: boolean) => {
    if (on === running || done) return;
    running = on;
    on ? gsap.ticker.add(frame) : gsap.ticker.remove(frame);
  };
  const triggers: ScrollTrigger[] = [];
  const finish = () => {
    if (done) return;
    done = true;
    gsap.ticker.remove(frame);
    triggers.forEach((t) => t.kill());
    sheet.removeAttribute("transform");
    ear.removeAttribute("transform");
    lines.forEach((l) => l.removeAttribute("transform"));
    slot.classList.add("is-done");
  };
  const dispose = () => { done = true; gsap.ticker.remove(frame); triggers.forEach((t) => t.kill()); };

  // Start states: the sheet below the section, the lines on the one writing line.
  sheet.setAttribute("transform", `translate(0 ${hid - st})`);
  clouds.forEach((cl) => { cl.g.setAttribute("opacity", "0"); cl.shards.forEach((s) => s.el.setAttribute("visibility", "hidden")); });
  const scene: SpeedScene = { svg, started: () => t0 !== null, settle: finish, dispose };
  if (location.search.includes("speedqa")) (window as unknown as Record<string, unknown>).__sp = () => ({ T: t0 === null ? null : gsap.ticker.time - t0, words: clouds.flatMap((c) => c.words.map((w) => ({ k: w.k, dep: w.dep, fl: w.fl }))), alive: clouds.map((c) => !c.gone), END });

  if (slot.getBoundingClientRect().bottom < 0) { finish(); return scene; }
  triggers.push(ScrollTrigger.create({ trigger: slot, start: "top 96%", end: "bottom top", onToggle: (self) => { if (t0 === null) run(self.isActive); } }));
  triggers.push(ScrollTrigger.create({ trigger: slot, start: "top 36%", once: true, onEnter: () => { run(true); t0 = gsap.ticker.time + BOB; } }));
  triggers.push(ScrollTrigger.create({ trigger: "#speed", start: "bottom top", once: true, onEnter: finish }));
  return scene;
}
