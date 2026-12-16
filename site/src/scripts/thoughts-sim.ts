// "Will it keep up?": the four thoughts as soft bodies, and the page that hits them.
//
// A small solver of our own, no DOM and no clock: position, speed, spin, mass, restitution,
// friction and a few contact passes at a fixed step. The whole flight is worked out once,
// when the scene starts, and played back by time, so it is the same on every run and at every
// frame rate. Distances are drawing units, times seconds from the page's first touch (T = 0).
//
// Each thought is an ellipse (its drawn outline). The page is a floor of endless mass that
// moves; the section's edges are walls. A thought's words leave a beat after it is first hit,
// and it stops colliding when the last has gone.

/** A thought at rest: centre, half width, half height and how many words it holds. */
export interface SimBody { cx: number; cy: number; a: number; b: number; words: number }
export interface SimSetup {
  bodies: SimBody[];
  /** The page: hidden below, then low (first arrival), then up by `lift` as each line lands. */
  hidden: number; low: number; lift: number;
  /** Walls (left, right) and ceiling the outlines bounce off. */
  minX: number; maxX: number; minY: number;
  /** The fastest a thought may travel. */
  vmax: number;
  /** How long the page takes from its hit to rest. */
  settle: number;
}
/** A first touch of two things: `a` is a thought, `b` a thought, the page (-1) or an edge (-2). */
export interface Contact { t: number; a: number; b: number; speed: number }
export interface Sim {
  /** When each thought's first word leaves, and when its line is complete. */
  dep: number[]; done: number[];
  contacts: Contact[];
  /** When the page first touches is 0; it starts this long before. */
  start: number;
  pageTop(T: number): number;
  /** Writes one thought's state at time T into `out`: dx, dy, turn (deg), dent, dent axis (deg), dots dx, dots dy. */
  at(k: number, T: number, out: number[]): number[];
}

/** Words of one thought leave this far apart, fly this long, after waiting this long from the hit. */
export const WORD_GAP = 0.024, FLIGHT = 0.3, HOLD = 0.2;
const LEAD = 0.05; // the page jumps this long before a line's last word lands
const GROW = 0.12; // a line's jump
const APPROACH = 1500; // the page's speed on its way up
const H = 1 / 240; // the step
const END = 1.5;
const BOUNCE = 0.7, FRICTION = 0.2, DRAG = 0.5, PASSES = 4;
const FIELDS = 7;
const DIRS = Array.from({ length: 48 }, (_, i) => { const a = (i / 48) * Math.PI * 2; return [Math.cos(a), Math.sin(a)] as const; });

/** back.out(1.2): the page's small spring when a line lands. */
export const back = (x: number) => (x <= 0 ? 0 : x >= 1 ? 1 : 1 + 2.2 * (x - 1) ** 3 + 1.2 * (x - 1) ** 2);
const clamp = (x: number, m: number) => (x < -m ? -m : x > m ? m : x);

interface State {
  x: number; y: number; vx: number; vy: number; r: number; vr: number;
  q: number; vq: number; axis: number; tx: number; ty: number; tvx: number; tvy: number;
  m: number; i: number; hit: number; burst: number;
}

export function simulate(set: SimSetup): Sim {
  const { bodies, hidden, low, lift, minX, maxX, minY, vmax } = set;
  const n = bodies.length;
  const b0 = Math.max(...bodies.map((b) => b.cy + b.b));
  // It comes up fast, gives up most of its speed in the hit and slows to rest at `low`.
  const push = Math.max(0, b0 - low), start = -Math.min(0.14, (hidden - b0) / APPROACH);
  const dep = bodies.map(() => Infinity), done = bodies.map(() => Infinity);
  const pageTop = (T: number) => {
    let y = T < 0 ? b0 + (hidden - b0) * Math.min(1, T / start) : low + push * (1 - Math.min(1, T / set.settle)) ** 2;
    for (const d of done) y -= lift * back((T - d + LEAD) / GROW);
    return y;
  };
  const s: State[] = bodies.map((b) => {
    const m = (b.a * b.b) / 1000;
    return { x: b.cx, y: b.cy, vx: 0, vy: 0, r: 0, vr: 0, q: 0, vq: 0, axis: 90, tx: b.cx, ty: b.cy, tvx: 0, tvy: 0, m, i: (m * (b.a * b.a + b.b * b.b)) / 4, hit: Infinity, burst: Infinity };
  });
  const contacts: Contact[] = [];
  let touching = new Set<string>();
  const steps = Math.ceil(END / H) + 1;
  const data = new Float32Array(steps * n * FIELDS);

  const timeThought = (k: number, T: number) => {
    const c = s[k]!;
    if (c.hit !== Infinity) return;
    c.hit = T;
    // Lines fill in order: a thought never speaks before the one under it has begun.
    dep[k] = Math.max(T + HOLD, k ? (dep[k - 1] ?? 0) + 0.16 : 0);
    const last = dep[k]! + (bodies[k]!.words - 1) * WORD_GAP;
    done[k] = last + FLIGHT;
    c.burst = last + 0.05;
  };
  const dent = (c: State, speed: number, nx: number, ny: number) => {
    const push = Math.min(2.6, speed / 420);
    if (push * 0.9 < Math.abs(c.vq) * 0.5) return;
    c.vq += push;
    c.axis = (Math.atan2(ny, nx) * 180) / Math.PI;
  };
  /** The point of thought `k`'s outline furthest along (nx, ny), from its centre, as it is turned. */
  const reach = (k: number, nx: number, ny: number) => {
    const t = (s[k]!.r * Math.PI) / 180, c = Math.cos(t), sn = Math.sin(t);
    const lx = nx * c + ny * sn, ly = -nx * sn + ny * c; // the direction as the thought sees it
    const { a, b } = bodies[k]!;
    const d = Math.hypot(a * lx, b * ly);
    const px = (a * a * lx) / d, py = (b * b * ly) / d;
    return { d, x: px * c - py * sn, y: px * sn + py * c };
  };
  const support = (k: number, nx: number, ny: number) => reach(k, nx, ny).d;

  for (let step = 0; step < steps; step++) {
    const T = step * H;
    const top = pageTop(T), vp = (top - pageTop(T - H)) / H;
    const alive = s.map((c) => T < c.burst);
    const now = new Set<string>();
    const touch = (a: number, b: number, speed: number) => {
      const key = a + ":" + b;
      now.add(key);
      if (!touching.has(key) && speed > 40) contacts.push({ t: Math.round(T * 1000) / 1000, a, b, speed: Math.round(speed) });
    };
    s.forEach((c, k) => {
      if (!alive[k]) return;
      const slow = Math.exp(-DRAG * H);
      c.vx *= slow; c.vy *= slow;
      c.x += c.vx * H; c.y += c.vy * H;
      // It turns when hit off centre and rights itself, so its words stay readable.
      c.vr += (-160 * c.r - 9 * c.vr) * H; c.r = clamp(c.r + c.vr * H, 8);
      c.vq += (-900 * c.q - 17 * c.vq) * H; c.q = clamp(c.q + c.vq * H, 0.1);
    });
    for (let pass = 0; pass < PASSES; pass++) {
      for (let a = 0; a < n; a++) {
        for (let b = a + 1; b < n; b++) {
          if (!alive[a] || !alive[b]) continue;
          const A = s[a]!, B = s[b]!;
          const dx = B.x - A.x, dy = B.y - A.y;
          let sep = -Infinity, nx = 0, ny = -1;
          for (const [ux, uy] of DIRS) {
            const d = dx * ux + dy * uy - support(a, ux, uy) - support(b, ux, uy);
            if (d > sep) { sep = d; nx = ux; ny = uy; }
          }
          if (sep > 0) continue;
          const inv = 1 / A.m + 1 / B.m;
          const push = -sep / inv;
          A.x -= (nx * push) / A.m; A.y -= (ny * push) / A.m;
          B.x += (nx * push) / B.m; B.y += (ny * push) / B.m;
          const vn = (B.vx - A.vx) * nx + (B.vy - A.vy) * ny;
          touch(a, b, Math.max(0, -vn));
          if (vn >= 0) continue;
          const j = (-(1 + BOUNCE) * vn) / inv;
          const jt = clamp(-((B.vx - A.vx) * -ny + (B.vy - A.vy) * nx) / inv, FRICTION * j);
          const ix = nx * j - ny * jt, iy = ny * j + nx * jt;
          A.vx -= ix / A.m; A.vy -= iy / A.m;
          B.vx += ix / B.m; B.vy += iy / B.m;
          // Spin from where on the outline the blow lands.
          const ra = reach(a, nx, ny), rb = reach(b, -nx, -ny);
          A.vr += ((ra.x * -iy - ra.y * -ix) / A.i) * 57.3 * 0.9;
          B.vr += ((rb.x * iy - rb.y * ix) / B.i) * 57.3 * 0.9;
          dent(A, -vn, nx, ny); dent(B, -vn, nx, ny);
          if (-vn > 40) { timeThought(a, T); timeThought(b, T); }
        }
      }
      s.forEach((c, k) => {
        if (!alive[k]) return;
        const a = support(k, 1, 0), b = support(k, 0, 1); // half the width and height, as turned
        if (c.x - a < minX) { touch(k, -2, -c.vx); c.x = minX + a; if (c.vx < 0) { dent(c, -c.vx, 1, 0); c.vx *= -BOUNCE; } }
        if (c.x + a > maxX) { touch(k, -2, c.vx); c.x = maxX - a; if (c.vx > 0) { dent(c, c.vx, 1, 0); c.vx *= -BOUNCE; } }
        if (c.y - b < minY) { touch(k, -2, -c.vy); c.y = minY + b; if (c.vy < 0) { dent(c, -c.vy, 0, 1); c.vy *= -BOUNCE; } }
        // The page last: nothing goes through it.
        const pen = c.y + b - top;
        if (pen > 0) {
          c.y -= pen;
          const speed = c.vy - vp;
          if (speed > 0) {
            touch(k, -1, speed);
            const v = Math.max(-vmax, vp);
            c.vy = Math.max(-vmax, v - BOUNCE * Math.min(speed, vmax) * 0.5);
            // The page is flat: a thought off the middle of it is tipped and sent outward.
            const off = (c.x - (minX + maxX) / 2) / (maxX - minX);
            c.vx += off * Math.min(speed, vmax) * 0.5;
            c.vr += off * Math.min(speed, vmax) * 0.5;
            dent(c, Math.min(speed, vmax), 0, 1);
            timeThought(k, T);
          }
        }
      });
    }
    touching = now;
    // A thought never reached is let go all the same, a beat after the one under it.
    for (let k = 0; k < n; k++) if (s[k]!.hit === Infinity && T > (k ? (dep[k - 1] ?? Infinity) + 0.1 : 0.05)) timeThought(k, T);
    s.forEach((c, k) => {
      const v = Math.hypot(c.vx, c.vy);
      if (v > vmax) { c.vx *= vmax / v; c.vy *= vmax / v; }
      // The dots follow on a spring of their own.
      c.tvx += (420 * (c.x - c.tx) - 18 * c.tvx) * H; c.tvy += (420 * (c.y - c.ty) - 18 * c.tvy) * H;
      c.tx += c.tvx * H; c.ty += c.tvy * H;
      const o = (step * n + k) * FIELDS;
      data[o] = c.x - bodies[k]!.cx; data[o + 1] = c.y - bodies[k]!.cy; data[o + 2] = c.r;
      data[o + 3] = c.q; data[o + 4] = c.axis;
      data[o + 5] = clamp(c.tx - c.x, 14); data[o + 6] = clamp(c.ty - c.y, 14);
    });
  }

  const at = (k: number, T: number, out: number[]) => {
    const f = Math.max(0, Math.min(steps - 1, T / H)), i = Math.min(steps - 2, Math.floor(f)), t = f - i;
    for (let j = 0; j < FIELDS; j++) {
      const a = data[(i * n + k) * FIELDS + j]!, b = data[((i + 1) * n + k) * FIELDS + j]!;
      out[j] = j === 4 ? a : a + (b - a) * t;
    }
    return out;
  };
  return { dep, done, contacts, start, pageTop, at };
}
