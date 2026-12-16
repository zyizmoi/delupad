// The thought scene's physics, without a browser (scripts/thoughts-sim.ts is pure).
import { beforeAll, describe, expect, test } from "bun:test";
import { FLIGHT, PAUSE, simulate, WORD_GAP, type Sim } from "../../src/scripts/thoughts-sim";
import { scenes, type Scene } from "../scene-setup";

const html = await Bun.file(`${process.env.CHECK_DIST ?? "../target/site-check"}/index.html`).text();
const all = scenes(html);

test("the page draws three scenes", () => expect(all.map((s) => s.name)).toEqual(["wide", "phone", "small"]));

describe.each(all.map((s) => [s.name, s] as const))("%s", (_, s: Scene) => {
  let sim: Sim;
  beforeAll(() => { sim = simulate(s.setup); });
  const n = s.setup.bodies.length;
  /** Every thought's state at every frame of one frame rate. */
  const run = (hz: number, of: Sim) => Array.from({ length: Math.round(2.2 * hz) }, (_, i) => Array.from({ length: n }, (_, k) => [...of.at(k, i / hz, [])]));

  test("the page hits the lowest thought first, at its own speed, and reaches the others", () => {
    expect(sim.contacts[0]).toEqual({ t: 0, a: 0, b: -1, speed: s.setup.speed });
    expect(sim.impact).toBe(s.setup.speed);
    expect(sim.contacts.length).toBeGreaterThan(10);
    for (const c of sim.contacts) expect(c.speed).toBeGreaterThan(40);
  });

  test("thrown fast, then slow", () => {
    for (const t of sim.travel) {
      expect(Math.max(...t.speeds)).toBeGreaterThan(t.speeds.at(-1)! * 0.99);
      expect(t.speeds[3]!).toBeLessThan(600);
    }
  });

  test("nothing is absorbed for 0.4 s; then the lowest first, and all of them", () => {
    expect(PAUSE).toBe(0.4);
    expect(sim.dep[0]).toBe(PAUSE);
    for (let k = 1; k < n; k++) expect(sim.dep[k]!).toBeGreaterThan(sim.dep[k - 1]!);
    for (let k = 0; k < n; k++) {
      for (let T = 0; T < PAUSE - WORD_GAP; T += 1 / 120) expect(sim.at(k, T, [])[7]).toBe(1);
      expect(sim.travel[k]!.gone).toBeGreaterThan(sim.dep[k]!);
      expect(sim.travel[k]!.gone).toBeLessThan(sim.end + 0.01);
      expect(sim.done[k]!).toBeCloseTo(sim.dep[k]! + (s.setup.bodies[k]!.words - 1) * WORD_GAP + FLIGHT, 5);
    }
    expect(sim.end).toBeLessThan(2.2);
  });

  test("no thought leaves the walls or the ceiling", () => {
    for (let i = 0; i < 2.2 * 120; i++) {
      for (let k = 0; k < n; k++) {
        const b = s.setup.bodies[k]!, [dx, dy, , , , , , size] = sim.at(k, i / 120, []);
        if (size! < 0.1) continue;
        // Half the drawn size, less the squeeze and turn that can draw an edge in (30 %).
        const hw = b.a * size! * 0.7, hh = b.b * size! * 0.7;
        expect(b.cx + dx! - hw).toBeGreaterThanOrEqual(s.setup.minX - 1);
        expect(b.cx + dx! + hw).toBeLessThanOrEqual(s.setup.maxX + 1);
        expect(b.cy + dy! - hh).toBeGreaterThanOrEqual(s.setup.minY - 1);
      }
    }
  });

  test("the same at 30, 60 and 120 frames a second, and every time", () => {
    const at120 = run(120, sim);
    run(30, sim).forEach((frame, i) => expect(frame).toEqual(at120[i * 4]!));
    run(60, sim).forEach((frame, i) => expect(frame).toEqual(at120[i * 2]!));
    expect(run(60, simulate(s.setup))).toEqual(run(60, sim));
  });
});
