// "Will it keep up?": the four thoughts as soft bodies, the page that hits them and the page
// that swallows them.
//
// A small solver of our own, no DOM and no clock: position, speed, spin, mass, restitution,
// friction and a few contact passes at a fixed step. The whole flight is worked out once,
// when the scene starts, and played back by time, so it is the same on every run and at every
// frame rate. Distances are drawing units, times seconds from the page's first touch (T = 0).
//
// Each thought is an ellipse (its drawn outline). The page's way is fixed: it bursts in at one
// speed, which nothing takes from it, shoots over its place and snaps back. At its first touch
// everything holds for two frames with the lowest thought squeezed flat (the hit stop); then
// the thoughts are thrown, lose speed fast (half of it about every 100 ms) and drift and bounce
// on what is left. As its words leave a thought gets smaller and lighter; once empty it is
// drawn down into the page and swallowed.

/** A thought at rest: centre, half width, half height and how many words it holds. */
export interface SimBody { cx: number; cy: number; a: number; b: number; words: number }
export interface SimSetup {
  bodies: SimBody[];
  /** The page: hidden below, then low (first arrival), then up by `lift` as each line lands. */
  hidden: number; low: number; lift: number;
  /** Walls (left, right) and ceiling the outlines bounce off. */
  minX: number; maxX: number; minY: number;
  /** The page's speed on its way up. */
  speed: number;
  /** The speed the page throws a thought at, and how far it shoots over its place. */
  launch: number; over: number;
  /** How hard the hit is (see HITS). */
  hit: 1 | 2;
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
  /** The drawing's jolt at time T, in CSS pixels (negative is up). */
  jolt(T: number): number;
  /** The page's stretch along its way at time T (1 at rest). */
  stretch(T: number): number;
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
   * dots dx, dots dy, size (1 full, 0 swallowed), drawn out along its way (a part), that way (deg). */
  at(k: number, T: number, out: number[]): number[];
}

/** Words of one thought leave this far apart and fly this long. */
export const WORD_GAP = 0.045, FLIGHT = 0.34;
/** From the page's first touch, this long in which nothing is absorbed: the hit is all there is. */
export const PAUSE = 0.4;
/** How much of its size a thought has lost when its last word has left. */
export const SHRINK = 0.25;
const NEXT = 0.24; // a thought starts to empty at least this long after the one under it
const LEAD = 0.05; // the page jumps this long before a line's last word lands
const GROW = 0.12; // a line's jump
const H = 1 / 480; // the step: small, so nothing passes through anything
const KEEP = 2; // every second step is kept
const END = 2.2;
const BOUNCE = 0.75, FRICTION = 0.12, PASSES = 3;
/** Above DRIFT a thought loses speed fast (ln 2 / DRAG is the half-life); below it, hardly any. */
const DRAG = 7, DRIFT = 170;
/** The hit stop: two frames. */
export const HOLD = 0.035;
/** The two strengths: speed (a factor), the deepest squeeze, the drawing's jolt (px), the turn. */
const HITS = { 1: { fast: 1, squeeze: 0.42, jolt: 6, spin: 27 }, 2: { fast: 1.5, squeeze: 0.5, jolt: 10, spin: 30 } } as const;
const DRAW = 3200; // how hard the page draws an empty thought down, units a second squared
const FIELDS = 10;
const DIRS = Array.from({ length: 36 }, (_, i) => { const a = (i / 36) * Math.PI * 2; return [Math.cos(a), Math.sin(a)] as const; });

/** back.out(1.2): the page's small spring when a line lands. */
export const back = (x: number) => (x <= 0 ? 0 : x >= 1 ? 1 : 1 + 2.2 * (x - 1) ** 3 + 1.2 * (x - 1) ** 2);
const clamp = (x: number, m: number) => (x < -m ? -m : x > m ? m : x);
const c01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);
const sm = (x: number) => { const t = c01(x); return t * t * (3 - 2 * t); };

interface State {
  x: number; y: number; vx: number; vy: number; r: number; vr: number;
  q: number; vq: number; axis: number; s: number; way: number; tx: number; ty: number; tvx: number; tvy: number;
  m: number; size: number; hit: number; dead: number;
}

export function simulate(set: SimSetup): Sim {
  const { bodies, hidden, low, lift, minX, maxX, minY, over } = set;
  const hard = HITS[set.hit];
  const rise = set.speed * hard.fast, launch = set.launch * hard.fast;
  const n = bodies.length;
  const b0 = Math.max(...bodies.map((b) => b.cy + b.b));
  const start = -(hidden - b0) / rise;
  const dep = bodies.map((_, k) => PAUSE + k * NEXT);
  const empty = bodies.map((b, k) => dep[k]! + b.words * WORD_GAP);
  const done = bodies.map((_, k) => empty[k]! - WORD_GAP + FLIGHT);
  const swallowed: number[] = [];
  const steps = Math.ceil(END / H) + 1;
  const rows = Math.floor((steps - 1) / KEEP) + 1;
  const lifts = (T: number) => done.reduce((y, d) => y + lift * back((T - d + LEAD) / GROW), 0);
  /** The page's edge gives a little under each thing it swallows, and comes back. */
  const gives = (T: number) => swallowed.reduce((y, t) => (T > t ? y + 9 * Math.exp(-(T - t) / 0.08) * Math.sin(((T - t) * Math.PI) / 0.09) : y), 0);
  const arrive = (b0 - low) / rise; // from the release to its place
  /** The page's own way: straight up, over its place, and back. */
  const way = (T: number) => {
    if (T <= 0) return b0 + (hidden - b0) * Math.min(1, T / start);
    const t = T - HOLD;
    if (t <= 0) return b0;
    if (t < arrive) return b0 - rise * t;
    const u = t - arrive;
    if (u < 0.025) return low - over * Math.sin((u / 0.025) * (Math.PI / 2));
    return u < 0.1 ? low - over * (0.5 + 0.5 * Math.cos(((u - 0.025) / 0.075) * Math.PI)) : low;
  };
  const pageTop = (T: number) => (T < 0 ? way(T) : way(T) - lifts(T) + gives(T));
  /** Drawn out while it flies, flattened for a moment as it lands. */
  const stretch = (T: number) => {
    const u = T - HOLD - arrive;
    if (u < 0) return T > start ? 1.07 : 1;
    if (u < 0.03) return 1.07 - 0.12 * sm(u / 0.03);
    return 0.95 + 0.05 * sm((u - 0.03) / 0.07);
  };
  const jolt = (T: number) => (T < 0 || T >= 0.16 ? 0 : -hard.jolt * (1 - T / 0.16) ** 2 * Math.cos((T * Math.PI * 2) / 0.11));
  const travel: Travel[] = bodies.map(() => ({ up: 0, left: 0, right: 0, spin: 0, squash: 0, ceiling: false, speeds: [], slowest: Infinity, hits: 0, swings: 0, gone: 0 }));
  const s: State[] = bodies.map((b) => (
    { x: b.cx, y: b.cy, vx: 0, vy: 0, r: 0, vr: 0, q: 0, vq: 0, axis: 90, s: 0, way: 90, tx: b.cx, ty: b.cy, tvx: 0, tvy: 0, m: (b.a * b.b) / 1000, size: 1, hit: Infinity, dead: Infinity }
  ));
  const contacts: Contact[] = [];
  let touching = new Set<string>();
  const data = new Float32Array(rows * n * FIELDS);
  const mOf = (k: number) => s[k]!.m * Math.max(0.15, s[k]!.size ** 2);

  /** The first blow a thought takes knocks it off its way (one right, the next left) and turns it. */
  const strike = (k: number, T: number) => {
    const c = s[k]!;
    if (c.hit !== Infinity) return;
    c.hit = T;
    const dir = k % 2 ? -1 : 1;
    c.vx += dir * bodies[k]!.a * 7 * hard.fast;
    c.vr += dir * hard.spin * 17;
  };
  /** A hard blow squeezes the outline flat along it at once; it then wobbles until it dies out. */
  const dent = (c: State, speed: number, nx: number, ny: number) => {
    const q = hard.squeeze * c01((speed - 150) / 900);
    if (q < 0.06 || q < Math.abs(c.q)) return;
    c.q = q; c.vq = 0; c.s = 0;
    c.axis = (Math.atan2(ny, nx) * 180) / Math.PI;
  };
  /** Thought `k`'s outline exactly as it is drawn now (turned, squeezed, drawn out): the matrix
   * that takes the unit circle onto it. */
  const shape = (k: number, out: Float64Array) => {
    const o = s[k]!, a = bodies[k]!.a * o.size, b = bodies[k]!.b * o.size;
    const ax = (o.axis * Math.PI) / 180, wx = (o.way * Math.PI) / 180;
    const c1 = Math.cos(ax), n1 = Math.sin(ax), c2 = Math.cos(wx), n2 = Math.sin(wx);
    const q1 = -o.q, q2 = o.q * 0.7, s1 = o.s, s2 = -o.s * 0.55;
    const m00 = 1 + q1 * c1 * c1 + q2 * n1 * n1 + s1 * c2 * c2 + s2 * n2 * n2;
    const m01 = (q1 - q2) * c1 * n1 + (s1 - s2) * c2 * n2;
    const m11 = 1 + q1 * n1 * n1 + q2 * c1 * c1 + s1 * n2 * n2 + s2 * c2 * c2;
    const t = (o.r * Math.PI) / 180, c = Math.cos(t), sn = Math.sin(t);
    const t00 = (m00 * c + m01 * sn) * a, t01 = (-m00 * sn + m01 * c) * b, t10 = (m01 * c + m11 * sn) * a, t11 = (-m01 * sn + m11 * c) * b;
    out[0] = t00 * t00 + t01 * t01; out[1] = t00 * t10 + t01 * t11; out[2] = t10 * t10 + t11 * t11;
  };
  const shapes = bodies.map(() => new Float64Array(3));
  /** How far thought `k` reaches along (nx, ny). */
  const support = (k: number, nx: number, ny: number) => {
    const m = shapes[k]!;
    return Math.sqrt(m[0]! * nx * nx + 2 * m[1]! * nx * ny + m[2]! * ny * ny);
  };
  /** The point of its outline that reaches furthest that way, from its centre. */
  const reach = (k: number, nx: number, ny: number) => {
    const m = shapes[k]!, d = support(k, nx, ny) || 1;
    return { d, x: (m[0]! * nx + m[1]! * ny) / d, y: (m[1]! * nx + m[2]! * ny) / d };
  };

  const note = (step: number) => {
    const T = step * H;
    s.forEach((c, k) => {
      const v = Math.hypot(c.vx, c.vy);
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
      if (step % KEEP) return;
      const o = ((step / KEEP) * n + k) * FIELDS;
      data[o] = c.x - bodies[k]!.cx; data[o + 1] = c.y - bodies[k]!.cy; data[o + 2] = c.r;
      data[o + 3] = c.q; data[o + 4] = c.axis;
      data[o + 5] = clamp(c.tx - c.x, 14); data[o + 6] = clamp(c.ty - c.y, 14);
      data[o + 7] = c.size; data[o + 8] = c.s; data[o + 9] = c.way;
    });
  };
  // The first touch: the lowest thought squeezed flat on the page.
  const low0 = bodies.findIndex((b) => b.cy + b.b === b0);
  contacts.push({ t: 0, a: low0, b: -1, speed: Math.round(rise) });
  const impact = rise;

  for (let step = 0; step < steps; step++) {
    const T = step * H;
    if (T < HOLD) {
      // The hit stop: nothing moves.
      const c = s[low0]!;
      c.q = hard.squeeze; c.axis = 90; c.y = bodies[low0]!.cy + bodies[low0]!.b * hard.squeeze * 0.8;
      note(step);
      continue;
    }
    if (step === Math.ceil(HOLD / H)) { s[low0]!.y = bodies[low0]!.cy; strike(low0, T); s[low0]!.vy = -launch; }
    const jumps = lifts(T), pv = (pageTop(T) - pageTop(T - H)) / H;
    const top = way(T) - jumps + gives(T);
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
      const sinking = T > empty[k]!;
      if (sinking) {
        c.vy += DRAW * H;
        // What is left goes into the page: less of it shows the deeper it is.
        size *= c01((top + bodies[k]!.b * size * 0.9 - c.y) / (bodies[k]!.b * size * 1.5));
        if (size < 0.1) { c.dead = T; swallowed.push(T); travel[k]!.gone = T; size = 0; }
      }
      c.size = size;
      let v = Math.hypot(c.vx, c.vy);
      if (v > DRIFT && !sinking) {
        const to = DRIFT + (v - DRIFT) * Math.exp(-DRAG * H);
        c.vx *= to / v; c.vy *= to / v; v = to;
      }
      c.x += c.vx * H; c.y += c.vy * H;
      // It turns when hit and swings back, so its words read again before they leave.
      c.vr += (-110 * c.r - 9 * c.vr) * H; c.r += c.vr * H;
      if (Math.abs(c.r) > hard.spin) { c.r = clamp(c.r, hard.spin); c.vr *= -0.4; }
      const was = c.vq;
      c.vq += (-1500 * c.q - 13 * c.vq) * H; c.q += c.vq * H;
      if (c.hit !== Infinity && was * c.vq < 0 && Math.abs(c.q) > 0.03) travel[k]!.swings++;
      // Drawn out along its way while fast, unless a blow has it squeezed.
      const long = 0.28 * c01((v - 350) / 1300) * c01(1 - Math.abs(c.q) / 0.2);
      c.s += (long - c.s) * Math.min(1, 90 * H);
      if (v > 200) c.way = (Math.atan2(c.vy, c.vx) * 180) / Math.PI;
    });
    for (let k = 0; k < n; k++) shape(k, shapes[k]!);
    for (let pass = 0; pass < PASSES; pass++) {
      for (let a = 0; a < n; a++) {
        for (let b = a + 1; b < n; b++) {
          if (s[a]!.dead !== Infinity || s[b]!.dead !== Infinity) continue;
          const A = s[a]!, B = s[b]!;
          const dx = B.x - A.x, dy = B.y - A.y;
          const far = (Math.max(bodies[a]!.a, bodies[a]!.b) * A.size + Math.max(bodies[b]!.a, bodies[b]!.b) * B.size) * 1.4;
          if (dx * dx + dy * dy > far * far) continue;
          let sep = -Infinity, nx = 0, ny = -1;
          for (const [ux, uy] of DIRS) {
            const d = dx * ux + dy * uy - support(a, ux, uy) - support(b, ux, uy);
            if (d > sep) { sep = d; nx = ux; ny = uy; if (d > 0) break; }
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
          if (-vn > 40) { strike(a, T); strike(b, T); }
        }
      }
      s.forEach((c, k) => {
        if (c.dead !== Infinity) return;
        if (pass === 0) shape(k, shapes[k]!); // a blow may have squeezed it
        const a = support(k, 1, 0), b = support(k, 0, 1); // half its width and height as drawn
        if (c.x - a < minX) { touch(k, -2, -c.vx); c.x = minX + a; if (c.vx < 0) { dent(c, -c.vx, 1, 0); c.vx *= -BOUNCE; } }
        if (c.x + a > maxX) { touch(k, -2, c.vx); c.x = maxX - a; if (c.vx > 0) { dent(c, c.vx, 1, 0); c.vx *= -BOUNCE; } }
        if (c.y - b < minY) { travel[k]!.ceiling = true; touch(k, -2, -c.vy); c.y = minY + b; if (c.vy < 0) { dent(c, -c.vy, 0, 1); c.vy *= -BOUNCE; } }
        // The page last: nothing goes through it, until it is empty and goes in. Its way is
        // fixed, so nothing it meets slows it.
        const pen = c.y + b - top;
        if (pen > 0 && T <= empty[k]!) {
          c.y -= pen;
          const speed = c.vy - pv;
          if (speed > 0) {
            touch(k, -1, speed);
            // Struck by the page on its way in: thrown. Falling back onto it: a bounce.
            const thrown = pv < -rise * 0.5;
            c.vy = thrown ? Math.min(c.vy, -launch) : pv - speed * BOUNCE;
            dent(c, speed, 0, 1);
            strike(k, T);
          }
        }
      });
    }
    touching = now;
    // A thought never reached is timed all the same.
    for (let k = 0; k < n; k++) if (s[k]!.hit === Infinity && T > PAUSE - 0.05) strike(k, T);
    note(step);
  }

  const at = (k: number, T: number, out: number[]) => {
    // Before the touch every thought is as it was drawn.
    if (T < 0) { out[0] = out[1] = out[2] = out[3] = out[5] = out[6] = out[8] = 0; out[4] = out[9] = 90; out[7] = 1; return out; }
    const f = Math.max(0, Math.min(rows - 1, T / (H * KEEP))), i = Math.min(rows - 2, Math.floor(f)), t = f - i;
    for (let j = 0; j < FIELDS; j++) {
      const a = data[(i * n + k) * FIELDS + j]!, b = data[((i + 1) * n + k) * FIELDS + j]!;
      out[j] = j === 4 || j === 9 ? a : a + (b - a) * t;
    }
    return out;
  };
  const rest = [0.1, 0.2, 0.3, 0.4, 0.5].map((t) => Math.round(pageTop(t) - low));
  const end = Math.max(...s.map((c) => (c.dead === Infinity ? END : c.dead)));
  return { dep, done, contacts, start, end, pageTop, at, travel, impact, rest, jolt, stretch };
}
