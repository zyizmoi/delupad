// Run inside the page (by browser/scene.mjs), one painted frame at a time.

/** Page-ink words shown off the page, night-ink words shown on it. */
export const blackWords = () => {
  const svg = [...document.querySelectorAll(".cloud-svg")].find((x) => x.clientWidth > 0);
  const slot = document.querySelector("[data-speed-slot]");
  if (!svg || !slot) return null;
  if (slot.classList.contains("is-done")) return { done: true };
  const shown = (el) => { const c = getComputedStyle(el); return c.visibility !== "hidden" && c.display !== "none" && !el.closest('[opacity="0"]'); };
  const sheet = svg.querySelector(".sheet-body"), sc = svg.getScreenCTM();
  const top = shown(sheet) ? sheet.getBoundingClientRect().top : 1e9;
  const clipY = (sel, add) => { const r = svg.querySelector(sel); return sc.f + (+r.getAttribute("y") + add) * sc.d; };
  const darkFrom = clipY(".clip-dark", 0), lightTo = clipY(".clip-light", 4400);
  const sheetRight = sheet.getBoundingClientRect().right;
  let dark = 0, light = 0, words = 0;
  for (const el of svg.querySelectorAll(".fly-word--dark")) if (shown(el)) { const r = el.getBoundingClientRect(); words++; const a = Math.max(r.top, darkFrom); if (r.bottom - a > 1.5 && a < top - 3) dark++; }
  for (const el of svg.querySelectorAll(".fly-word--light")) if (shown(el)) { const r = el.getBoundingClientRect(); if (r.left < sheetRight - 2 && Math.min(r.bottom, lightTo) > top + 3 && Math.min(r.bottom, lightTo) - r.top > 1.5) light++; }
  return { dark, light, words };
};

/** Words on words, thoughts through each other, the page or the screen, words too small. */
export const thoughts = () => {
      const sp = window.__sp && window.__sp();
      if (!sp || sp.T === null) return null;
      const svg = [...document.querySelectorAll(".cloud-svg")].find((x) => x.clientWidth > 0);
      if (document.querySelector("[data-speed-slot]").classList.contains("is-done")) return { done: true };
      const T = sp.T;
      const gs = [...svg.querySelectorAll(".thought-cloud")];
      const words = [...svg.querySelectorAll(".fly-word--light")].map((el, n) => ({ el, ...sp.words[n] })).filter((x) => x.el.getAttribute("visibility") !== "hidden" && x.el.getAttribute("opacity") !== "0").map((x) => { const r = x.el.getBoundingClientRect(); return { k: x.k, t: x.el.textContent, wait: T < x.dep, el: x.el, l: r.left + 1, r: r.right - 1, top: r.top + r.height * 0.24, bot: r.bottom - r.height * 0.2 }; }).filter((x) => x.r > x.l);
      // A word's own corners, tilted and squashed with it.
      const quad = (el) => { const bb = el.getBBox(), m = el.getScreenCTM(), px = 1 / Math.hypot(m.a, m.b); return [[bb.x + px, bb.y + bb.height * 0.24], [bb.x + bb.width - px, bb.y + bb.height * 0.24], [bb.x + bb.width - px, bb.y + bb.height * 0.8], [bb.x + px, bb.y + bb.height * 0.8]].map(([x, y]) => new DOMPoint(x, y).matrixTransform(m)); };
      for (const w of words) w.q = quad(w.el);
      const apart = (p, q) => [p, q].some((s) => s.some((a, i) => { const b = s[(i + 1) % 4], nx = b.y - a.y, ny = a.x - b.x; const pr = (v) => v.map((c) => c.x * nx + c.y * ny); const u = pr(p), v = pr(q); return Math.max(...u) <= Math.min(...v) || Math.max(...v) <= Math.min(...u); }));
      const wordsHit = (a, b) => !apart(a.q, b.q);
      const hit = (a, b) => a.l < b.r && b.l < a.r && a.top < b.bot && b.top < a.bot;
      let flyFly = 0, touch = 0, outside = 0, textCross = 0, flyCross = 0, ownCross = 0, minPx = 99;
      const who = [];
      const shapes = gs.map((g) => g.getAttribute("visibility") === "hidden" || g.getAttribute("opacity") === "0" ? null : g.querySelector(".cloud-shape"));
      if (T < 0) {
        const boxes = shapes.map((s) => s && s.getBoundingClientRect()).map((r, k) => r && r.width > 2 ? { k, l: r.left, r: r.right, top: r.top, bot: r.bottom } : null).filter(Boolean);
        // Outlines: a point of one inside the fill of another (bumpy shapes, so boxes would over-report).
        for (const a of boxes) for (const bb of boxes) if (a.k < bb.k && hit(a, bb)) { const A = shapes[a.k], B = shapes[bb.k], L = A.getTotalLength(), MA = A.getScreenCTM(), MB = B.getScreenCTM().inverse(); for (let j = 0; j < 160; j++) { const q = A.getPointAtLength(L * j / 160).matrixTransform(MA).matrixTransform(MB); if (B.isPointInFill(q)) { touch++; who.push("touch " + a.k + "-" + bb.k); break; } } }
      }
      for (const x of words) {
        if (!x.wait) continue;
        const sh = shapes[x.k];
        if (!sh || sh.getAttribute("visibility") === "hidden") continue;
        const inv = sh.getScreenCTM().inverse();
        // The word's own corners, tilted with it (an upright box round a tilted word is too big).
        const bb0 = x.el.getBBox(), m0 = x.el.getScreenCTM(), px1 = 1 / Math.hypot(m0.a, m0.b);
        const pts = [[bb0.x + px1, bb0.y + bb0.height * 0.24], [bb0.x + bb0.width - px1, bb0.y + bb0.height * 0.24], [bb0.x + px1, bb0.y + bb0.height * 0.8], [bb0.x + bb0.width - px1, bb0.y + bb0.height * 0.8]].map(([a, b]) => { const q = new DOMPoint(a, b).matrixTransform(m0); return [q.x, q.y]; });
        if (pts.some(([px, py]) => !sh.isPointInFill(new DOMPoint(px, py).matrixTransform(inv)))) { outside++; who.push("outside " + x.k + " " + x.t); if (!window.__o) window.__o = { T, box: [x.l, x.top, x.r, x.bot].map(Math.round), sh: (({x, y, width, height}) => [x, y, width, height].map(Math.round))(sh.getBoundingClientRect()), in: pts.map(([px, py]) => sh.isPointInFill(new DOMPoint(px, py).matrixTransform(inv))), d: sh.parentElement.getAttribute("transform") }; }
        minPx = Math.min(minPx, parseFloat(x.el.style.fontSize) * x.el.getScreenCTM().a);
      }
      for (let a = 0; a < words.length; a++) for (let bb = a + 1; bb < words.length; bb++) {
        const A = words[a], B = words[bb];
        if (!wordsHit(A, B)) continue;
        if (A.k === B.k) { if (A.wait !== B.wait && !(A.wait ? B : A).el.closest(".gone-light")) { ownCross++; who.push("own " + A.t + "|" + B.t); window.__own ??= { T, a: [A.t, A.wait, A.q.map((c) => [Math.round(c.x), Math.round(c.y)])], b: [B.t, B.wait, B.q.map((c) => [Math.round(c.x), Math.round(c.y)])], at: words.filter((x) => x.k === A.k).map((x) => [x.t, x.wait, Math.round(x.q[0].x), Math.round(x.q[0].y)]) }; } continue; }
        if (A.wait && B.wait) { textCross++; who.push("text " + A.t + "|" + B.t); } else if ((A.wait && !B.el.closest(".gone-light")) || (B.wait && !A.el.closest(".gone-light"))) { flyCross++; who.push("fly " + A.t + "|" + B.t); }
        else if (!A.wait && !B.wait) { flyFly++; who.push("flyfly " + A.t + "|" + B.t); }
      }
      
      // Outlines never pass through each other or the page; the small dots stay on the screen.
      let deep = 0, pageThru = 0, dots = 0;
      const sheetTop = svg.querySelector(".sheet-body").getBoundingClientRect().top;
      const unit = svg.getScreenCTM().a;
      for (let a = 0; a < 4; a++) {
        const A = shapes[a]; if (!A || A.getAttribute("visibility") === "hidden") continue;
        const L = A.getTotalLength(), MA = A.getScreenCTM();
        const pts = Array.from({ length: 80 }, (_, j) => A.getPointAtLength(L * j / 80).matrixTransform(MA));
        const low = Math.max(...pts.map((q) => q.y));
        if (T > 0 && getComputedStyle(svg.querySelector(".sheet")).visibility !== "hidden" && sp.words.some((w) => w.k === a && w.dep > T)) pageThru = Math.max(pageThru, (low - sheetTop) / unit);
        for (let b = 0; b < 4; b++) { const B = shapes[b]; if (a === b || !B || B.getAttribute("visibility") === "hidden") continue; const MB = B.getScreenCTM().inverse(); const c = B.getBBox(); const mid = new DOMPoint(c.x + c.width / 2, c.y + c.height / 2); for (const q of pts) { const l = q.matrixTransform(MB); if (!B.isPointInFill(l)) continue; const d = Math.hypot(l.x - mid.x, l.y - mid.y), r = Math.hypot((l.x - mid.x) / (c.width / 2), (l.y - mid.y) / (c.height / 2)); if (r > 0) deep = Math.max(deep, d / r - d); } }
        for (const t of svg.querySelectorAll(`.trail-layer [data-k="${a}"] .trail-bubble`)) { const r = t.getBoundingClientRect(); if (r.width > 2 && t.closest(".trail").getAttribute("visibility") !== "hidden" && (r.left < 0 || r.right > innerWidth)) dots++; }
      }
      let cut = 0; const bar = document.querySelector("header")?.getBoundingClientRect().bottom ?? 0;
      for (const s of shapes) { if (!s || s.getAttribute("visibility") === "hidden") continue; const r = s.getBoundingClientRect(); if (r.width > 2 && (r.top < bar - 1 || r.left < 0 || r.right > innerWidth)) { cut++; window.__cut ??= [bar, sp.T, Math.round(r.left), Math.round(r.top), Math.round(r.right), Math.round(r.bottom)]; } }
      const floor = document.querySelector("#speed").getBoundingClientRect().bottom; const below = words.filter((x) => !x.wait && x.bot > floor + 1).map((x) => x.t); if (below.length) who.push("below " + below.join(" ")); return { flyFly, cut, deep, pageThru, dots, below: below.length, T, touch, outside, textCross, flyCross, ownCross, minPx, who };
};
