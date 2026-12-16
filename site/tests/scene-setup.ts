// The thought scene's solver input, read from the built page's own drawing data, as
// scripts/speed.ts reads it from the DOM. The browser check holds the two to the same
// contact list, so this copy cannot drift unnoticed.
import type { SimSetup } from "../src/scripts/thoughts-sim";

export interface Scene { name: string; setup: SimSetup; ymin: number; vbw: number; wide: boolean }

export function scenes(html: string): Scene[] {
  return [...html.matchAll(/<svg class="cloud-svg cloud-svg--(\w+)"([^>]*)>([\s\S]*?)(?=<svg class="cloud-svg |<\/div>)/g)].map(([, name, attrs, inner]) => {
    const at = (s: string, k: string) => Number(new RegExp(`\\s${k}="([-\\d.]+)"`).exec(s)?.[1]);
    const words = [...inner!.matchAll(/<text class="home-line"[^>]*>([^<]*)<\/text>/g)].map((m) => m[1]!.split(" ").length);
    const vbw = at(attrs!, "data-vbw"), ymin = at(attrs!, "data-ymin");
    const wide = vbw / 600 > 0.95;
    const bodies = [...inner!.matchAll(/<g class="thought-cloud"([^>]*)>/g)].map(([, a], k) => ({ cx: at(a!, "data-cx"), cy: at(a!, "data-cy"), a: at(a!, "data-hw"), b: at(a!, "data-hh"), words: words[k]! }));
    // `side` (the room beside a capped page on a tablet) is measured in the browser: 0 here.
    const setup: SimSetup = {
      bodies, hidden: at(attrs!, "data-hidden"), low: at(attrs!, "data-page-low"), lift: at(attrs!, "data-lift"),
      speed: at(attrs!, "data-speed"), launch: at(attrs!, "data-launch"), over: at(attrs!, "data-over"),
      minX: wide ? 20 : 24, maxX: wide ? 615 : vbw - 20, minY: ymin - (wide ? 0 : 2),
    };
    return { name: name!, setup, ymin, vbw, wide };
  });
}
