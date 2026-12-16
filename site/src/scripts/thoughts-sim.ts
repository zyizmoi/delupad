// "Will it keep up?": the four thoughts as soft bodies, the page that hits them and the page
// that swallows them.
//
// A small solver of our own, no DOM and no clock: position, speed, spin, mass, restitution,
// friction and a few contact passes at a fixed step. The whole flight is worked out once,
// when the scene starts, and played back by time, so it is the same on every run and at every
// frame rate. Distances are drawing units, times seconds from the page's first touch (T = 0).
//
// Each thought is an ellipse (its drawn outline). The page is a heavy floor that comes up at
// full speed, loses some of it to every thought it strikes and stops at its place; the
// section's edges are walls. Nothing slows a thought much. As its words leave it gets smaller
// and lighter; once empty it is drawn down into the page and swallowed.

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
  /** The page's speed on its way up, kept until it meets the thoughts. */
  speed: number;
}
/** A first touch of two things: `a` is a thought, `b` a thought, the page (-1) or an edge (-2). */
export interface Contact { t: number; a: number; b: number; speed: number }
/** What one thought did: how far from where it stood (units), turn (deg), squash (a part), its
 * speed at 100, 200, 300 and 400 ms and when it was swallowed, the slowest it ever was after its
 * first hit, its hits with other thoughts and the swings of its outline. */
export interface Travel {
  up: number; left: number; right: number; spin: number; squash: number; ceiling: boolean;
  speeds: number[]; slowest: number; hits: number; swings: number; gone: number;
}
export interface Sim {
  travel: Travel[];
  /** The page's speed when it first touches a thought. */
  impact: number;
  /** How far under its first place the page still is at 0.1 to 0.5 s. */
  rest: number[];
  /** When each thought's first word leaves, and when its line is complete. */
  dep: number[]; done: number[];
  contacts: Contact[];
  /** When the page first touches is 0; it starts this long before. `end`: the last thought is gone. */
  start: number; end: number;
  pageTop(T: number): number;
  /** Writes one thought's state at time T into `out`: dx, dy, turn (deg), squash, squash axis (deg),
   * dots dx, dots dy, size (1 full, 0 swallowed). */
  at(k: number, T: number, out: number[]): number[];
}

/** Words of one thought leave this far apart and fly this long. */
export const WORD_GAP = 0.045, FLIGHT = 0.34;
/** From the page's first touch, this long in which nothing is absorbed: the hit is all there is. */
export const PAUSE = 0.4;
/** How much of its size a thought has lost when its last word has left. */
export const SHRINK = 0.25;
const NEXT = 0.22; // a thought starts to empty at least this long after the one under it
const LEAD = 0.05; // the page jumps this long before a line's last word lands
const GROW = 0.12; // a line's jump
const H = 1 / 240; // the step
const END = 2.2;
const BOUNCE = 0.78, FRICTION = 0.12, DRAG = 0.1, PASSES = 7;
const PAGE_MASS = 5; // the page weighs as much as this many thoughts
const BRAKE = 40; // the page starts to stop this close to its place
const TURN = 190; // the spin a first hit gives, deg/s; sideways it is one width a second
const DRAW = 3200; // how hard the page draws an empty thought down, units a second squared
const FIELDS = 8;
const DIRS = Array.from({ length: 48 }, (_, i) => { const a = (i / 48) * Math.PI * 2; return [Math.cos(a), Math.sin(a)] as const; });

/** back.out(1.2): the page's small spring when a line lands. */
export const back = (x: number) => (x <= 0 ? 0 : x >= 1 ? 1 : 1 + 2.2 * (x - 1) ** 3 + 1.2 * (x - 1) ** 2);
const clamp = (x: number, m: number) => (x < -m ? -m : x > m ? m : x);
const c01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);

interface State {
  x: number; y: number; vx: number; vy: number; r: number; vr: number;
  q: number; vq: number; axis: number; tx: number; ty: number; tvx: number; tvy: number;
  m: number; size: number; hit: number; dead: number;
}

export function simulate(set: SimSetup): Sim {
  const { bodies, hidden, low, lift, minX, maxX, minY, vmax, speed: rise } = set;
  const n = bodies.length;
  const b0 = Math.max(...bodies.map((b) => b.cy + b.b));
  const start = -(hidden - b0) / rise;
  const dep = bodies.map((_, k) => PAUSE + k * NEXT);
  const empty = bodies.map((b, k) => dep[k]! + b.words * WORD_GAP);
  const done = bodies.map((_, k) => empty[k]! - WORD_GAP + FLIGHT);
  const swallowed: number[] = [];
  const steps = Math.ceil(END / H) + 1;
  const base = new Float32Array(steps); // the page's place before the lines' jumps and its gives
  const lifts = (T: number) => done.reduce((y, d) => y + lift * back((T - d + LEAD) / GROW), 0);
  /** The page's edge gives a little under each thing it swallows, and comes back. */
  const gives = (T: number) => swallowed.reduce((y, t) => (T > t ? y + 9 * Math.exp(-(T - t) / 0.08) * Math.sin(((T - t) * Math.PI) / 0.09) : y), 0);
  const pageTop = (T: number) => {
    if (T < 0) return b0 + (hidden - b0) * Math.min(1, T / start);
    const f = Math.min(steps - 1, T / H), i = Math.min(steps - 2, Math.floor(f));
    return base[i]! + (base[i + 1]! - base[i]!) * (f - i) - lifts(T) + gives(T);
  };
  let py = b0, pv = -rise, impact = 0;
  const travel: Travel[] = bodies.map(() => ({ up: 0, left: 0, right: 0, spin: 0, squash: 0, ceiling: false, speeds: [], slowest: Infinity, hits: 0, swings: 0, gone: 0 }));
  const s: State[] = bodies.map((b) => (
    { x: b.cx, y: b.cy, vx: 0, vy: 0, r: 0, vr: 0, q: 0, vq: 0, axis: 90, tx: b.cx, ty: b.cy, tvx: 0, tvy: 0, m: (b.a * b.b) / 1000, size: 1, hit: Infinity, dead: Infinity }
  ));
  const contacts: Contact[] = [];
  let touching = new Set<string>();
  const mass = (s.reduce((t, c) => t + c.m, 0) / n) * PAGE_MASS;
  const data = new Float32Array(steps * n * FIELDS);
  const mOf = (k: number) => s[k]!.m * Math.max(0.15, s[k]!.size ** 2);

  const timeThought = (k: number, T: number) => {
    const c = s[k]!;
    if (c.hit !== Infinity) return;
    c.hit = T;
    // Knocked off its place: one to the right, the next to the left, and turning.
    const dir = k % 2 ? -1 : 1;
    c.vx += dir * bodies[k]!.a * 2;
    c.vr += dir * TURN;
  };
  /** A blow flattens the outline along it; it then wobbles until it dies out. */
  const dent = (c: State, speed: number, nx: number, ny: number) => {
    const push = Math.min(7.5, speed / 70);
    if (push < 1 || push * 0.6 < Math.abs(c.vq) * 0.5) return;
    // The same way the outline already swings: a blow adds to it.
    c.vq = push + Math.max(0, c.vq) * 0.3;
    c.axis = (Math.atan2(ny, nx) * 180) / Math.PI;
  };
  /** The point of thought `k`'s outline furthest along (nx, ny), from its centre, as it is turned. */
  const reach = (k: number, nx: number, ny: number) => {
    const t = (s[k]!.r * Math.PI) / 180, c = Math.cos(t), sn = Math.sin(t);
    const lx = nx * c + ny * sn, ly = -nx * sn + ny * c; // the direction as the thought sees it
    const a = bodies[k]!.a * s[k]!.size, b = bodies[k]!.b * s[k]!.size;
    const d = Math.hypot(a * lx, b * ly) || 1;
    const px = (a * a * lx) / d, py = (b * b * ly) / d;
    return { d, x: px * c - py * sn, y: px * sn + py * c };
  };
  const support = (k: number, nx: number, ny: number) => reach(k, nx, ny).d;

  for (let step = 0; step < steps; step++) {
    const T = step * H;
    py += pv * H;
    // It never crawls: it keeps most of its speed until it brakes, is there well within the
    // pause, and rests.
    if (py - low < BRAKE) pv += (-1500 * (py - low) - 62 * pv) * H;
    else pv = Math.min(pv, -0.75 * rise);
    base[step] = py;
    const jumps = lifts(T), vj = -(jumps - lifts(T - H)) / H;
    const top = py - jumps + gives(T);
    const alive = s.map((c) => c.dead === Infinity);
    const now = new Set<string>();
    const touch = (a: number, b: number, speed: number) => {
      const key = a + ":" + b;
      now.add(key);
      if (!touching.has(key) && speed > 40) {
        contacts.push({ t: Math.round(T * 1000) / 1000, a, b, speed: Math.round(speed) });
        if (b >= 0) { travel[a]!.hits++; travel[b]!.hits++; }
      }
    };
    s.forEach((c, k) => {
      if (!alive[k]) return;
      // Smaller and lighter with every word that has left.
      let size = 1 - SHRINK * c01((T - dep[k]! + WORD_GAP) / (bodies[k]!.words * WORD_GAP));
      if (T > empty[k]!) {
        c.vy += DRAW * H;
        // What is left goes into the page: less of it shows the deeper it is.
        size *= c01((top + bodies[k]!.b * size * 0.9 - c.y) / (bodies[k]!.b * size * 1.5));
        if (size < 0.1) { c.dead = T; swallowed.push(T); travel[k]!.gone = T; size = 0; }
      }
      c.size = size;
      const slow = Math.exp(-DRAG * H);
      c.vx *= slow; c.vy *= slow;
      c.x += c.vx * H; c.y += c.vy * H;
      // It turns when hit off centre and swings back slowly, so its words stay readable.
      c.vr += (-28 * c.r - 2.5 * c.vr) * H; c.r += c.vr * H;
      if (Math.abs(c.r) > 13) { c.r = clamp(c.r, 13); c.vr *= -0.5; }
      const was = c.vq;
      c.vq += (-900 * c.q - 13 * c.vq) * H; c.q = clamp(c.q + c.vq * H, 0.2);
      if (c.hit !== Infinity && was * c.vq < 0 && Math.abs(c.q) > 0.025) travel[k]!.swings++;
    });
    for (let pass = 0; pass < PASSES; pass++) {
      for (let a = 0; a < n; a++) {
        for (let b = a + 1; b < n; b++) {
          if (s[a]!.dead !== Infinity || s[b]!.dead !== Infinity) continue;
          const A = s[a]!, B = s[b]!;
          const dx = B.x - A.x, dy = B.y - A.y;
          let sep = -Infinity, nx = 0, ny = -1;
          for (const [ux, uy] of DIRS) {
            const d = dx * ux + dy * uy - support(a, ux, uy) - support(b, ux, uy);
            if (d > sep) { sep = d; nx = ux; ny = uy; }
          }
          if (sep > 0) continue;
          const ma = mOf(a), mb = mOf(b);
          const inv = 1 / ma + 1 / mb;
          const push = -sep / inv;
          A.x -= (nx * push) / ma; A.y -= (ny * push) / ma;
          B.x += (nx * push) / mb; B.y += (ny * push) / mb;
          const vn = (B.vx - A.vx) * nx + (B.vy - A.vy) * ny;
          touch(a, b, Math.max(0, -vn));
          if (vn >= 0) continue;
          const j = (-(1 + BOUNCE) * vn) / inv;
          const jt = clamp(-((B.vx - A.vx) * -ny + (B.vy - A.vy) * nx) / inv, FRICTION * j);
          const ix = nx * j - ny * jt, iy = ny * j + nx * jt;
          A.vx -= ix / ma; A.vy -= iy / ma;
          B.vx += ix / mb; B.vy += iy / mb;
          // Spin from where on the outline the blow lands.
          const ra = reach(a, nx, ny), rb = reach(b, -nx, -ny);
          const ia = (ma * (bodies[a]!.a ** 2 + bodies[a]!.b ** 2)) / 4, ib = (mb * (bodies[b]!.a ** 2 + bodies[b]!.b ** 2)) / 4;
          A.vr += ((ra.x * -iy - ra.y * -ix) / ia) * 57.3 * 0.9;
          B.vr += ((rb.x * iy - rb.y * ix) / ib) * 57.3 * 0.9;
          dent(A, -vn, nx, ny); dent(B, -vn, nx, ny);
          if (-vn > 40) { timeThought(a, T); timeThought(b, T); }
        }
      }
      s.forEach((c, k) => {
        if (c.dead !== Infinity) return;
        const a = support(k, 1, 0), b = support(k, 0, 1); // half the width and height, as turned
        if (c.x - a < minX) { touch(k, -2, -c.vx); c.x = minX + a; if (c.vx < 0) { dent(c, -c.vx, 1, 0); c.vx *= -BOUNCE; } }
        if (c.x + a > maxX) { touch(k, -2, c.vx); c.x = maxX - a; if (c.vx > 0) { dent(c, c.vx, 1, 0); c.vx *= -BOUNCE; } }
        if (c.y - b < minY) { travel[k]!.ceiling = true; touch(k, -2, -c.vy); c.y = minY + b; if (c.vy < 0) { dent(c, -c.vy, 0, 1); c.vy *= -BOUNCE; } }
        // The page last: nothing goes through it, until it is empty and goes in.
        const pen = c.y + b - top;
        if (pen > 0 && T <= empty[k]!) {
          c.y -= pen;
          const speed = c.vy - (pv + vj);
          if (speed > 0) {
            touch(k, -1, speed);
            if (!impact) impact = -pv;
            // The thought is thrown ahead of the page, and the page gives up what it gave.
            const m = mOf(k), j = ((1 + BOUNCE) * speed) / (1 / m + 1 / mass);
            c.vy -= j / m;
            if (py - low >= BRAKE) pv = Math.min(0, pv + j / mass);
            dent(c, speed, 0, 1);
            timeThought(k, T);
          }
        }
      });
    }
    touching = now;
    // A thought never reached is timed all the same.
    for (let k = 0; k < n; k++) if (s[k]!.hit === Infinity && T > PAUSE - 0.05) timeThought(k, T);
    s.forEach((c, k) => {
      let v = Math.hypot(c.vx, c.vy);
      if (v > vmax && T <= empty[k]!) { c.vx *= vmax / v; c.vy *= vmax / v; v = vmax; }
      if (c.dead === Infinity) {
        const t = travel[k]!, dx = c.x - bodies[k]!.cx;
        t.up = Math.max(t.up, bodies[k]!.cy - c.y); t.left = Math.max(t.left, -dx); t.right = Math.max(t.right, dx);
        t.spin = Math.max(t.spin, Math.abs(c.r)); t.squash = Math.max(t.squash, c.q);
        if (T > c.hit + 0.02) t.slowest = Math.min(t.slowest, v);
        if ([0.1, 0.2, 0.3, 0.4].some((x) => step === Math.round(x / H))) t.speeds.push(Math.round(v));
      } else if (c.dead === T) travel[k]!.speeds.push(Math.round(v));
      // The dots follow on a spring of their own.
      c.tvx += (420 * (c.x - c.tx) - 18 * c.tvx) * H; c.tvy += (420 * (c.y - c.ty) - 18 * c.tvy) * H;
      c.tx += c.tvx * H; c.ty += c.tvy * H;
      const o = (step * n + k) * FIELDS;
      data[o] = c.x - bodies[k]!.cx; data[o + 1] = c.y - bodies[k]!.cy; data[o + 2] = c.r;
      data[o + 3] = c.q; data[o + 4] = c.axis;
      data[o + 5] = clamp(c.tx - c.x, 14); data[o + 6] = clamp(c.ty - c.y, 14);
      data[o + 7] = c.size;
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
  const rest = [0.1, 0.2, 0.3, 0.4, 0.5].map((t) => Math.round(pageTop(t) - low));
  const end = Math.max(...s.map((c) => (c.dead === Infinity ? END : c.dead)));
  return { dep, done, contacts, start, end, pageTop, at, travel, impact, rest };
}
