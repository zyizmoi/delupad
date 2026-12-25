// Builds design/mockup-ideas.html. The graphs are computed (seeded, so every run gives the same picture),
// which is why this mockup has a generator and the other two do not. Run: node design/mockup-ideas.build.mjs
// Add --shots to also render every frame to design/ideas/<frame id>.png (a folder git ignores; needs chrome-headless-shell; set
// CHROME_HEADLESS_SHELL to its path if it is not on PATH), or --shots=id,id for some of them.
// It copies the <style> and icon <defs> of mockup-mobile.html, so the tokens cannot drift. Rules: design-notes.md §12.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';
import os from 'node:os';
const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const G = {};
G.baseCss = (() => { const m = fs.readFileSync(REPO + '/design/mockup-mobile.html', 'utf8'); return m.slice(m.indexOf('<style>') + 7, m.indexOf('</style>')); })();
G.baseSymbols = (() => { const m = fs.readFileSync(REPO + '/design/mockup-mobile.html', 'utf8'); const a = m.indexOf('<defs>') + 6, b = m.indexOf('</defs>'); return m.slice(a, b); })();

// ---------- part a ----------
(function(G){
  // ---------- helpers ----------
  G.esc = s => String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
  G.ic = (id, cls='') => `<svg class="i ${cls}" aria-hidden="true"><use href="#${id}"/></svg>`;
  G.kbd = k => `<span class="kbd">${k}</span>`;
  G.rng = seed => () => { seed |= 0; seed = seed + 0x6D2B79F5 | 0; let t = Math.imul(seed ^ seed >>> 15, 1 | seed); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296; };
  G.f1 = n => (Math.round(n * 10) / 10).toString();
  G.trunc = (s, n) => s.length > n ? s.slice(0, n - 1).trimEnd() + '…' : s;
  G.wrap = (s, n, lines = 2) => { // greedy word wrap to at most `lines` lines of n chars
    const words = s.split(' '); const out = ['']; 
    for (const w of words) { const cur = out[out.length - 1]; if ((cur + (cur ? ' ' : '') + w).length <= n || !cur) out[out.length - 1] = cur + (cur ? ' ' : '') + w; else out.push(w); }
    if (out.length > lines) { const rest = out.slice(lines - 1).join(' '); out.length = lines; out[lines - 1] = G.trunc(rest, n); }
    return out.map(l => G.trunc(l, n));
  };
  // ---------- icons added for the ideas frames ----------
  G.icons = `
<symbol id="i-graph" viewBox="0 0 16 16"><circle cx="4" cy="4.5" r="1.75"/><circle cx="12" cy="6" r="1.75"/><circle cx="6.5" cy="12" r="1.75"/><path d="M5.7 4.9 10.3 5.7M4.6 6.2l1.3 4.1M10.8 7.3 7.7 10.8"/></symbol>
<symbol id="i-minus" viewBox="0 0 16 16"><path d="M3.5 8h9"/></symbol>
<symbol id="i-fit" viewBox="0 0 16 16"><path d="M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10"/></symbol>
<symbol id="i-filter" viewBox="0 0 16 16"><path d="M2.5 4.5h11M4.5 8h7M6.5 11.5h3"/></symbol>
<symbol id="i-table" viewBox="0 0 16 16"><rect x="2" y="3" width="12" height="10" rx="1.5"/><path d="M2 6.5h12M2 9.75h12M6.5 6.5V13"/></symbol>
<symbol id="i-list" viewBox="0 0 16 16"><path d="M5.5 4.5h8M5.5 8h8M5.5 11.5h8"/><circle cx="2.75" cy="4.5" r=".6" fill="currentColor"/><circle cx="2.75" cy="8" r=".6" fill="currentColor"/><circle cx="2.75" cy="11.5" r=".6" fill="currentColor"/></symbol>
<symbol id="i-arrow-r" viewBox="0 0 16 16"><path d="M3 8h10M9.5 4.5 13 8l-3.5 3.5"/></symbol>
<symbol id="i-arrow-l" viewBox="0 0 16 16"><path d="M13 8H3M6.5 4.5 3 8l3.5 3.5"/></symbol>
<symbol id="i-beside" viewBox="0 0 16 16"><rect x="2" y="3" width="12" height="10" rx="2"/><path d="M8 3v10"/></symbol>
<symbol id="i-route" viewBox="0 0 16 16"><circle cx="3.5" cy="12" r="1.75"/><circle cx="12.5" cy="4" r="1.75"/><path d="M5.2 11.6c3-.4 1.6-6.8 5.6-7.3"/></symbol>
<symbol id="i-target" viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.25"/><circle cx="8" cy="8" r="1.5"/></symbol>
<symbol id="i-sort" viewBox="0 0 16 16"><path d="M8 3.5v9M4.5 9 8 12.5 11.5 9"/></symbol>
<symbol id="i-compose" viewBox="0 0 16 16"><path d="M13 8.5v4a1 1 0 0 1-1 1H3.5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h4"/><path d="m7 9 .5-2.5 5-5 2 2-5 5z"/></symbol>
<symbol id="i-refresh" viewBox="0 0 16 16"><path d="M13 8a5 5 0 1 1-1.6-3.7M13 2.5v3h-3"/></symbol>`;
  // ---------- CSS added on top of the copied mockup CSS ----------
  G.css = `
/* ================= idea visualisation (design-notes.md §12) ================= */
/* Relation hues (DESIGN.md §3.2); the --g-* names only say which token a graph part uses. */
:root,[data-theme="light"]{--r-agrees:#015a66; --r-agrees-tint:#ddf1f5; --r-agrees-ink:#004046; --r-asks:#6148d1; --r-asks-tint:#e9e9fe; --r-asks-ink:#3a2786}
[data-theme="dark"]{--r-agrees:#71d9eb; --r-agrees-tint:#0e2b2f; --r-agrees-ink:#9adfe7; --r-asks:#8d82f8; --r-asks-tint:#242142; --r-asks-ink:#c4c4fd}
:root,[data-theme="light"],[data-theme="dark"]{
  --g-canvas:var(--paper);
  --g-node:var(--ink-3); --g-node-dim:var(--rule-2); --g-node-loose:var(--rule-3);
  --g-here:var(--hl); --g-here-ring:var(--hl-edge);
  --g-edge:var(--rule-2); --g-edge-focus:var(--ink-3); --g-edge-dim:var(--rule);
  --g-similar:var(--rule-3); --g-question:var(--r-asks); --g-question-tint:var(--r-asks-tint); --g-question-ink:var(--r-asks-ink); --g-cites:var(--ink-4);
  --g-backs:var(--r-agrees); --g-expands:var(--ink-3); --g-tag:var(--rule-3);
  --g-tension:var(--k-contra); --g-tension-tint:var(--k-contra-tint); --g-tension-ink:var(--k-contra-ink);
  --g-area:var(--paper-3); --g-area-ring:var(--rule-2); --g-path:var(--ink);
}
.fwrap .win,.fwrap .crop{margin:0}
.framecap b{color:var(--ink-2);font-weight:500}
.alt{display:block;margin-top:6px;color:var(--ink-3);font-size:13.5px}
.alt b{font-weight:650;color:var(--ink-2)}

/* --- the graph canvas: inline SVG, flat strokes and fills only --- */
svg.g{display:block;--g-bg:var(--g-canvas);overflow:hidden}
svg.g text{font-family:var(--font-ui);font-size:12px;font-weight:500;fill:var(--ink-2)}
.g .n{fill:var(--g-node)}
.g .n.dim{fill:var(--g-node-dim)}
.g .n.cur{fill:var(--g-here);stroke:var(--g-here-ring);stroke-width:1.5}
.g .n.loose{fill:var(--g-bg);stroke:var(--g-node-loose);stroke-width:1}
.g .n.onpath{fill:var(--g-path)}
.g .n.fold{fill:var(--paper-3);stroke:var(--rule-2);stroke-width:1}
.g .kf{fill:none;stroke:var(--focus);stroke-width:2}
.g .touch{fill:none;stroke:var(--ink-3);stroke-width:1.5}
.g .e{fill:none}
.g .e-link{stroke:var(--g-edge);stroke-width:1}
.g .e-link.foc{stroke:var(--g-edge-focus);stroke-width:1.5}
.g .e-sim{stroke:var(--g-similar);stroke-width:1;stroke-dasharray:2 3}
.g .e-q{stroke:var(--g-question);stroke-width:1.5}
.g .e-cite{stroke:var(--g-cites);stroke-width:1}
.g .e-sup{stroke:var(--g-backs);stroke-width:1.5}
.g .e-elab{stroke:var(--g-expands);stroke-width:1.5;stroke-dasharray:4 3}
.g .e-tag{stroke:var(--g-tag);stroke-width:1;stroke-dasharray:1 4;stroke-linecap:round}
.g .e-contra{stroke:var(--g-tension);stroke-width:1.5}
.g .e-prop{stroke:var(--ink-4)}
.g .e-dim{stroke:var(--g-edge-dim);stroke-width:1;stroke-dasharray:none}
.g .e-all{stroke:var(--g-edge-dim);stroke-width:1}
.g .e.hot{stroke:var(--ink-2);stroke-width:1.5}
.g .e-path{stroke:var(--g-path);stroke-width:2;stroke-dasharray:none}
.g .e-agg{stroke:var(--g-edge)}
.g .ah{stroke:none}
.g .ah-link{fill:var(--g-edge-focus)} .g .ah-sup{fill:var(--g-backs)} .g .ah-elab{fill:var(--g-expands)} .g .ah-path{fill:var(--g-path)} .g .ah-dim{fill:var(--g-edge-dim)}
.g .tile{fill:var(--g-bg);stroke:var(--rule-2);stroke-width:1}
.g .tile-contra{fill:var(--g-tension-tint);stroke:none}
.g .tile-q{fill:var(--g-question-tint);stroke:none} .g .tile-q+text.tt{fill:var(--g-question-ink)}
.g .tile-prop{fill:var(--g-bg);stroke:var(--ink-4);stroke-dasharray:2 2}
.g .ah-prop{fill:var(--ink-4)}
.g .tg{fill:none;stroke:var(--g-tension-ink);stroke-width:1.5;stroke-linecap:round}
.g text.tt{font-size:11px;font-weight:700;fill:var(--ink-2);text-anchor:middle}
.g text.tn{font:500 10.5px var(--font-mono);fill:var(--g-tension-ink);text-anchor:middle}
.g text.lb,.g text.la,.g text.kw,.g text.cn{paint-order:stroke;stroke:var(--g-bg);stroke-width:4px;stroke-linejoin:round}
.g text.lb.b{font-weight:650;fill:var(--ink)}
.g text.lb.dim{fill:var(--ink-4)}
.g text.la{font-size:13px;font-weight:650;fill:var(--ink-2);text-anchor:middle}
.g text.la.dim{fill:var(--ink-3)}
.g text.kw{font:400 11px var(--font-mono);fill:var(--ink-3);text-anchor:middle}
.g text.cn{font:400 11px var(--font-mono);fill:var(--ink-3);text-anchor:middle;stroke:none}
.g text.ax{font:400 10px var(--font-mono);fill:var(--ink-4);text-anchor:middle}
.g text.sm{font-size:11.5px}
.g .area{fill:var(--g-area);stroke:var(--g-area-ring);stroke-width:1}
.g .open{fill:none;stroke:var(--rule);stroke-width:1}
.g .pill{fill:var(--paper-3)}
.g .hit{fill:none;stroke:var(--rule-2);stroke-width:1;stroke-dasharray:2 3}

/* --- relation chips: the filter is also the legend --- */
.fl{display:flex;align-items:center;gap:6px;height:36px;padding:0 14px 0 20px;border-bottom:1px solid var(--rule);flex:none;white-space:nowrap}
.fchip{display:inline-flex;align-items:center;gap:6px;height:24px;padding:0 8px 0 7px;border-radius:var(--r-pill);border:1px solid transparent;background:var(--paper-3);color:var(--ink);font-size:12px;font-weight:550;white-space:nowrap}
.fchip.is-off{background:var(--paper);border-color:var(--rule-2);color:var(--ink-3)}
.fchip.is-na{background:var(--paper);border-color:var(--rule);color:var(--ink-4)}
.fchip .kbd{padding:2px 4px;font-size:10px;background:transparent}
.fchip svg.g{--g-bg:var(--paper-3)}
.fchip.is-off svg.g,.fchip.is-na svg.g{--g-bg:var(--paper);opacity:.55}
.fl .sp{margin-left:auto}
.fl .lbl{font-size:12px;color:var(--ink-3);margin-right:2px}
.mseg{display:inline-flex;border:1px solid var(--rule-2);border-radius:var(--r-sm);background:var(--paper-2);padding:2px;gap:2px}
.mseg span{height:22px;display:inline-flex;align-items:center;gap:5px;padding:0 9px;border-radius:var(--r-xs);font-size:12px;font-weight:550;color:var(--ink-2);white-space:nowrap}
.mseg .is-on{background:var(--raised);color:var(--ink);font-weight:650;box-shadow:var(--shadow-note)}
.mseg .is-na{color:var(--ink-4)}
.tb .find{display:flex;align-items:center;gap:8px;width:220px;height:28px;padding:0 6px 0 8px;border:1px solid var(--rule-3);border-radius:var(--r-sm);background:var(--paper);color:var(--ink-3);font-size:12.5px;flex:none}
.tb .find .kbd{margin-left:auto}
.tchip{display:inline-flex;align-items:center;gap:6px;height:28px;padding:0 10px 0 6px;border-radius:var(--r-sm);border:1px solid var(--rule-2);background:var(--raised);font-weight:600;font-size:12.5px;white-space:nowrap}
.tchip.is-on{background:var(--paper-3);border-color:var(--rule-3)}
.tchip .num{font:500 11.5px var(--font-mono);color:var(--ink-3)}
.cchip{display:inline-flex;align-items:center;gap:6px;height:26px;padding:0 9px 0 8px;border-radius:var(--r-pill);background:var(--paper-3);font-size:12.5px;font-weight:600;color:var(--ink);white-space:nowrap}
.cchip.is-open{outline:1.5px solid var(--rule-3);outline-offset:-1.5px}
.cchip .kg{width:16px;height:16px;border-radius:4px}
.cchip .kg svg{width:12px;height:12px}
.cchip svg.i{color:var(--ink-3)}

/* --- graph view --- */
.graphmain{display:grid;grid-template-rows:44px 36px minmax(0,1fr) 28px;min-width:0;min-height:0}
.graphbody{display:grid;grid-template-columns:minmax(0,1fr);min-height:0;position:relative}
.graphbody.has-sp{grid-template-columns:minmax(0,1fr) 380px}
.canvas{position:relative;background:var(--g-canvas);overflow:hidden;min-height:0}
.canvas>svg.g{position:absolute;left:0;top:0}
.zoom{position:absolute;right:16px;bottom:16px;display:grid;border:1px solid var(--rule-2);border-radius:var(--r-sm);background:var(--raised);overflow:hidden}
.zoom span{width:32px;height:32px;display:grid;place-items:center;color:var(--ink-2);border-top:1px solid var(--rule)}
.zoom span:first-child{border-top:0}
.zlevel{position:absolute;right:16px;bottom:120px;width:34px;text-align:center;font:400 11px var(--font-mono);color:var(--ink-3)}
.loosepill{position:absolute;left:20px;bottom:16px;display:inline-flex;align-items:center;gap:8px;height:28px;padding:0 10px;border:1px solid var(--rule-2);border-radius:var(--r-sm);background:var(--raised);font-size:12.5px;font-weight:600;color:var(--ink-2)}
.loosepill i{width:9px;height:9px;border-radius:50%;border:1px solid var(--rule-3);display:inline-block}
.loosepill .num{font:400 11px var(--font-mono);color:var(--ink-3)}
/* a library with no areas keeps its loose notes in the bottom row; what does not fit folds into "+n more", which opens the list */
.loosemore{position:absolute;bottom:76px;display:inline-flex;align-items:center;height:24px;padding:0 8px;border:1px solid var(--rule-2);border-radius:var(--r-sm);background:var(--raised);font:600 12px var(--font-ui);color:var(--ink-2);white-space:nowrap}
.loosemore.is-on{background:var(--paper-3);border-color:var(--rule-3);color:var(--ink)}
.lring{width:9px;height:9px;border-radius:50%;border:1px solid var(--rule-3);flex:none;display:inline-block}
.cr .lring{margin:0 3px 0 2px}
.cr.is-loose .t{font-weight:500}
.ln-i{flex:none;padding:10px 16px 11px;border-bottom:1px solid var(--rule);font-size:12.5px;line-height:1.45;color:var(--ink-2)}
.ln-i .kbd{font-size:10.5px}
.notice{position:absolute;left:0;right:0;top:0;height:36px;display:flex;align-items:center;gap:12px;padding:0 10px 0 20px;background:var(--paper-2);border-bottom:1px solid var(--rule);font-size:12.5px;color:var(--ink-2);z-index:5}
.notice .btn{height:24px;font-size:12px}
.notice .x{margin-left:auto;color:var(--ink-3);display:grid;place-items:center;width:24px;height:24px}
.st .tbtn{color:var(--ink-2);text-decoration:underline;text-decoration-color:var(--rule-3);text-underline-offset:3px}
.st .hid{color:var(--ink-2)}
.card{position:absolute;z-index:var(--z-pop);width:320px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-md);box-shadow:var(--shadow-pop);padding:14px 16px;font-size:13px;line-height:1.45;color:var(--ink)}
.card h5{margin:0 0 6px;font-size:14px;font-weight:700;letter-spacing:-0.01em;display:flex;align-items:center;gap:8px}
.card p{color:var(--ink-2)}
.card .acts{display:flex;gap:6px;margin-top:12px;flex-wrap:wrap}
.card .acts .btn{height:26px;padding:0 8px;font-size:12px}
.card .acts .kbd{padding:2px 4px}
.card .src{margin-top:10px;font:400 11px var(--font-mono);color:var(--ink-3)}
.empty{position:absolute;left:50%;top:44%;transform:translate(-50%,-50%);width:360px;text-align:center;color:var(--ink-2);font-size:14px;line-height:1.5}
.empty .em-ic{width:44px;height:44px;border-radius:var(--r-md);background:var(--paper-3);display:grid;place-items:center;margin:0 auto 14px;color:var(--ink-2)}
.empty .em-ic svg.i{width:22px;height:22px}
.empty h5{margin:0 0 6px;font-size:19px;font-weight:700;letter-spacing:-0.02em;color:var(--ink)}
.empty .btn{margin-top:14px}

/* --- connections list (panel, graph side panel, sheets) --- */
.cxp{position:absolute;right:0;top:0;bottom:0;width:380px;background:var(--paper);border-left:1px solid var(--rule);display:flex;flex-direction:column;min-height:0}
.sp{background:var(--paper);border-left:1px solid var(--rule);display:flex;flex-direction:column;min-height:0;min-width:0;overflow:hidden}
.cx-h{height:44px;flex:none;display:flex;align-items:center;gap:8px;padding:0 8px 0 16px;border-bottom:1px solid var(--rule)}
.cx-h b{font-size:14px;font-weight:650}
.cx-h .num{font:500 11.5px var(--font-mono);color:var(--ink-3)}
.cx-h .end{margin-left:auto;display:flex;align-items:center;gap:2px}
.cx-b{flex:1;min-height:0;overflow:hidden;padding:2px 16px 0 18px}
.cx-f{min-height:28px;flex:none;display:flex;align-items:center;padding:5px 18px;border-top:1px solid var(--rule);font:400 11px var(--font-mono);color:var(--ink-3);background:var(--paper)}
.cg-h{height:30px;margin-top:10px;display:flex;align-items:center;gap:8px;font-size:12px;font-weight:600;color:var(--ink-3)}
.cg-h .kg{width:18px;height:18px;border-radius:5px}
.cg-h .kg svg{width:12px;height:12px}
.cg-h .num{margin-left:auto;font:400 11px var(--font-mono);color:var(--ink-3);font-weight:400}
.cg-h svg.g{flex:none}
.cr{display:flex;align-items:center;gap:8px;height:36px;padding:0 8px;margin:0 -8px;border-radius:var(--r-sm);font-size:13px;white-space:nowrap}
.cr .t{font-weight:600;overflow:hidden;text-overflow:ellipsis;min-width:0}
.cr .m{margin-left:auto;font:400 11px var(--font-mono);color:var(--ink-3);flex:none;display:flex;align-items:center;gap:8px}
.cr .dir{font:500 13px var(--font-mono);color:var(--ink-3);width:14px;flex:none;text-align:center}
.cr.is-sel{background:var(--paper-3)}
.cr.is-kf{outline:2px solid var(--focus);outline-offset:-2px}
.bar{display:inline-block;width:40px;height:3px;background:var(--rule);border-radius:2px;position:relative;flex:none}
.bar i{position:absolute;left:0;top:0;bottom:0;background:var(--ink-3);border-radius:2px}
.tcard{background:var(--well);border-radius:var(--r-md);padding:12px 14px;margin:0 -4px 0}
.tcard.is-kf{outline:2px solid var(--focus);outline-offset:1px}
.tcard .th{display:flex;align-items:baseline;gap:8px;font-size:13px;font-weight:600;margin-bottom:6px}
.tcard .th .d{margin-left:auto;font:400 11px var(--font-mono);color:var(--ink-3);flex:none}
.who{font:400 11px var(--font-mono);color:var(--ink-3);margin-bottom:1px}
.q{font-family:var(--font-prose);font-size:15px;line-height:1.36;font-weight:var(--prose-w);color:var(--ink);display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;overflow:hidden}
.q+.who{margin-top:6px}
.tcard .acts,.pairx .acts{display:flex;gap:6px;margin-top:8px}
.tcard .acts .btn,.pairx .acts .btn{height:24px;padding:0 7px;font-size:11.5px;background:var(--paper)}
.tcard .acts .kbd,.pairx .acts .kbd{padding:2px 3px;font-size:10px}
.pairx{padding:0 0 4px 22px}
.pairx .q{-webkit-line-clamp:1}
.q2{display:flex;align-items:baseline;gap:10px;min-height:22px}
.q2 .q{flex:1;min-width:0;-webkit-line-clamp:1}
.q2 .who{flex:none;margin:0}
.dev .q2{min-height:26px}
.qrow{padding:0 0 6px}
.qrow .cr{height:32px}
.tags{display:flex;gap:6px;flex-wrap:wrap;padding:0 0 8px;font:400 11.5px var(--font-mono)}
.tags .chip{padding:2px 7px;border:1px solid var(--rule);border-radius:var(--r-pill);color:var(--ink-2)}
.tags .chip b{font-weight:400;color:var(--ink-3);margin-left:5px}
.compass{flex:none;border-bottom:1px solid var(--rule);background:var(--paper)}
/* side panel head */
.sp-h{padding:14px 16px 12px;border-bottom:1px solid var(--rule);flex:none}
.sp-h h5{margin:0;font-size:17px;font-weight:650;letter-spacing:-0.015em;line-height:1.2}
.sp-h .pth{font:400 11px var(--font-mono);color:var(--ink-3);margin-top:5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.sp-h .acts{display:flex;gap:5px;margin-top:10px;align-items:center}
.sp-h .acts .btn{height:26px;padding:0 7px;font-size:12px;gap:5px}
.sp-h .acts .kbd{padding:2px 4px}
.depth{margin-left:auto;display:flex;align-items:center;gap:6px;font-size:12px;color:var(--ink-3)}
/* path chain */
.chain{padding:14px 16px 0;flex:1;min-height:0;overflow:hidden}
.chain .step{display:grid;grid-template-columns:20px minmax(0,1fr);gap:10px;align-items:center}
.chain .step b{font-size:13px;font-weight:600}
.chain .step small{display:block;font:400 11px var(--font-mono);color:var(--ink-3)}
.chain .dot{width:12px;height:12px;border-radius:50%;background:var(--ink);justify-self:center}
.chain .dot.cur{background:var(--hl);outline:1.5px solid var(--hl-edge)}
.chain .hop{display:grid;grid-template-columns:20px minmax(0,1fr);gap:10px}
.chain .hop .ln{width:2px;background:var(--ink);justify-self:center}
.chain .hop .hb{padding:10px 0 12px}
.chain .rel{display:flex;align-items:center;gap:8px;font-size:12.5px;font-weight:600;color:var(--ink-2);margin-bottom:6px}
.chain .rel .num{font:400 11px var(--font-mono);color:var(--ink-3)}
.chain .q{font-size:15px}
.chain .vsq{color:var(--ink-3);font:400 11px var(--font-mono);margin:3px 0}
.pctl{padding:12px 16px 14px;border-top:1px solid var(--rule);flex:none}
.pctl .row1{display:flex;gap:6px;align-items:center}
.pctl .lbl{font-size:12px;font-weight:600;color:var(--ink-3);margin:12px 0 6px}
.pctl .chips{display:flex;flex-wrap:wrap;gap:6px}

/* --- relations Delu proposes: dashed outline until you confirm --- */
.pcard{background:var(--raised);border:1px dashed var(--ink-4);border-radius:var(--r-md);padding:12px 14px 13px;margin:0 -4px 4px}
.pcard.is-kf{outline:2px solid var(--focus);outline-offset:2px}
.ph{display:flex;flex-wrap:wrap;align-items:center;gap:8px;font-size:12.5px;font-weight:650;color:var(--ink-2)}
.ph .o{margin-left:auto;font:400 11px var(--font-mono);color:var(--ink-3)}
.pcard .pt{font-size:13.5px;font-weight:650;margin:5px 0 8px}
.pcard .q{-webkit-line-clamp:3}
.pcard svg.g,.toast svg.g{--g-bg:var(--raised)}
.chk{display:flex;align-items:center;gap:6px;font:400 11px var(--font-mono);color:var(--ink-3);margin-top:8px}
.chk svg.i{width:12px;height:12px;flex:none}
.why{display:flex;gap:8px;align-items:flex-start;margin-top:9px;padding-top:9px;border-top:1px solid var(--rule);font-size:13px;line-height:1.42;color:var(--ink-2)}
.why svg.i{flex:none;margin-top:2px;color:var(--ink-3)}
.why small{display:block;font:400 11px var(--font-mono);color:var(--ink-3);margin-top:3px}
.pcard .acts{display:flex;flex-wrap:wrap;gap:6px;margin-top:10px}
.pcard .acts .btn{height:26px;padding:0 8px;font-size:12px}
.pcard .acts .kbd{padding:2px 4px}
.wr{margin-top:9px;font:400 11px var(--font-mono);color:var(--ink-3)}
.wr code,.toast code,.tg-on code{font:500 11.5px var(--font-mono);color:var(--ink-2)}
.card.pk{width:380px}
.card.pk .ph{margin-bottom:8px;font-size:14px;font-weight:700;color:var(--ink)}
.card.pk .q{-webkit-line-clamp:3}
.card.pk .chk{margin-top:8px}
.ten .chk{margin-top:10px}
.ten .rq small{display:inline}
.vs .ne.pr{color:var(--ink-3)}
/* the result of Confirm: the note's own frontmatter, and one toast with Undo */
.fm{font:400 12.5px/1.65 var(--font-mono);color:var(--ink-2);background:var(--paper-2);border:1px solid var(--rule);border-radius:var(--r-sm);padding:8px 0;white-space:pre}
.fm div{padding:0 12px}
.fm .add{background:var(--paper-3);box-shadow:inset 2px 0 0 var(--ink-3);color:var(--ink)}
.fm-cap{margin-top:6px;font:400 11px var(--font-mono);color:var(--ink-3)}
.toast{position:absolute;bottom:20px;z-index:var(--z-pop);display:flex;align-items:center;gap:10px;min-width:356px;height:44px;padding:0 8px 0 14px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-md);box-shadow:var(--shadow-pop);font-size:13px;color:var(--ink);white-space:nowrap}
.toast svg.i{color:var(--ink-3);flex:none}
.toast .btn{margin-left:auto;height:28px}
.dev .toast{left:16px;right:16px;min-width:0;height:52px;font-size:14.5px}
.dev .toast .btn{height:40px}
.dev .pwell{background:var(--well);border-radius:var(--r-sm);padding:9px 11px;margin-top:8px}
.dev .pwell .q{-webkit-line-clamp:3}
.dev .ph{font-size:14px}
.dev .ph .o,.dev .chk{font-size:11.5px}
.dev .why{font-size:14.5px}
.keys2{display:flex;gap:44px;align-items:flex-start}
.keys2 .kl{font:400 11px var(--font-mono);color:var(--ink-3);margin-bottom:6px}

/* --- tensions --- */
.tens{padding:26px 40px 0;overflow:hidden;min-height:0}
.tens-h{display:flex;align-items:flex-end;gap:16px;margin-bottom:8px}
.tens-h h3{font-size:28px;font-weight:750;letter-spacing:-0.025em;line-height:1.1}
.tens-h p{color:var(--ink-2);font-size:14.5px;margin-top:6px;max-width:62ch}
.tens-h .end{margin-left:auto;display:flex;gap:10px;align-items:center;color:var(--ink-3);font-size:12.5px}
.tg-h{display:flex;align-items:center;gap:10px;margin-top:26px;font-size:15px;font-weight:650;letter-spacing:-0.01em}
.tg-h .kg{width:22px;height:22px}
.tg-h .ne{color:var(--k-contra-ink)}
.tg-on{font:400 11.5px var(--font-mono);color:var(--ink-3);margin:3px 0 12px 32px}
.ten{margin:0 0 14px 32px;max-width:960px;border-radius:var(--r-md);padding:2px}
.ten.is-kf{outline:2px solid var(--focus);outline-offset:6px}
.ten .vs{margin:0}
.ten .vs .q{font-size:18px;line-height:1.4;-webkit-line-clamp:3}
.ten .vs .who{margin:8px 0 0;display:flex;gap:10px;align-items:center}
.ten .vs .who a{color:var(--ink-2);text-decoration:underline;text-decoration-color:var(--rule-2);text-underline-offset:3px;font-family:var(--font-ui);font-size:12.5px;margin-left:auto}
.ten .rq{display:flex;gap:8px;align-items:flex-start;margin-top:10px;font-size:13.5px;color:var(--ink-2);line-height:1.42}
.ten .rq svg.i{margin-top:2px;color:var(--ink-3)}
.ten .rq small{font:400 11px var(--font-mono);color:var(--ink-3);margin-left:8px}
.ten .acts{display:flex;gap:6px;margin-top:12px}
.ten .acts .btn{height:26px;padding:0 8px;font-size:12px}
.ten .acts .kbd{padding:2px 4px}

/* --- table --- */
.tbl{padding:0;overflow:hidden;min-height:0}
.tbl table{border-collapse:collapse;width:100%;table-layout:fixed;font-size:13px}
.tbl th{height:34px;text-align:left;font-size:12px;font-weight:600;color:var(--ink-3);padding:0 12px;border-bottom:1px solid var(--rule-2);background:var(--paper-2);white-space:nowrap}
.tbl th.is-sort{color:var(--ink)}
.tbl th svg.i{width:13px;height:13px;vertical-align:-2px;margin-left:2px}
.tbl td{height:38px;padding:0 12px;border-bottom:1px solid var(--rule);white-space:nowrap;overflow:hidden;text-overflow:ellipsis;vertical-align:middle}
.tbl td.t{font-weight:600}
.tbl td.rel{color:var(--ink-2)}
.tbl td.rel svg.g{display:inline-block;vertical-align:-1px;margin-right:8px}
.tbl td.src,.tbl td.str{font:400 11.5px var(--font-mono);color:var(--ink-3)}
.tbl td.str .bar{margin-right:8px;vertical-align:2px}
.tbl td.ev{font-family:var(--font-prose);font-size:15px;font-weight:var(--prose-w);color:var(--ink)}
.tbl tr.is-kf td{background:var(--paper-3)}
.tbl tr.is-kf td:first-child{box-shadow:inset 2px 0 0 var(--focus)}
.tbl td:first-child,.tbl th:first-child{padding-left:20px}

/* --- settings: connections and graph --- */
.win--set2{grid-template-columns:216px minmax(0,1fr)}
.set-body2{padding:26px 40px 0;display:grid;grid-template-columns:minmax(0,560px) minmax(0,470px);gap:0 56px;align-content:start}
.srow{display:flex;align-items:center;gap:12px;min-height:44px;padding:8px 0;border-top:1px solid var(--rule)}
.srow:first-of-type{border-top:0}
.srow .l{min-width:0}
.srow .l b{display:block;font-weight:600;font-size:13.5px}
.srow .l small{display:block;color:var(--ink-3);font-size:12px;margin-top:1px}
.srow .r{margin-left:auto;display:flex;align-items:center;gap:8px;flex:none}
.srow .fchipx{display:inline-flex;align-items:center;gap:6px;height:24px;padding:0 6px 0 9px;border:1px solid var(--rule-2);border-radius:var(--r-pill);font:400 11.5px var(--font-mono);color:var(--ink-2)}
.srow .fchipx svg.i{width:12px;height:12px;color:var(--ink-3)}
.keys{display:grid;grid-template-columns:max-content 16px max-content;gap:6px 10px;align-items:center;margin:2px 0 10px;font-size:13px}
.keys code{justify-self:start;font:400 12px var(--font-mono);padding:2px 7px;border:1px solid var(--rule);border-radius:var(--r-pill);color:var(--ink-2)}
.keys .ar{color:var(--ink-4);font:400 12px var(--font-mono)}
.keys .to{display:flex;align-items:center;gap:8px;color:var(--ink-2)}
.v2{font:500 10.5px var(--font-mono);padding:2px 5px;border:1px solid var(--rule-2);border-radius:var(--r-xs);color:var(--ink-3);margin-left:8px;vertical-align:1px}

/* --- touch density for the same parts --- */
.dev .cx-h{height:52px;padding:0 6px 0 18px}
.dev .cx-h b{font-size:16.5px}
.dev .cx-h .num{font-size:12.5px}
.dev .mseg{border-radius:var(--r-md);padding:3px}
.dev .mseg span{height:36px;padding:0 14px;font-size:13.5px;border-radius:7px}
.dev .cg-h{height:40px;font-size:13px}
.dev .cg-h .kg{width:22px;height:22px;border-radius:7px}
.dev .cg-h .kg svg{width:14px;height:14px}
.dev .cg-h .num{font-size:11.5px}
.dev .cr{height:48px;font-size:15px;gap:10px}
.dev .cr .m{font-size:11.5px}
.dev .who{font-size:11.5px}
.dev .q{font-size:16.5px;line-height:1.38}
.dev .tcard{padding:12px 14px 13px;margin:0 -6px 4px}
.dev .tcard .th{font-size:15px}
.dev .tcard .th .d{font-size:11.5px}
.dev .fchip{height:36px;padding:0 12px 0 10px;font-size:13.5px;gap:8px}
.dev .tchip{height:40px;font-size:14px;padding:0 12px 0 9px;border-radius:var(--r-md)}
.dev .tb .find{height:40px;font-size:14px;border-radius:var(--r-md);padding:0 10px 0 12px;width:200px}
.dev .fl{height:48px;padding:0 10px 0 16px;gap:8px;overflow:hidden}
.dev .zoom{border-radius:var(--r-md);right:14px;bottom:14px}
.dev .zoom span{width:48px;height:48px}
.dev .zoom svg.i{width:20px;height:20px}
.dev .loosepill{height:40px;font-size:14px;left:14px;bottom:14px;border-radius:var(--r-md)}
.dev .graphmain{flex:1;min-height:0;display:flex;flex-direction:column}
.dev .graphbody{flex:1}
.dev .sp-h{padding:16px 18px 14px}
.dev .sp-h h5{font-size:18px}
.dev .sp-h .pth{font-size:11.5px}
.dev .sp-h .acts .btn{height:44px;padding:0 12px;font-size:14px}
.dev .cx-b{padding:0 14px 0 18px}
.dev .cx-f{height:calc(28px + var(--safe-b));padding:0 18px var(--safe-b);font-size:11.5px}
.dev .card{font-size:14.5px}
.mdrawer{position:absolute;right:0;top:0;bottom:0;width:380px;z-index:310;box-shadow:var(--shadow-pop);border-left:1px solid var(--rule-2)}
.dev .sheet .cx-h{border:0;padding:0;height:48px}
.dev .sheet .cx-b{padding:0}
.sheet.tall{padding-bottom:0}
.pk-h{display:flex;align-items:flex-start;gap:10px}
.pk-h h5{margin:0;font-size:17px;font-weight:700;letter-spacing:-0.015em;line-height:1.2}
.pk-h small{display:block;font:400 11.5px var(--font-mono);color:var(--ink-3);margin-top:4px}
.pk-acts{display:grid;grid-template-columns:1.2fr 1fr 1fr;gap:8px;margin:12px 0 4px}
.pk-acts .btn{justify-content:center}
.fsec{font-size:12.5px;font-weight:650;color:var(--ink-3);padding:14px 0 8px}
.fgrid{display:flex;flex-wrap:wrap;gap:8px}
.frow{display:flex;align-items:center;gap:12px;min-height:48px;border-top:1px solid var(--rule);font-size:15px}
.frow .r{margin-left:auto;font:400 12px var(--font-mono);color:var(--ink-3);display:flex;align-items:center;gap:8px}
.frow .radio{width:20px;height:20px;border-radius:50%;border:1.5px solid var(--rule-3);flex:none}
.frow .radio.is-on{border:6px solid var(--ink)}
.mscreen{flex:1;min-height:0;overflow:hidden;display:flex;flex-direction:column;position:relative}
.mlist{flex:1;min-height:0;overflow:hidden;padding:4px 16px 0}
.mlist h3{font-size:26px;font-weight:750;letter-spacing:-0.025em;line-height:1.1}
.mlist .intro{color:var(--ink-2);font-size:14.5px;margin-top:6px;line-height:1.45}
.mten{position:relative;margin-top:10px;border-radius:var(--r-md)}
.mten .under{position:absolute;inset:0;border-radius:var(--r-md);background:var(--paper-3);display:flex;align-items:center;justify-content:flex-end;padding:0 18px;font-weight:650;font-size:14.5px;color:var(--ink-2)}
.mten .face{position:relative;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-md);box-shadow:var(--shadow-note);padding:12px 14px}
.mten .well{background:var(--well);border-radius:var(--r-sm);padding:9px 11px}
.mten .ne{display:grid;place-items:center;height:22px;color:var(--k-contra-ink)}
.mten .ne svg.i{width:14px;height:14px}
.mten .rq{display:flex;gap:8px;margin-top:10px;font-size:14px;color:var(--ink-2);line-height:1.42}
.mten .rq svg.i{flex:none;margin-top:2px;color:var(--ink-3);width:16px;height:16px}
.dev .tg-h{margin-top:18px;font-size:15.5px}
.dev .tg-on{margin:3px 0 0 32px;font-size:11.5px}
.dev .chain{padding:8px 18px 0}
.dev .chain .step b{font-size:15.5px}
.dev .chain .step small{font-size:11.5px}
.dev .chain .rel{font-size:14px}
.dev .chain .q{font-size:17px}
.dev .chain .hop .hb{padding:12px 0 14px}
.selcard{flex:none;border-top:1px solid var(--rule-2);background:var(--raised);padding:12px 18px calc(var(--safe-b) + 8px)}
.hscroll{display:flex;gap:10px;overflow:hidden;margin:10px -18px 0;padding:0 18px}
.hscroll .well{flex:none;width:286px;background:var(--well);border-radius:var(--r-md);padding:10px 12px}
.dev:not(.has-hw) .kbd{display:none}
.sheet svg.g,.selcard svg.g,.card svg.g,.mdrawer svg.g{--g-bg:var(--raised)}
.mdrawer .compass,.mdrawer .cx-f{background:var(--paper)}
.mdrawer svg.g{--g-bg:var(--paper)}

/* --- crop frames and screenshot mode for this file --- */
.crop{width:1192px;border-radius:12px;border:1px solid var(--rule-2);background:var(--paper);color:var(--ink);overflow:hidden;position:relative;font-size:var(--t-ui);line-height:1.4;flex:none;display:flex;flex-direction:column}
.stack{display:grid;gap:var(--s7);padding:var(--s2)}
body.shot-mode .stack{padding:0;gap:0}
body.shot-mode .alt,body.shot-mode .legend,body.shot-mode .sizes{display:none}
`;
})(G);

// ---------- part b ----------
(function(G){
  const f1 = G.f1, esc = G.esc;
  // ---------- primitives ----------
  G.tile = (x, y, kind, o = {}) => {
    if (kind === 'contra') {
      const n = o.count, w = n ? 36 : 20, cls = o.prop ? 'tile tile-prop' : 'tile tile-contra';
      return `<g transform="translate(${f1(x)} ${f1(y)})"><rect x="${-w/2}" y="-10" width="${w}" height="20" rx="6" class="${cls}"/><path class="tg" d="M${n?-13:-4.5} -2.2h9M${n?-13:-4.5} 2.2h9M${n?-6.2:2.3} -5.2 ${n?-10.8:-2.3} 5.2"/>${n ? `<text class="tn" x="8" y="3.8">${n}</text>` : ''}</g>`;
    }
    const ch = { q: '?', cite: '”', tag: '#' }[kind] ?? kind;
    return `<g transform="translate(${f1(x)} ${f1(y)})"><rect x="-8" y="-8" width="16" height="16" rx="5" class="tile${o.prop ? ' tile-prop' : kind === 'q' ? ' tile-q' : ''}"/><text class="tt" y="${kind === 'cite' ? 7.5 : 4}"${kind === 'cite' ? ' style="font-size:15px"' : ''}>${ch}</text></g>`;
  };
  G.pill = (x, y, txt) => `<g transform="translate(${f1(x)} ${f1(y)})"><rect x="-8" y="-7.5" width="16" height="15" rx="7.5" class="pill"/><text class="cn" y="3.8" style="font-size:10px">${txt}</text></g>`;
  G.edge = (type, x1, y1, x2, y2, o = {}) => {
    const dx = x2 - x1, dy = y2 - y1, L = Math.hypot(dx, dy) || 1, ux = dx / L, uy = dy / L;
    const t1 = (o.r1 ?? 0) + (o.r1 ? 2 : 0), t2 = (o.r2 ?? 0) + (o.r2 ? 2 : 0);
    let ax = x1 + ux * t1, ay = y1 + uy * t1, bx = x2 - ux * t2, by = y2 - uy * t2;
    const mx = (ax + bx) / 2, my = (ay + by) / 2;
    let out = '';
    const line = (cls, off = 0, endTrim = 0) => { const px = -uy * off, py = ux * off; return `<path class="e ${cls}${o.hot ? ' hot' : ''}" d="M${f1(ax + px)} ${f1(ay + py)}L${f1(bx + px - ux * endTrim)} ${f1(by + py - uy * endTrim)}"${o.sw ? ` style="stroke-width:${o.sw}px"` : ''}/>`; };
    const head = cls => { const l = 6.5, h = 3.2, tx = bx, ty = by, qx = tx - ux * l, qy = ty - uy * l; return `<path class="ah ${cls}" d="M${f1(tx)} ${f1(ty)}L${f1(qx - uy * h)} ${f1(qy + ux * h)}L${f1(qx + uy * h)} ${f1(qy - ux * h)}Z"/>`; };
    if (o.dim) return line('e-dim');
    if (o.path) return line('e-path', 0, 5) + head('ah-path');
    const tiles = o.tiles !== false;
    switch (type) {
      case 'link': out = line('e-link' + (o.foc ? ' foc' : ''), 0, o.foc ? 5 : 0) + (o.foc ? head('ah-link') : ''); break;
      case 'sim': out = line('e-sim'); break;
      case 'q': out = line('e-q') + (tiles ? G.tile(mx, my, 'q') : ''); break;
      case 'cite': out = line('e-cite') + (tiles ? G.tile(bx - ux * 14, by - uy * 14, 'cite') : ''); break;
      case 'sup': out = line('e-sup' + (o.prop ? ' e-prop' : ''), 0, 5) + head('ah-sup' + (o.prop ? ' ah-prop' : '')) + (o.prop && tiles ? G.tile(mx, my, '+', { prop: true }) : ''); break;
      case 'elab': out = line('e-elab', 0, 5) + head('ah-elab'); break;
      case 'tag': out = line('e-tag') + (tiles ? G.tile(mx, my, 'tag') : ''); break;
      case 'contra': out = line('e-contra', 1.75) + line('e-contra', -1.75) + (tiles ? G.tile(mx, my, 'contra', { count: o.count }) : ''); break;
      case 'agg': out = line('e-agg'); break;
      case 'all': out = line('e-all'); break;
    }
    if (o.multi) out += G.pill(ax + (bx - ax) * 0.3, ay + (by - ay) * 0.3, o.multi);
    return out;
  };
  G.node = (x, y, r, cls = '') => `<circle class="n ${cls}" cx="${f1(x)}" cy="${f1(y)}" r="${r}"/>`;
  // label around a node; pos r|l|t|b|ra (right-above)
  G.lab = (x, y, r, text, pos = 'r', cls = '', max = 28) => {
    const t = esc(G.trunc(text, max)); let ax = x, ay = y + 4, an = 'start';
    if (pos === 'r') ax = x + r + 6; else if (pos === 'l') { ax = x - r - 6; an = 'end'; }
    else if (pos === 't') { ay = y - r - 7; an = 'middle'; } else if (pos === 'b') { ay = y + r + 15; an = 'middle'; }
    else if (pos === 'ra') { ax = x + r + 4; ay = y - r + 1; } else if (pos === 'la') { ax = x - r - 4; ay = y - r + 1; an = 'end'; }
    else if (pos === 'rb') { ax = x + r + 4; ay = y + r + 9; }
    return `<text class="lb ${cls}" x="${f1(ax)}" y="${f1(ay)}" text-anchor="${an}">${t}</text>`;
  };
  G.svg = (w, h, body, extra = '') => `<svg class="g" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" ${extra}>${body}</svg>`;
  // line sample for chips and table cells
  G.smp = type => {
    const w = (type === 'q' || type === 'cite' || type === 'tag' || type === 'contra' || type === 'prop') ? 30 : 20; let b = '';
    if (type === 'q' || type === 'tag') b = G.edge(type, 0, 7, 30, 7).replace(/translate\(([\d.]+) ([\d.]+)\)/, 'translate(15 7) scale(.82)');
    else if (type === 'cite') b = G.edge('cite', 0, 7, 30, 7).replace(/translate\(([\d.]+) ([\d.]+)\)/, 'translate(21 7) scale(.82)');
    else if (type === 'contra') b = G.edge('contra', 0, 7, 30, 7).replace(/translate\(([\d.]+) ([\d.]+)\)/, 'translate(15 7) scale(.66)');
    else if (type === 'prop') b = G.edge('sup', 0, 7, 30, 7, { prop: true }).replace(/translate\(([\d.]+) ([\d.]+)\)/, 'translate(13 7) scale(.8)');
    else b = G.edge(type, 1, 7, 19, 7, { foc: type === 'link' });
    return `<svg class="g" width="${w}" height="14" viewBox="0 0 ${w} 14" aria-hidden="true">${b}</svg>`;
  };
  G.pg = () => `<svg class="g" width="18" height="18" viewBox="0 0 18 18" aria-hidden="true"><rect x="1.5" y="1.5" width="15" height="15" rx="5" class="tile tile-prop"/><text class="tt" x="9" y="13">+</text></svg>`;
  G.REL = [['link', 'Links'], ['sim', 'Similar'], ['q', 'Same question'], ['cite', 'Cites'], ['tag', 'Tags'], ['sup', 'Backs up'], ['elab', 'Expands on'], ['contra', 'Pulls against']];
  G.relName = { prop: 'backs up · proposed', link: 'links to', linkin: 'linked from', sim: 'similar', q: 'asks the same question', cite: 'cites', bothcite: 'both cite', tag: 'shares tag', sup: 'backs up', elab: 'expands on', contra: 'pulls against' };

  // ---------- the compass (local graph): deterministic, no physics ----------
  // items in angle order per sector; {sec:'W'|'E'|'N'|'S', label, type, into?:bool, fold?:n, sel?:bool, r?}
  G.compass = (o) => {
    const { w, h, items } = o, cx = o.cx ?? w / 2, cy = o.cy ?? h / 2, ring = o.ring ?? 72, cw = o.cw ?? 6.0;
    const base = { E: 0, S: 90, W: 180, N: 270 }, step = Object.assign({ W: 34, E: 34, N: 34, S: 24 }, o.step || {});
    let edges = '', nodes = '', labels = '';
    for (const sec of ['W', 'E', 'N', 'S']) {
      const list = items.filter(i => i.sec === sec), n = list.length;
      list.forEach((it, i) => {
        const a = (sec === 'W' ? base.W + i * step.W : sec === 'E' ? base.E - i * step.E : base[sec] + (i - (n - 1) / 2) * step[sec]) * Math.PI / 180, x = cx + ring * Math.cos(a), y = cy + ring * Math.sin(a);
        const r = it.fold ? 10 : (it.r ?? 6);
        if (it.fold) { edges += G.edge('link', cx, cy, x, y, { r1: 12, r2: r }); nodes += G.node(x, y, r, 'fold') + `<text class="cn" x="${f1(x)}" y="${f1(y + 3.8)}" style="font-size:10px">+${it.fold}</text>`; return; }
        const into = it.into; // arrow points at the centre
        edges += into ? G.edge(it.type, x, y, cx, cy, { r1: r, r2: 12, foc: true, prop: it.prop }) : G.edge(it.type, cx, cy, x, y, { r1: 12, r2: r, foc: true, prop: it.prop });
        nodes += G.node(x, y, r) + (it.sel ? `<circle class="kf" cx="${f1(x)}" cy="${f1(y)}" r="${r + 4}"/>` : '');
        const deg = ((a * 180 / Math.PI) % 360 + 360) % 360; let lx, ly, an, avail, lines = 1;
        if (o.weBelow && (sec === 'W' || sec === 'E')) { lines = 2; avail = 108; an = sec === 'W' ? 'start' : 'end'; lx = sec === 'W' ? Math.max(18, x - 44) : Math.min(w - 18, x + 44); ly = i === 0 ? y + r + 19 : y - r - 17; }
        else if (sec === 'W') { lx = x - r - 7; an = 'end'; avail = lx - (o.padL ?? 16); lines = 2; ly = y; }
        else if (sec === 'E') { lx = x + r + 7; an = 'start'; avail = w - lx - (o.padR ?? 16); lines = 2; ly = y; }
        else if (sec === 'N') { if (n === 1 || i >= n / 2) { lx = x + r + 7; an = 'start'; avail = w - lx - 8; } else { lx = x - r - 7; an = 'end'; avail = lx - 8; } ly = y; }
        else { // S
          const off = deg - 90; // + = left of axis
          if (Math.abs(off) < (o.belowWithin ?? 14)) { ly = y + r + 14; if (n % 2 === 1 && Math.abs(off) < 1) { lx = x; an = 'middle'; avail = 200; } else if (off > 0) { lx = x + 5; an = 'end'; avail = lx - 8; } else { lx = x - 5; an = 'start'; avail = w - lx - 8; } ly -= 4; }
          else if (off > 0) { lx = x - r - 6; an = 'end'; avail = lx - (o.padL ?? 16); ly = y; } else { lx = x + r + 6; an = 'start'; avail = w - lx - (o.padR ?? 16); ly = y; }
        }
        const maxc = Math.max(6, Math.floor(avail / cw)), ls = lines === 2 ? G.wrap(it.label, Math.min(maxc, 16), 2) : [G.trunc(it.label, Math.min(maxc, 28))];
        const y0 = ly + 4 - (ls.length - 1) * 6.5;
        labels += `<text class="lb sm${it.sel ? ' b' : ''}" text-anchor="${an}">${ls.map((l, k) => `<tspan x="${f1(lx)}" y="${f1(y0 + k * 13)}">${esc(l)}</tspan>`).join('')}</text>`;
      });
    }
    let axis = '';
    if (o.axis !== false) axis = `<text class="ax" x="${f1(cx)}" y="11">asks</text><text class="ax" x="${f1(cx)}" y="${h - 5}">context</text><text class="ax" transform="translate(10 ${f1(cy)}) rotate(-90)">agrees</text><text class="ax" transform="translate(${w - 5} ${f1(cy)}) rotate(-90)">pulls against</text>`;
    const centre = G.node(cx, cy, 12, 'cur') + (o.centreLabel ? `<text class="lb sm b" x="${f1(cx)}" y="${f1(cy - 19)}" text-anchor="middle">${esc(o.centreLabel)}</text>` : '');
    return G.svg(w, h, axis + edges + nodes + centre + labels, 'role="img" aria-label="Local graph: agreement west, tension east, same question north, context south"');
  };
  G.essayItems = (sel, o = {}) => [
    { sec: 'W', label: 'Shoup — The High Cost of Free Parking', type: 'sup', into: true, r: 7 },
    { sec: 'W', label: 'Kerb pricing, a sketch', type: 'elab', into: true },
    ...(o.prop ? [{ sec: 'W', label: 'Minimum lot sizes are the same trick', type: 'sup', prop: true, r: 5 }] : []),
    { sec: 'E', label: 'Flat hunt — shortlist', type: 'contra', r: 7, sel: sel === 'FH' },
    { sec: 'N', label: 'Newsletter ideas, winter', type: 'q', r: 7 },
    { sec: 'S', fold: 3 },
    { sec: 'S', label: 'Permit lottery, how it works', type: 'sim', r: 5 },
    { sec: 'S', label: 'Buffalo after the minimums', type: 'link' },
    { sec: 'S', label: 'Jacobs — Death and Life of Great American Cities', type: 'sim', r: 7 },
    { sec: 'S', label: 'Checklist before publishing', type: 'link', into: true, r: 5 },
    ...(o.prop ? [] : [{ sec: 'S', label: 'Minimum lot sizes are the same trick', type: 'sim', r: 5 }]),
  ];
})(G);

// ---------- part c ----------
(function(G){
  const f1 = G.f1, esc = G.esc;
  // ---------- the 412-note demo library: one persistent layout, many cameras ----------
  G.AREAS = [
    { id: 'P', name: 'Parking reform', kw: 'parking · kerb · mandates', n: 46, x: 0, y: 0, R: 190 },
    { id: 'F', name: 'Flat hunt', kw: 'flat · rent · viewing', n: 21, x: 520, y: 60, R: 125, hub: [20, -10] },
    { id: 'N', name: 'Newsletter ideas, winter', kw: 'newsletter · draft · readers', n: 34, x: 40, y: -430, R: 160, hub: [0, 60] },
    { id: 'B', name: 'In defence of boring software', kw: 'software · tools · boring', n: 52, x: 600, y: -470, R: 200, hub: [-40, 110] },
    { id: 'H', name: 'Why I quit tracking habits', kw: 'habits · tracking · streaks', n: 38, x: 940, y: -80, R: 170, hub: [-110, -40] },
    { id: 'W', name: 'Weekly review', kw: 'week · review · next', n: 88, x: -560, y: -330, R: 260 },
    { id: 'C', name: 'Cheap talk and costly signals', kw: 'signals · trust · cost', n: 29, x: -520, y: 330, R: 150 },
    { id: 'R', name: 'Reading list, 2026', kw: 'read · book · notes', n: 27, x: 150, y: 460, R: 145 },
    { id: 'T', name: 'Tax return checklist', kw: 'tax · receipts · forms', n: 14, x: 700, y: 470, R: 105 },
  ];
  G.NAMED = {
    E: { a: 'P', x: 80, y: 20, name: 'Stop making cities build parking', lp: 'ra' },
    S: { a: 'P', x: 150, y: -120, name: 'Shoup — The High Cost of Free Parking', lp: 'r' },
    K: { a: 'P', x: -60, y: 115, name: 'Kerb pricing, a sketch', lp: 'b' },
    Bf: { a: 'P', x: 20, y: 150, name: 'Buffalo after the minimums', lp: 'b' },
    J: { a: 'P', x: -120, y: -85, name: 'Jacobs — Death and Life of Great American Cities', lp: 't' },
    M: { a: 'R', x: 230, y: 400, name: 'Minimum lot sizes are the same trick', lp: 'l' },
    FH: { a: 'F', x: 425, y: 40, name: 'Flat hunt — shortlist', lp: 'b' },
    PL: { a: 'F', x: 500, y: 120, name: 'Permit lottery, how it works', lp: 't' },
    CL: { a: 'N', x: -35, y: -320, name: 'Checklist before publishing', lp: 'l' },
  };
  G.world412 = () => {
    if (G._w) return G._w;
    const rnd = G.rng(412), nodes = [], edges = [], key = new Set();
    const add = (a, b, type, o = {}) => { const k = a < b ? a + '-' + b : b + '-' + a; if (key.has(k + type)) return; key.add(k + type); edges.push({ a, b, type, ...o }); };
    const idx = {};
    for (const [id, d] of Object.entries(G.NAMED)) { idx[id] = nodes.length; nodes.push({ id, x: d.x, y: d.y, area: d.a, name: d.name, lp: d.lp, named: true }); }
    for (const A of G.AREAS) {
      const hx = A.x + (A.hub ? A.hub[0] : (A.id === 'P' ? -10 : 0)), hy = A.y + (A.hub ? A.hub[1] : (A.id === 'P' ? 5 : 0));
      idx['hub' + A.id] = nodes.length; nodes.push({ id: 'hub' + A.id, x: hx, y: hy, area: A.id, hub: true, name: A.name });
      const fixed = nodes.filter(n => n.area === A.id); const phase = rnd() * 6.28;
      let made = 0;
      for (let i = 0; made < A.n - fixed.length && i < A.n * 3; i++) {
        const r = A.R * 0.93 * Math.sqrt(((i % A.n) + 0.6) / A.n), th = i * 2.39996 + phase + (i >= A.n ? 0.6 : 0);
        const x = A.x + r * Math.cos(th) + (rnd() - 0.5) * 12, y = A.y + r * Math.sin(th) + (rnd() - 0.5) * 12;
        if (nodes.some(n => n.area === A.id && Math.hypot(n.x - x, n.y - y) < (n.named || n.hub ? 40 : 24))) continue;
        nodes.push({ x, y, area: A.id }); made++;
      }
    }
    // links inside an area: each note to its nearest neighbour, sometimes the second; the hub to a few more
    for (const A of G.AREAS) {
      const ids = nodes.map((n, i) => i).filter(i => nodes[i].area === A.id && nodes[i].id !== 'E');
      for (const i of ids) {
        const near = ids.filter(j => j !== i).map(j => [Math.hypot(nodes[i].x - nodes[j].x, nodes[i].y - nodes[j].y), j]).sort((p, q) => p[0] - q[0]);
        const k = nodes[i].hub ? 5 : (rnd() < 0.38 ? 2 : 1);
        for (let t = 0; t < k && t < near.length; t++) add(i, near[t][1], 'link');
      }
    }
    const N = id => idx[id];
    [['S', 'E', 'sup', { multi: 3 }], ['K', 'E', 'elab', { multi: 2 }], ['E', 'Bf', 'link'], ['E', 'J', 'sim'], ['E', 'M', 'sim'], ['E', 'PL', 'sim'], ['E', 'FH', 'contra'], ['E', 'hubN', 'q', { multi: 2 }], ['CL', 'E', 'link'],
     ['K', 'S', 'cite'], ['Bf', 'S', 'cite'], ['K', 'PL', 'contra'], ['hubB', 'hubH', 'contra'], ['FH', 'PL', 'link'], ['S', 'FH', 'sim']].forEach(([a, b, t, o]) => add(N(a), N(b), t, { named: true, ...(o || {}) }));
    // a few links between areas
    [['P', 'N', 2], ['P', 'R', 3], ['P', 'F', 2], ['N', 'B', 2], ['N', 'W', 3], ['W', 'C', 2], ['F', 'T', 1], ['B', 'H', 3], ['P', 'C', 1], ['R', 'T', 1], ['F', 'H', 1], ['P', 'W', 2], ['C', 'R', 1]].forEach(([a, b, k]) => {
      const A = nodes.map((n, i) => i).filter(i => nodes[i].area === a && !nodes[i].named), B = nodes.map((n, i) => i).filter(i => nodes[i].area === b && !nodes[i].named);
      const pairs = []; for (const i of A) for (const j of B) pairs.push([Math.hypot(nodes[i].x - nodes[j].x, nodes[i].y - nodes[j].y), i, j]);
      pairs.sort((p, q) => p[0] - q[0]); const used = new Set(); let c = 0;
      for (const [, i, j] of pairs) { if (c >= k) break; if (used.has(i) || used.has(j)) continue; used.add(i); used.add(j); add(i, j, 'link', { inter: [a, b] }); c++; }
    });
    nodes.forEach(n => n.deg = 0); edges.forEach(e => { nodes[e.a].deg += e.multi || 1; nodes[e.b].deg += e.multi || 1; });
    nodes.forEach(n => n.r = n.id === 'E' ? 12 : Math.max(3, Math.min(9, Math.round((1.6 + 1.55 * Math.sqrt(n.deg)) * 2) / 2)));
    return G._w = { nodes, edges, idx };
  };
  G.stats412 = () => { const w = G.world412(); const c = {}; w.edges.forEach(e => c[e.type] = (c[e.type] || 0) + (e.multi || 1)); return { edges: w.edges.reduce((s, e) => s + (e.multi || 1), 0), by: c, nodes: w.nodes.length }; };
  // camera: {s, cx, cy}; mode: fit | focus | tension | path | index
  G.graph412 = (o) => {
    const W = G.world412(), { w, h, s, cx, cy, mode } = o, X = x => (x - cx) * s + w / 2, Y = y => (y - cy) * s + h / 2;
    const E = W.idx.E, nb = new Set([E]); W.edges.forEach(e => { if (e.type === 'sim' && !(e.a === E || e.b === E)) return; if (e.a === E) nb.add(e.b); if (e.b === E) nb.add(e.a); });
    const ten = new Set(); W.edges.forEach(e => { if (e.type === 'contra') { ten.add(e.a); ten.add(e.b); } });
    const pathN = ['E', 'S', 'FH'].map(k => W.idx[k]), onPath = new Set(pathN);
    const vis = n => { const x = X(n.x), y = Y(n.y); return x > -30 && x < w + 30 && y > -30 && y < h + 30; };
    const open = o.discs ? new Set(o.open || []) : null, isDisc = a => open && !open.has(a);
    const AR = Object.fromEntries(G.AREAS.map(a => [a.id, a])), dr = a => Math.max(15, 3.3 * Math.sqrt(a.n)) * (o.dk ?? 1);
    const rs = n => n.id === 'E' ? (o.er ?? 12) : (s < 0.7 ? Math.max(2.5, n.r * 0.78) : n.r);
    let eLo = '', eHi = '', nLo = '', nHi = '', lab = '', areas = '';
    // areas drawn as discs at far zoom
    if (open) {
      const agg = {}; W.edges.forEach(e => { const a = W.nodes[e.a].area, b = W.nodes[e.b].area; if (a === b) return; const k = [a, b].sort().join(); (agg[k] ||= { n: 0, c: 0, a, b }); if (e.type === 'contra') agg[k].c++; else if (e.type !== 'sim') agg[k].n++; });
      for (const g of Object.values(agg)) {
        const A = AR[g.a], B = AR[g.b], ra = isDisc(g.a) ? dr(A) : A.R * s, rb = isDisc(g.b) ? dr(B) : B.R * s;
        if (g.n && !(open.has(g.a) && open.has(g.b))) eLo += G.edge('agg', X(A.x), Y(A.y), X(B.x), Y(B.y), { r1: ra, r2: rb, sw: Math.min(3, g.n) });
        if (g.c && (isDisc(g.a) && isDisc(g.b))) eHi += G.edge('contra', X(A.x), Y(A.y), X(B.x), Y(B.y), { r1: ra, r2: rb, count: g.c });
      }
      for (const A of G.AREAS) if (isDisc(A.id)) { const r = dr(A); areas += `<circle class="area" cx="${f1(X(A.x))}" cy="${f1(Y(A.y))}" r="${f1(r)}"/><text class="cn" x="${f1(X(A.x))}" y="${f1(Y(A.y) + 4)}">${A.n}</text>`; }
        else areas += `<circle class="open" cx="${f1(X(A.x))}" cy="${f1(Y(A.y))}" r="${f1(A.R * s + 6)}"/>`;
    }
    for (const e of W.edges) {
      const a = W.nodes[e.a], b = W.nodes[e.b]; if (!vis(a) && !vis(b)) continue;
      const da = isDisc(a.area), db = isDisc(b.area);
      if (open && (da || db)) { // only the tension of an opened area's note reaches a collapsed area
        if (e.type === 'contra' && da !== db) { const inn = da ? b : a, out = AR[da ? a.area : b.area]; eHi += G.edge('contra', X(inn.x), Y(inn.y), X(out.x), Y(out.y), { r1: rs(inn), r2: dr(out) }); }
        continue;
      }
      const x1 = X(a.x), y1 = Y(a.y), x2 = X(b.x), y2 = Y(b.y), base = { r1: rs(a), r2: rs(b) };
      if (e.type === 'sim' && !(mode === 'focus' && (e.a === E || e.b === E))) continue; // similar is never drawn globally
      if (mode === 'index' && (e.type === 'q')) continue;
      if (mode === 'tension') { if (e.type === 'contra') eHi += G.edge('contra', x1, y1, x2, y2, base); continue; }
      if (mode === 'path') { eLo += G.edge(e.type, x1, y1, x2, y2, { ...base, dim: true }); continue; }
      if (mode === 'focus') {
        if (e.a === E || e.b === E) { const rev = e.b === E; const other = W.nodes[rev ? e.a : e.b].id; const pr = !!o.prop && o.prop === other; eHi += G.edge(pr ? 'sup' : e.type, x1, y1, x2, y2, { ...base, foc: true, multi: e.multi, prop: pr, hot: o.hot && o.hot === other }); }
        else eLo += G.edge(e.type, x1, y1, x2, y2, { ...base, dim: true });
        continue;
      }
      if (e.type === 'contra') eHi += G.edge('contra', x1, y1, x2, y2, base);
      else eLo += G.edge('link', x1, y1, x2, y2, base);
    }
    if (mode === 'path') for (let i = 0; i + 1 < pathN.length; i++) { const a = W.nodes[pathN[i]], b = W.nodes[pathN[i + 1]]; eHi += G.edge('link', X(a.x), Y(a.y), X(b.x), Y(b.y), { r1: i ? 7 : 12, r2: 7, path: true }); }
    const lp = Object.assign({}, o.lp || {});
    for (const n of W.nodes) {
      if (!vis(n) || isDisc(n.area)) continue; const x = X(n.x), y = Y(n.y); let cls = '', r = rs(n), hi = false, label = null, lcls = '';
      if (n.id === 'E') { cls = 'cur'; hi = true; if (o.elabel !== false) { label = n.name; lcls = 'b'; } }
      else if (mode === 'focus') { if (nb.has(W.nodes.indexOf(n))) { hi = true; if (!n.hub) label = n.name; } else cls = 'dim'; }
      else if (mode === 'tension') { if (ten.has(W.nodes.indexOf(n))) { hi = true; if (!n.hub) label = n.name; } else cls = 'dim'; }
      else if (mode === 'path') { if (onPath.has(W.nodes.indexOf(n))) { hi = true; cls = 'onpath'; r = 7; label = n.name; lcls = 'b'; } else cls = 'dim'; }
      (hi ? (nHi += G.node(x, y, r, cls)) : (nLo += G.node(x, y, r, cls)));
      if (label) lab += G.lab(x, y, r, label, lp[n.id] || n.lp || 'r', lcls, n.id === 'E' ? 40 : 28);
    }
    if (o.areasOn !== false) for (const A of G.AREAS) {
      const hubn = W.nodes[W.idx['hub' + A.id]]; let x = X(hubn.x), y = Y(hubn.y) + rs(hubn) + 17; const disc = isDisc(A.id);
      if (disc) { x = X(A.x); y = Y(A.y) + dr(A) + 17; }
      if (o.alp && o.alp[A.id]) { x += o.alp[A.id][0]; y += o.alp[A.id][1]; }
      if (x < -60 || x > w + 60 || y < 0 || y > h + 10) continue;
      const strong = mode === 'fit' || mode === 'index' || !mode || (mode === 'focus' && (A.id === 'P' || A.id === 'N')) || (mode === 'tension' && 'BH'.includes(A.id));
      const nm = o.amax ? G.trunc(A.name, o.amax) : A.name; const half = nm.length * 3.7 + 8; x = Math.max(half, Math.min(w - half, x));
      lab += `<text class="la${strong ? '' : ' dim'}" x="${f1(x)}" y="${f1(y)}">${esc(nm)}</text>` + ((o.kw ?? (mode === 'fit')) || (o.kwFor || '').includes(A.id) ? `<text class="kw" x="${f1(x)}" y="${f1(y + 15)}">${esc(A.kw)}</text>` : '');
    }
    return G.svg(w, h, areas + eLo + nLo + eHi + nHi + lab + (o.over || ''), 'role="img" aria-label="Graph of notes"');
  };

  // ---------- 2,000 notes at fit zoom: areas only (the hairball guard) ----------
  G.A2K = [
    ['Rust notes', 'borrow · trait · lifetime', 93], ['SQLite is enough', 'sqlite · wal · backup', 37], ['Local-first reading', 'sync · crdt · offline', 45], ['Text editors I gave up on', 'editor · modal · config', 29], ['In defence of boring software', 'software · tools · boring', 66], ['Postmortems', 'incident · timeline · cause', 48], ['One-on-ones', 'feedback · 1:1 · growth', 86], ['Interview questions I like', 'interview · hire · signal', 22],
    ['Home network', 'router · vlan · backup', 27], ['Talks to give', 'talk · slides · demo', 19], ['Writing advice I keep', 'draft · cut · verbs', 54], ['Newsletter ideas, winter', 'newsletter · draft · readers', 41], ['Why I quit tracking habits', 'habits · tracking · streaks', 44], ['Cheap talk and costly signals', 'signals · trust · cost', 35], ['Decision journal', 'decision · odds · outcome', 77], ['Stoics, sceptically', 'stoic · control · fate', 23],
    ['Bike maintenance', 'chain · brake · torque', 21], ['Bus lanes, the cheap fix', 'bus · lanes · minutes', 39], ['Zoning is a housing tax', 'zoning · lots · height', 47], null, null, ['Flat hunt', 'flat · rent · viewing', 24], ['Moving checklist', 'boxes · movers · deposit', 16], ['Money rules', 'index · fees · savings', 34],
    ['Marathon block, spring', 'km · tempo · long run', 74], ['What Jacobs got wrong', 'street · eyes · blocks', 28], ['Rent control, both sides', 'rent · control · supply', 33], null, null, ['Essay graveyard', 'draft · abandoned · why', 26], ['Tax return checklist', 'tax · receipts · forms', 18], ['Pension, finally sorted', 'pension · employer · fund', 15],
    ['Sleep, what actually worked', 'sleep · caffeine · light', 31], ['Weekly review', 'week · review · next', 212], ['Reading list, 2026', 'read · book · notes', 52], ['Books, history', 'empire · trade · war', 49], ['Books, fiction', 'novel · ending · voice', 68], ['Japan trip', 'train · Kyoto · ryokan', 57], ['Languages: Japanese', 'kanji · grammar · anki', 64], ['Parenting notes', 'bedtime · school · screen', 59],
    null, null, ['Garden plan', 'beds · tomatoes · frost', 42], ['Sourdough log', 'starter · hydration · crumb', 61], ['Recipes that work', 'roast · sauce · weeknight', 83], ['Photography, film', 'film · exposure · scans', 36], null, null,
  ];
  G.graph2000 = ({ w, h }) => {
    const rnd = G.rng(2014), cols = 8, rows = 6, cw = (w - 40) / cols, ch = (h - 60) / rows, cells = [];
    G.A2K.forEach((a, i) => { if (!a) return; const c = i % cols, r = (i / cols) | 0; cells.push({ name: a[0], kw: a[1], n: a[2], c, r, x: 20 + cw * (c + 0.5) + (rnd() - 0.5) * 22, y: 26 + ch * (r + 0.42) + (rnd() - 0.5) * 30, rad: 3.3 * Math.sqrt(a[2]) }); });
    const P = { name: 'Parking reform', kw: 'parking · kerb · mandates', n: 58, x: 20 + cw * 4, y: 26 + ch * 3 - 6, rad: 118, open: true, c: 3.5, r: 2.5 };
    const by = n => cells.find(c => c.name === n);
    let e = '', hi = '', d = '', lab = '';
    // aggregated links between neighbouring areas: one line per pair, 1 to 3 px by count
    for (let i = 0; i < cells.length; i++) for (let j = i + 1; j < cells.length; j++) {
      const a = cells[i], b = cells[j], dc = Math.abs(a.c - b.c), drr = Math.abs(a.r - b.r); if (dc > 1 || drr > 1) continue; if (dc === 1 && drr === 1 && (b.c - a.c) * (b.r - a.r) < 0) continue;
      if ((a.name === 'In defence of boring software' && b.name === 'Why I quit tracking habits')) continue;
      const p = dc === 1 && drr === 0 ? 0.55 : (dc === 0 ? 0.2 : 0.24); if (rnd() > p) continue;
      e += G.edge('agg', a.x, a.y, b.x, b.y, { r1: a.rad, r2: b.rad, sw: 1 + Math.floor(rnd() * rnd() * 3.2) });
    }
    [['Newsletter ideas, winter', 3], ['Why I quit tracking habits', 1], ['Zoning is a housing tax', 3], ['Rent control, both sides', 2], ['Essay graveyard', 1], ['Books, history', 1], ['What Jacobs got wrong', 2], ['Bus lanes, the cheap fix', 1]].forEach(([n, k]) => { const b = by(n); e += G.edge('agg', P.x, P.y, b.x, b.y, { r1: P.rad + 4, r2: b.rad, sw: k }); });
    const fh = by('Flat hunt'), bs = by('In defence of boring software'), hb = by('Why I quit tracking habits');
    hi += G.edge('contra', bs.x, bs.y, hb.x, hb.y, { r1: bs.rad, r2: hb.rad, count: 2 });
    for (const c of cells) {
      d += `<circle class="area" cx="${f1(c.x)}" cy="${f1(c.y)}" r="${f1(c.rad)}"/><text class="cn" x="${f1(c.x)}" y="${f1(c.y + 4)}">${c.n}</text>`;
      const up = c.name === 'In defence of boring software', kw2 = c.kw.split(' · ').slice(0, 2).join(' · '), ls = up ? [c.name] : G.wrap(c.name, 17, 2);
      lab += `<text class="la">${ls.map((l, k) => `<tspan x="${f1(c.x)}" y="${f1((up ? c.y - c.rad - 9 : c.y + c.rad + 17) + k * 15)}">${esc(l)}</tspan>`).join('')}</text>` + (c.n >= 40 && !up && ls.length === 1 && kw2.length <= 19 ? `<text class="kw" x="${f1(c.x)}" y="${f1(c.y + c.rad + 31)}">${esc(kw2)}</text>` : '');
    }
    // the current note's area, opened in place
    const pts = [], hub = { x: P.x - 14, y: P.y + 2, r: 8 }, E = { x: P.x + 58, y: P.y - 44, r: 12 }, named = [hub, E];
    for (let i = 0; pts.length < 56 && i < 200; i++) { const r = P.rad * 0.93 * Math.sqrt((i % 58 + 0.6) / 58), th = i * 2.39996 + 1.1; const x = P.x + r * Math.cos(th) + (rnd() - 0.5) * 8, y = P.y + r * Math.sin(th) + (rnd() - 0.5) * 8; if ([...named, ...pts].some(q => Math.hypot(q.x - x, q.y - y) < (q.r >= 8 ? 30 : 15))) continue; pts.push({ x, y, r: 2.5 + (rnd() < 0.2 ? 1.5 : 0) + (rnd() < 0.08 ? 1.5 : 0) }); }
    let inner = `<circle class="open" cx="${f1(P.x)}" cy="${f1(P.y)}" r="${P.rad + 4}"/>`;
    const all = [hub, ...pts];
    all.forEach((p, i) => { const near = all.map((q, j) => [Math.hypot(p.x - q.x, p.y - q.y), j]).filter(q => q[1] !== i).sort((a, b) => a[0] - b[0]); for (let t = 0; t < (i === 0 ? 5 : 1); t++) inner += G.edge('link', p.x, p.y, all[near[t][1]].x, all[near[t][1]].y, { r1: p.r, r2: all[near[t][1]].r }); });
    const nn = [...pts].map(p => [Math.hypot(p.x - E.x, p.y - E.y), p]).sort((a, b) => a[0] - b[0]).slice(0, 4);
    nn.forEach(([, p]) => inner += G.edge('link', E.x, E.y, p.x, p.y, { r1: 12, r2: p.r }));
    hi += G.edge('contra', E.x, E.y, fh.x, fh.y, { r1: 12, r2: fh.rad, count: 3 });
    inner += pts.map(p => G.node(p.x, p.y, p.r)).join('') + G.node(hub.x, hub.y, hub.r);
    lab += `<text class="la" x="${f1(hub.x)}" y="${f1(hub.y + 25)}">Parking reform</text><text class="kw" x="${f1(hub.x)}" y="${f1(hub.y + 39)}">${P.kw}</text><text class="cn" x="${f1(P.x)}" y="${f1(P.y + P.rad + 20)}" style="stroke:var(--g-bg)">58 notes</text>`;
    const cur = G.node(E.x, E.y, 12, 'cur') + G.lab(E.x, E.y, 12, 'Stop making cities build parking', 'b', 'b', 40);
    return G.svg(w, h, e + d + inner + hi + cur + lab, 'role="img" aria-label="Graph of 2,014 notes in 41 areas"');
  };

  // ---------- 10 notes: everything fits, every edge style appears ----------
  // s, dx and lp refit it to a narrower pane; loose, looseTitle and aria let the sparse-library frames reuse it
  G.graph10 = ({ w, h, s = 1, dx = -10, lp = {}, loose = ['Meyer St viewing, questions', 'Books to reread', 'Untitled, 3 Dec'], looseTitle = 'Loose notes', aria = 'Graph of 10 notes', lmax = 28 }) => {
    const cx = w / 2 + dx, cy = h / 2 - 70;
    const N = { E: [0, 0, 12, 'Stop making cities build parking', 'ra'], NL: [20, -270, 7, 'Newsletter ideas, winter', 'r'], FH: [330, 40, 7, 'Flat hunt — shortlist', 'r'], PL: [40, 290, 6, 'Permit lottery, how it works', 'b'], J: [380, 230, 5, 'Jacobs — Death and Life of Great American Cities', 'r'], S: [-310, -110, 8, 'Shoup — The High Cost of Free Parking', 'l'], K: [-190, 130, 6, 'Kerb pricing, a sketch', 'l'] };
    const P = k => [cx + N[k][0] * s, cy + N[k][1] * s, N[k][2]];
    const ed = (t, a, b, o = {}) => { const [x1, y1, r1] = P(a), [x2, y2, r2] = P(b); return G.edge(t, x1, y1, x2, y2, { r1, r2, foc: true, ...o }); };
    let e = ed('sup', 'S', 'E', { multi: 3 }) + ed('elab', 'K', 'E') + ed('contra', 'E', 'FH') + ed('q', 'E', 'NL') + ed('sim', 'E', 'PL') + ed('link', 'PL', 'J')
      + ed('link', 'NL', 'FH') + ed('tag', 'FH', 'J') + ed('link', 'FH', 'PL') + ed('link', 'NL', 'S') + ed('cite', 'K', 'S') + ed('sim', 'K', 'PL');
    let n = '', l = '';
    for (const k of Object.keys(N)) { const [x, y, r] = P(k); n += G.node(x, y, r, k === 'E' ? 'cur' : ''); l += G.lab(x, y, r, N[k][3], lp[k] || N[k][4], k === 'E' ? 'b' : '', lmax); }
    // loose notes read as a list along the bottom edge
    const ly = h - 96;
    let lo = `<text class="kw" x="72" y="${ly - 26}" style="text-anchor:start">${looseTitle}</text><path class="e e-dim" d="M72 ${ly - 16}H${w - 72}"/>`;
    loose.forEach((t, i) => { const x = 80 + i * 250; lo += G.node(x, ly + 8, 5, 'loose') + G.lab(x, ly + 8, 5, t, 'r'); });
    return G.svg(w, h, e + n + l + lo, `role="img" aria-label="${aria}"`);
  };
})(G);

// ---------- part d ----------
(function(G){
  const ic = G.ic, kbd = G.kbd, esc = G.esc;
  G.frames = [];
  const frame = (id, title, desc, html, alt) => G.frames.push({ id, title, desc, html, alt });
  const kg = (k = 'contra') => `<span class="kg k-${k}"><svg class="i" aria-hidden="true"><use href="#k-${k}"/></svg></span>`;
  G.kg = kg;
  // ---------- desktop chrome ----------
  const VAULTS = {
    field: { files: '412 files', tree: [['d', 'Essays', 7], ['2a', 'Stop making cities build parking'], ['2', 'In defence of boring software'], ['2', 'Why I quit tracking habits'], ['d', 'Reading notes', 38], ['2', 'Shoup — The High Cost of Free Parking'], ['2', 'Jacobs — Death and Life of Great American Cities'], ['r', 'Life admin', 12], ['r', 'Journal', 214]], inbox: 3 },
    small: { files: '10 files', tree: [['d', 'Essays', 2], ['2a', 'Stop making cities build parking'], ['2', 'Kerb pricing, a sketch'], ['d', 'Reading notes', 2], ['2', 'Shoup — The High Cost of Free Parking'], ['2', 'Jacobs — Death and Life of Great American Cities'], ['d', 'Life admin', 3], ['2', 'Flat hunt — shortlist'], ['2', 'Permit lottery, how it works'], ['2', 'Meyer St viewing, questions']], inbox: 3, linked: ['Newsletter ideas, winter'], cxn: 7 },
    big: { files: '2,014 files', tree: [['d', 'Essays', 31], ['2a', 'Stop making cities build parking'], ['2', 'In defence of boring software'], ['2', 'Why I quit tracking habits'], ['d', 'Reading notes', 240], ['2', 'Shoup — The High Cost of Free Parking'], ['2', 'Jacobs — Death and Life of Great American Cities'], ['r', 'Life admin', 96], ['r', 'Work', 227], ['r', 'Journal', '1,420']], inbox: 0 },
    one: { files: '1 file', tree: [['d', 'Essays', 1], ['2a', 'Stop making cities build parking']], inbox: 0, bare: true },
  };
  G.sidebar = (v = 'field', o = {}) => { const V = VAULTS[v];
    return `<nav class="sb" aria-label="Notes">
  <div class="sb-top"><span class="wc"><i></i><i></i><i></i></span>${ic('i-sidebar')}</div>
  <div class="vault"><span class="logo"><svg class="mk" aria-hidden="true"><use href="#i-logo-s"/></svg></span>Field Notes${ic('i-chev-d')}</div>
  <div class="sb-search">${ic('i-search')}<span>Search or jump to…</span>${kbd('⌘K')}</div>
  <ul class="sb-list"><li class="sb-item">${ic('i-today')}<span class="t">Today</span></li><li class="sb-item">${ic('i-inbox')}<span class="t">Inbox</span>${V.inbox ? `<span class="n">${V.inbox}</span>` : ''}</li><li class="sb-item">${ic('i-pin')}<span class="t">Pinned</span></li><li class="sb-item${o.graph ? ' is-active' : ''}">${ic('i-graph')}<span class="t">Graph</span><span class="n" style="font-size:10px">⇧⌘G</span></li></ul>
  <div class="sb-label">Notes</div>
  <ul class="sb-list">${V.tree.map(([k, t, n]) => k[0] === '2' ? `<li class="sb-item lv2${k === '2a' && !o.graph ? ' is-active' : ''}"${k === '2a' && o.graph ? ' style="color:var(--ink);font-weight:650"' : ''}><span class="t">${t}</span></li>` : `<li class="sb-item">${ic(k === 'd' ? 'i-chev-d' : 'i-chev-r')}<span class="t">${t}</span><span class="n">${n}</span></li>`).join('')}</ul>
  ${V.bare ? '' : `<div class="sb-label">Linked here</div>
  <ul class="sb-list">${(o.linked || V.linked || ['Newsletter ideas, winter', 'Checklist before publishing']).map(t => `<li class="sb-item">${ic('i-link')}<span class="t">${t}</span></li>`).join('')}<li class="sb-item"${o.cx ? ' style="background:var(--paper-3);color:var(--ink)"' : ''}>${ic('i-graph')}<span class="t">Show all connections</span><span class="n">${o.cxn || V.cxn || 12}</span></li></ul>`}
  <div class="sb-foot"><span>~/Notes · ${V.files}</span><button class="btn btn--ghost btn--icon" aria-label="Settings">${ic('i-gear')}</button></div>
</nav>`; };
  G.chips = (o = {}) => { const off = o.off || [], na = o.na || [];
    return `<div class="fl" role="toolbar" aria-label="Relation types">${G.REL.map(([t, l], i) => `<span class="fchip${off.includes(t) ? ' is-off' : ''}${na.includes(t) ? ' is-na' : ''}">${G.smp(t)}${l}${o.keys === false ? '' : `<span class="kbd kh2">${i + 1}</span>`}</span>`).join('')}<span class="sp"></span>${o.right ?? `<span class="fchip${o.preset ? '' : ' is-off'}">${kg()}Only tensions${o.keys === false ? '' : kbd('T')}</span>`}</div>`; };
  G.graphTop = (o = {}) => `<header class="tb"><div class="crumb"><b>Graph</b></div>
      <button class="btn" style="margin-left:6px">${o.scope || 'All notes'} ${ic('i-chev-d')}</button>
      <div class="find">${ic('i-search')}<span>${o.find || 'Find a note'}</span>${kbd('/')}</div>
      <span class="mseg" role="tablist" aria-label="Layout"><span class="${o.layout === 'Table' || o.tens || o.prop ? '' : 'is-on'}">Links</span><span class="${o.layout === 'Table' ? 'is-on' : ''}">${ic('i-table')}Table</span></span>
      <div class="tb-right">${(o.p ?? 3) ? `<span class="tchip${o.prop ? ' is-on' : ''}">${G.pg()}Proposed <span class="num">${o.p ?? 3}</span></span>` : ''}<span class="tchip${o.tens ? ' is-on' : ''}">${kg()}Tensions <span class="num">${o.n ?? 3}</span></span><button class="btn btn--ghost btn--icon" aria-label="More">${ic('i-more')}</button></div></header>`;
  G.zoom = (lvl) => `${lvl ? `<span class="zlevel">${lvl}</span>` : ''}<div class="zoom" role="group" aria-label="Zoom"><span>${ic('i-plus')}</span><span>${ic('i-minus')}</span><span>${ic('i-fit')}</span></div>`;
  G.loose = n => `<span class="loosepill"><i></i>Loose notes <span class="num">${n}</span></span>`;
  G.st = (left, right = 'on this device') => `<footer class="st">${left.map(s => `<span>${s}</span>`).join('')}<span class="end"><span>${right}</span></span></footer>`;
  G.win = (id, theme, sb, main, o = {}) => `<div class="win ${o.cls || ''}" id="${id}" data-theme="${theme}">${sb}${main}</div>`;
  const graphMain = (top, chips, body, st, sp) => `<div class="main graphmain">${top}${chips}<div class="graphbody${sp ? ' has-sp' : ''}">${body}${sp || ''}</div>${st}</div>`;
  const CW = 1190, CH = 990, CWS = 850;

  // ---------- the connections list ----------
  // d: 'desk' | 'touch'; parts chosen by opts
  // the one proposal every frame tells: a relation Delu proposes, with two passages checked word for word and one line on why
  G.PROP = { other: 'Minimum lot sizes are the same trick', qa: 'A parking mandate is a tax nobody voted for, paid mostly by people who never use what it buys.', qb: 'A minimum lot size does to houses what a parking minimum does to cafés.', why: 'Both call a rule a hidden tax. Is this essay the evidence that note leans on?' };
  G.cxGroups = (o = {}) => { const t = o.touch, acts = o.acts !== false && !t;
    const g = (glyph, label, n, body, extra = '') => `<section><div class="cg-h">${glyph}<span>${label}</span><span class="num">${extra}${n}</span></div>${body}</section>`;
    const tension = `<div class="tcard${o.kf ? ' is-kf' : ''}"><div class="th"><span>Flat hunt — shortlist</span><span class="d">14 Mar</span></div>
      <div class="who">This note</div><p class="q">I would happily rent a flat without one.</p>
      <div class="who">Theirs</div><p class="q">No off-street parking is a dealbreaker. Not doing the permit lottery again.</p>
      ${acts && o.kf ? `<div class="acts"><button class="btn">Open ${kbd('↵')}</button><button class="btn">Open beside ${kbd('⌘↵')}</button><button class="btn">Dismiss ${kbd('D')}</button></div>` : ''}${t && o.tacts ? `<div class="acts" style="display:grid;grid-template-columns:1fr 1fr 1fr;gap:8px;margin-top:12px"><button class="btn" style="justify-content:center">Open</button><button class="btn" style="justify-content:center">See both</button><button class="btn" style="justify-content:center">Dismiss</button></div>` : ''}</div>`;
    const sameq = `<div class="qrow"><div class="cr"><span class="t">Newsletter ideas, winter</span><span class="m">Inbox</span></div>
      <div class="q2"><p class="q">Who pays for the kerb?</p><span class="who">this note</span></div><div class="q2"><p class="q">Who actually pays for street parking?</p><span class="who">theirs</span></div></div>`;
    const agree = `<div class="cr"><span class="dir">←</span><span class="t">Shoup — The High Cost of Free Parking</span><span class="m">backs up</span></div><div class="cr"><span class="dir">←</span><span class="t">Kerb pricing, a sketch</span><span class="m">expands on</span></div>${o.confirmed ? `<div class="cr is-sel"><span class="dir">→</span><span class="t">Minimum lot sizes are the same trick</span><span class="m">backs up</span></div>` : ''}`;
    const P = G.PROP;
    const pcard = `<div class="pcard is-kf"><div class="ph">${G.smp('prop')}<span>This note backs up</span><span class="o">proposed · 2 min ago</span></div>
      <div class="pt">${P.other}</div>
      <div class="who">This note</div><p class="q">${P.qa}</p>
      <div class="who">Theirs</div><p class="q">${P.qb}</p>
      <div class="chk">${ic('i-check')}both passages found word for word</div>
      <p class="why">${ic('i-delu')}<span>${P.why}<small>Delu · shown here only</small></span></p>
      <div class="acts"><button class="btn btn--primary">Confirm ${kbd('A')}</button><button class="btn">Not related ${kbd('D')}</button><button class="btn">Open ${kbd('↵')}</button></div>
      <div class="wr">Confirm adds <code>supports:</code> to this note’s frontmatter</div></div>`;
    const prow = `<div class="cr"><span class="dir">←</span><span class="t">Buffalo after the minimums</span><span class="m">expands on · proposed</span></div>`;
    const links = [['→', 'Shoup — The High Cost of Free Parking', 'Reading notes'], ['→', 'Buffalo after the minimums', 'Reading notes'], ['←', 'Newsletter ideas, winter', 'Inbox'], ['←', 'Checklist before publishing', 'Essays']].map(([d, a, f]) => `<div class="cr"><span class="dir">${d}</span><span class="t">${a}</span><span class="m">${f}</span></div>`).join('');
    const bar = s => `<span class="bar"><i style="width:${Math.round(s * 100)}%"></i></span>${s.toFixed(2)}`;
    const sim = `<div class="cr is-sel"><span class="t">Jacobs — Death and Life of Great American Cities</span><span class="m">${bar(0.71)}</span></div>
      <div class="pairx"><div class="who">This note</div><p class="q">They are closer to folklore, copied from one city’s code into the next for seventy years.</p><div class="who">Theirs</div><p class="q">Planners copy the rule and forget the street it was written for.</p>${acts ? `<div class="acts"><button class="btn">Open ${kbd('↵')}</button><button class="btn">Not related ${kbd('D')}</button></div>` : ''}</div>
      <div class="cr"><span class="t">Minimum lot sizes are the same trick</span><span class="m">${bar(0.62)}</span></div><div class="cr"><span class="t">Permit lottery, how it works</span><span class="m">${bar(0.55)}</span></div>`;
    const cites = `<div class="cr"><span class="t">Both cite Shoup — The High Cost of Free Parking</span></div><div class="who" style="margin:-6px 0 8px">with Kerb pricing, a sketch</div>`;
    const tags = `<div class="tags"><span class="chip">#cities<b>14</b></span><span class="chip">#housing<b>9</b></span></div>`;
    const all = { proposed: g(G.smp('prop'), 'Proposed', o.confirmed ? 1 : 2, (o.confirmed ? '' : pcard) + prow, 'by Delu · '), tension: g(kg(), 'Pulls against', 1, tension), sameq: g(G.smp('q'), 'Same question', 1, sameq), agree: g(G.smp('sup'), 'Backs up · Expands on', o.confirmed ? 3 : 2, agree, 'from your keys · '), links: g(G.smp('link'), 'Links', 4, links), sim: g(G.smp('sim'), 'Similar', 3, sim, 'by meaning · '), cites: g(G.smp('cite'), 'Cites', 1, cites), tags: g(G.smp('tag'), 'Shares tags', 2, tags) };
    return (o.only || Object.keys(all).filter(k => k !== 'proposed')).map(k => all[k]).join('');
  };
  G.toast = (style = '', short = false) => `<div class="toast" role="status" style="${style}">${ic('i-check')}<span>Added <code>supports</code> to ${short ? 'the' : 'this note’s'} frontmatter</span><button class="btn">Undo ${kbd('⌘Z')}</button></div>`;
  G.cxHead = (mode = 'List', o = {}) => `<div class="cx-h"><b>Connections</b><span class="num">${o.n || 12}</span><span class="mseg" style="margin-left:10px" role="tablist"><span class="${mode === 'List' ? 'is-on' : ''}">List</span><span class="${mode === 'Graph' ? 'is-on' : ''}">Graph</span></span><span class="end">${o.noMap ? '' : `<button class="btn btn--ghost btn--icon" aria-label="Open in the Graph">${ic('i-graph')}</button>`}<button class="btn btn--ghost btn--icon" aria-label="Close">${ic('i-x')}</button></span></div>`;

  // ---------- the essay, with the margin folded to a glyph gutter ----------
  const row = (cls, ct, gl = '') => `<div class="row ${cls}"><div class="ct">${ct}</div><div class="mc">${gl ? `<div class="gl">${gl}</div>` : ''}</div></div>`;
  G.essayDoc = (o = {}) => `<div class="doc" style="--c-gap:20px;--c-margin:40px">
  ${row('row--title', '<h3 class="title">Stop making cities build parking</h3>')}
  ${o.fm ? row('row--props', '<div class="fm" aria-label="Frontmatter, as saved"><div>---</div><div>status: draft</div><div>tags: [cities, housing]</div><div class="add">supports:</div><div class="add">  - "[[Minimum lot sizes are the same trick]]"</div><div>---</div></div><div class="fm-cap">frontmatter, as saved · Confirm added the two marked lines · every other byte is as it was</div>') : row('row--props', '<div class="props"><span class="chip">draft</span><span class="chip">#cities</span><span class="chip">#housing</span><span>edited 2 min ago</span></div>')}
  ${row('row--p" style="margin-top:' + (o.fm ? 18 : 0) + 'px', '<p class="prose">Almost every new building in an American city arrives with a legal quota of parking spaces attached. A café owes so many per hundred square metres, an apartment so many per bedroom, a bowling alley so many per lane. The numbers look like engineering. <span class="an k-counter">They are closer to folklore, copied from one city’s code into the next for seventy years.</span> And the bill is real even though nobody is handed it: the cost of each space is folded into rents and menu prices, so <mark class="hl">everyone pays for parking whether or not they drive</mark>.</p>', kg('counter') + '<span class="kg k-you"></span>')}
  ${row('row--h2', '<h4 class="h2" style="margin:0">Let the market count the spaces</h4>')}
  ${row('row--p', '<p class="prose">Scrap the mandates and <span class="an k-assume">developers will build exactly as much parking as their tenants are willing to pay for.</span> They know their buildings better than a zoning table does, and they are the ones who lose money when they guess wrong. The long version is in <a class="wl" href="#">Shoup — The High Cost of Free Parking</a>.</p>', kg('assume'))}
  ${row('row--box', '<div class="callout"><span class="glyph">!</span><p class="prose"><b>Thesis, one line.</b> A parking mandate is a tax nobody voted for, paid mostly by people who never use what it buys.</p></div>')}
  ${row('row--h2', '<h4 class="h2" style="margin:0">The objection I keep dodging</h4>')}
  ${row('row--p', '<p class="prose"><span class="an k-fallacy">Opponents of reform mostly just want to protect their own free spot at the kerb.</span> Buffalo dropped its minimums in 2017 and the sky stayed where it was, so the fear of chaos looks overblown. Who pays for the kerb?</p>', kg('fallacy'))}
  ${row('row--p', '<p class="prose">Nobody should be forced to pay for a space they don’t use. <span class="an k-contra">I would happily rent a flat without one.</span></p>', kg('contra'))}
  ${row('row--todo', '<ul class="todo"><li class="is-done"><span class="box">' + ic('i-check') + '</span><span class="prose">Find a source for the cost of a structured space</span></li><li><span class="box"></span><span class="prose">Deal with the spillover objection properly</span></li><li><span class="box"></span><span class="prose">Reread chapter one of <a class="wl" href="#">Shoup — The High Cost of Free Parking</a><span class="caret"></span></span></li></ul>')}
  </div>`;
  const writeTop = (chip = `12 connections · ${kg()}1 tension`) => `<header class="tb"><div class="crumb">Essays ${ic('i-chev-r')} <b>Stop making cities build parking</b></div>
        <div class="tb-right"><span class="reader-state">${ic('i-delu')}<span>read to ¶5 · 4 notes · 1 open point</span></span>
          <span class="cchip is-open">${ic('i-graph')}${chip}</span>
          <button class="btn btn--ghost">After each paragraph ${ic('i-chev-d')}</button><button class="btn btn--hl">Check me ${kbd('⌘↵')}</button><button class="btn btn--ghost btn--icon" aria-label="More">${ic('i-more')}</button></div></header>`;
  const writeSt = `<footer class="st"><span class="path">~/Notes/Essays/stop-making-cities-build-parking.md</span><span class="saved">saved</span><span class="end"><span><span class="dot"></span>Delu reads again when you finish a paragraph</span><span>270 words</span><span class="saved">Markdown</span></span></footer>`;
  const cxFoot = `<div class="cx-f">Up to date · checked 2 min ago · relations with your provider · similar on this device</div>`;
  const writing = (id, theme, panel, o = {}) => G.win(id, theme, G.sidebar('field', { cx: true, cxn: o.cxn }), `<div class="main">${writeTop(o.chip)}<div style="position:relative;min-height:0;overflow:hidden">${G.essayDoc(o)}${o.toast ? G.toast('left:calc((100% - 380px) / 2);transform:translateX(-50%)') : ''}<aside class="cxp" aria-label="Connections">${panel}</aside></div>${writeSt}</div>`);

  frame('desktop-connections', 'Connections, beside the note', 'The list comes first. Every row is a note title or a passage you wrote; the app only supplies the group names. The margin folds to its glyph gutter while the panel is open, and the underlines stay in the text.',
    writing('desktop-connections', 'light', G.cxHead('List') + `<div class="cx-b">${G.cxGroups({})}</div>` + cxFoot),
    '<b>Names, settled:</b> the list is Connections and the whole-library view is the Graph. Area, Tensions, Pulls against, Backs up and Expands on stay. <b>Direction:</b> Backs up and Expands on rows carry the same arrow as Links, so the list says which note backs up which.');
  frame('desktop-connections-graph', 'Connections, as a compass', 'Graph mode puts the local graph on top of the same list. It is placed, not simulated: agreement west, tension east, the shared question north, context south. It never moves on its own. First-time state, so the four axis words still show.',
    writing('desktop-connections-graph', 'light', G.cxHead('Graph') + `<div class="compass">${G.compass({ w: 339, h: 260, cy: 122, items: G.essayItems() })}</div><div class="cx-b">${G.cxGroups({ acts: false })}</div>` + cxFoot),
    '<b>Compass, settled:</b> tension sits east, so for and against face each other across the note. South folds into a “+n” disc after five notes; the other sectors hold up to seven.');

  // ---------- relations Delu proposes ----------
  frame('desktop-connections-proposed', 'A proposed relation', 'When relation checks are on, Delu may propose a typed relation between two notes. It arrives silently, as a count in the chip, and waits in a dashed card: the relation, two passages of yours that were each found word for word, and one line on why in Delu’s margin voice. The line is a question or an observation. It is shown here and nowhere else.',
    writing('desktop-connections-proposed', 'light', G.cxHead('List') + `<div class="cx-b">${G.cxGroups({ acts: false, only: ['proposed', 'tension', 'sameq', 'agree'] })}</div>` + cxFoot, { chip: `12 connections · ${kg()}1 tension · 2 proposed` }),
    '<b>Confirm:</b> the only action here that changes a file, and it is yours. It adds one key to this note’s frontmatter. Not related (D) writes nothing to the note and the pair is not proposed again unless one of the passages changes.');
  frame('desktop-connections-confirmed', 'Confirmed: the relation is in the frontmatter', 'Confirm writes the relation into the note the way you would by hand: the key is the relation type, the value a list of wikilinks, which is the shape Obsidian shows as a linked property. Only that key is touched. A toast offers Undo for 8 seconds and the edit is one step in the note’s own undo history. The row moves to Backs up; Delu’s line stays in the app.',
    writing('desktop-connections-confirmed', 'light', G.cxHead('List', { n: 13 }) + `<div class="cx-b">${G.cxGroups({ acts: false, confirmed: true, only: ['proposed', 'tension', 'sameq', 'agree', 'links', 'sim'] })}</div>` + cxFoot, { chip: `13 connections · ${kg()}1 tension · 1 proposed`, cxn: 13, fm: true, toast: true }),
    '<b>Shown as source:</b> the frontmatter is drawn as saved so the two added lines can be seen. In the app the same key also appears as a chip in the properties row.');

  // ---------- graph frames ----------
  frame('desktop-graph-10', 'Graph, 10 notes', 'A small library needs no areas. Every note is labelled, every relation type appears once, and the chips above are the legend. The three notes with no connection read as a list along the bottom.',
    G.win('desktop-graph-10', 'light', G.sidebar('small', { graph: true }), graphMain(G.graphTop({ n: 1, p: 0 }), G.chips(), `<div class="canvas">${G.graph10({ w: CW, h: CH })}${G.zoom()}</div>`, G.st(['10 notes', '14 connections', '12 lines drawn: a pair with several relations shares one line and a count'])), { cls: '' }),
    '<b>One line per pair:</b> the essay links to, cites and is backed up by the Shoup note. One line is drawn in the strongest style, tension first, with a count. <b>Loose notes:</b> a row along the bottom while the library has no areas, a “Loose notes n” pill once it has them. When they do not fit one line the row ends in “+n more” (desktop-graph-loose).');
  const st2k = ['2,014 notes · 41 areas', '6,880 connections shown of 19,210', 'Showing area links only · <span class="tbtn">Show all</span>'];
  const big = (id, theme) => G.win(id, theme, G.sidebar('big', { graph: true }), graphMain(G.graphTop({ n: 5 }), G.chips(), `<div class="canvas">${G.graph2000({ w: CW, h: CH })}${G.loose(112)}${G.zoom()}</div>`, G.st(st2k)));
  frame('desktop-graph-2000', 'Graph, 2,014 notes', 'At fit zoom a big library draws areas, not notes: one disc per area, named after its most connected note, with one line per pair of areas. The area that holds the note you are writing is opened in place. Two plum lines carry the tensions between areas. This is the designed state for a large library, and the strip says so.',
    big('desktop-graph-2000', 'light'), '<b>Area counts:</b> the count sits inside the disc and the name under it, so they never collide.');
  frame('desktop-graph-2000-dark', 'Graph, 2,014 notes, dark', 'The same tokens in their dark values. Area discs lift one step from the paper; lines stay hairline; plum and pear keep their meaning.', big('desktop-graph-2000-dark', 'dark'));
  const world = (mode, w, o = {}) => G.graph412({ w, h: o.h || CH, s: o.s ?? 1, cx: o.cx ?? 215, cy: o.cy ?? -60, mode, ...o });
  const spHead = `<div class="sp-h"><h5>Stop making cities build parking</h5><div class="pth">Essays/stop-making-cities-build-parking.md</div><div class="pth">270 words · created 28 Nov · edited 2 min ago</div>
    <div class="acts"><button class="btn btn--primary">Open note ${kbd('↵')}</button><button class="btn">Focus ${kbd('␣')}</button><button class="btn">Path from here ${kbd('P')}</button></div>
    <div class="acts" style="margin-top:8px"><span style="font-size:12px;color:var(--ink-3)">Depth</span><span class="mseg"><span class="is-on">1</span><span>2</span><span>3</span></span>${kbd('[')}${kbd(']')}</div></div>`;
  G.spHead = spHead;
  const peek = `<div class="card" style="left:446px;top:702px" role="dialog" aria-label="Why these two notes are similar"><h5>${G.smp('sim')}Similar</h5>
    <div class="who">Stop making cities build parking</div><p class="q" style="color:var(--ink)">the cost of each space is folded into rents and menu prices</p>
    <div class="who" style="margin-top:8px">Minimum lot sizes are the same trick</div><p class="q" style="color:var(--ink)">A minimum lot size does to houses what a parking minimum does to cafés.</p>
    <div class="src">found by meaning · 0.62</div><div class="acts"><button class="btn">Not related ${kbd('D')}</button><button class="btn">Open note ${kbd('↵')}</button></div></div>`;
  frame('desktop-graph-focus', 'Graph, one note in focus', 'Selecting a note keeps its neighbours in full ink and dims the rest in place, so the surroundings still orient you. Similar lines appear only now, around the focused note. Pointing at a line asks it why: two passages of yours, where the link came from, and a way to say it is wrong.',
    G.win('desktop-graph-focus', 'light', G.sidebar('field', { graph: true }), graphMain(G.graphTop(), G.chips(), `<div class="canvas">${world('focus', CWS, { hot: 'M', lp: { FH: 't' } })}${peek}${G.zoom('100%')}</div>`, G.st(['412 notes · 9 areas', 'focus: Stop making cities build parking · depth 1', '12 connections · 9 notes']),
      `<aside class="sp" aria-label="Selected note">${spHead}<div class="compass">${G.compass({ w: 379, h: 248, cy: 108, items: G.essayItems(), axis: false })}</div><div class="cx-b">${G.cxGroups({ acts: false, only: ['tension', 'sameq', 'agree', 'links'] })}</div></aside>`)),
    '<b>Side panel graph:</b> the panel is 380 wide by default (its left edge drags, 300–560), so its compass is 380 × 250. The four axis words show only in the docked Connections panel and on the phone.');
  const peekProp = `<div class="card pk" style="left:440px;top:606px" role="dialog" aria-label="Proposed relation"><div class="ph">${G.smp('prop')}<span>Backs up</span><span class="o">proposed · 2 min ago</span></div>
    <div class="who">Stop making cities build parking</div><p class="q" style="color:var(--ink)">${G.PROP.qa}</p>
    <div class="who" style="margin-top:8px">${G.PROP.other}</div><p class="q" style="color:var(--ink)">${G.PROP.qb}</p>
    <div class="chk">${ic('i-check')}both passages found word for word</div>
    <p class="why">${ic('i-delu')}<span>${G.PROP.why}<small>Delu · shown here only</small></span></p>
    <div class="acts"><button class="btn btn--primary">Confirm ${kbd('A')}</button><button class="btn">Not related ${kbd('D')}</button><button class="btn">Open note ${kbd('↵')}</button></div>
    <div class="wr">Confirm adds <code>supports:</code> to the essay’s frontmatter</div></div>`;
  frame('desktop-graph-proposal', 'Graph, a proposed relation', 'A proposed relation draws as its own line in the lightest ink with a dashed tile, so it never passes for one you made. Pointing at it opens the same card as in the list: the relation, two passages, Delu’s one line, and Confirm.',
    G.win('desktop-graph-proposal', 'light', G.sidebar('field', { graph: true }), graphMain(G.graphTop(), G.chips(), `<div class="canvas">${world('focus', CWS, { hot: 'M', prop: 'M', lp: { FH: 't' } })}${peekProp}${G.zoom('100%')}</div>`, G.st(['412 notes · 9 areas', 'focus: Stop making cities build parking · depth 1', '12 connections · 2 proposed']),
      `<aside class="sp" aria-label="Selected note">${spHead}<div class="compass">${G.compass({ w: 339, h: 248, cy: 108, items: G.essayItems(null, { prop: true }), axis: false })}</div><div class="cx-b">${G.cxGroups({ acts: false, only: ['tension', 'sameq', 'agree', 'links'] })}</div></aside>`)),
    '<b>Proposed line:</b> relations that have no tile of their own (Backs up, Expands on) get a dashed “+” tile while proposed, so the state never rests on colour alone.');
  frame('desktop-graph-filter', 'Graph, only tensions', 'One key turns every relation off except Pulls against. Notes with no tension stay where they are, dimmed. The strip always says what a filter hides.',
    G.win('desktop-graph-filter', 'light', G.sidebar('field', { graph: true }), graphMain(G.graphTop(), G.chips({ off: ['link', 'sim', 'q', 'cite', 'tag', 'sup', 'elab'], preset: true }), `<div class="canvas">${world('tension', CW, { cx: 330 })}${G.loose(63)}${G.zoom('100%')}</div>`, G.st(['412 notes · 9 areas', '3 tensions between 6 notes', '<span class="hid">7 types hidden</span> · <span class="tbtn">Show all types</span>']))));
  const chain = `<div class="cx-h"><b>Path</b><span class="num">2 steps</span><span class="end"><button class="btn btn--ghost btn--icon" aria-label="Close">${ic('i-x')}</button></span></div>
    <div class="chain">
      <div class="step"><span class="dot cur"></span><span><b>Stop making cities build parking</b><small>Essays · this note</small></span></div>
      <div class="hop"><span class="ln"></span><div class="hb"><div class="rel">${G.smp('link')}links to</div><p class="q">The long version is in Shoup — The High Cost of Free Parking.</p></div></div>
      <div class="step"><span class="dot"></span><span><b>Shoup — The High Cost of Free Parking</b><small>Reading notes</small></span></div>
      <div class="hop"><span class="ln"></span><div class="hb"><div class="rel">${G.smp('sim')}similar <span class="num">0.58</span></div><div class="who">Shoup — The High Cost of Free Parking</div><p class="q">Free parking is a subsidy paid by everyone</p><div class="who">Flat hunt — shortlist</div><p class="q">the bill is folded into rents</p></div></div>
      <div class="step"><span class="dot"></span><span><b>Flat hunt — shortlist</b><small>Life admin · 14 Mar</small></span></div>
    </div>
    <div class="pctl"><div class="row1"><button class="btn">${ic('i-route')}Another route</button><button class="btn btn--ghost">Clear ${kbd('esc')}</button></div>
      <div class="lbl">Only use…</div><div class="chips">${G.REL.map(([t, l]) => `<span class="fchip${t === 'tag' || t === 'contra' ? ' is-off' : ''}">${G.smp(t)}${l}</span>`).join('')}</div>
      <p style="font-size:12px;color:var(--ink-3);margin-top:10px;line-height:1.45">These two also pull against each other directly. That line is left out here, so the path shows what else joins them.</p></div>`;
  G.chain = chain;
  frame('desktop-graph-path', 'Path between two notes', 'Pick two notes and the graph draws the chain between them in ink. The panel reads it top to bottom: a title, the relation, and the passage that carries it. Nothing is proposed when no path exists.',
    G.win('desktop-graph-path', 'light', G.sidebar('field', { graph: true }), graphMain(G.graphTop({ find: 'Flat hunt — shortlist' }), G.chips(), `<div class="canvas">${world('path', CWS)}${G.zoom('100%')}</div>`, G.st(['412 notes · 9 areas', 'path: 2 steps · Stop making cities build parking to Flat hunt — shortlist', '<span class="hid">Tags and Pulls against not used</span>']),
      `<aside class="sp" aria-label="Path">${chain}</aside>`)),
    '<b>Direct lines:</b> the shortest path between these two notes is the tension itself. A path leaves out any line that joins the two notes directly and says so, because the question is what else connects them.');

  // ---------- tensions ----------
  const well = (q, who, when) => `<div><p class="q">${q}</p><div class="who"><span>${who} · ${when}</span><a>open</a></div></div>`;
  const ten = (a, b, rq, o = {}) => `<article class="ten${o.kf ? ' is-kf' : ''}"><div class="vs">${well(...a)}<div class="ne">${ic('k-contra')}</div>${well(...b)}</div>
      ${rq ? `<p class="rq">${ic('i-delu')}<span>${rq[0]}<small>${rq[1]}</small></span></p>` : ''}
      ${o.kf ? `<div class="acts"><button class="btn btn--primary">Open both side by side ${kbd('↵')}</button><button class="btn">Confirm ${kbd('A')}</button><button class="btn">Dismiss tension ${kbd('D')}</button><button class="btn">${ic('i-pin')}Pin ${kbd('P')}</button></div>` : ''}</article>`;
  const TEN = [
    [['I would happily rent a flat without one.', 'Stop making cities build parking', 'today'], ['No off-street parking is a dealbreaker. Not doing the permit lottery again.', 'Flat hunt — shortlist', '14 Mar'], ['Both can be true if your point is choice. Which do you mean?', 'Delu · 2 min ago']],
    [['Price the kerb properly and the permit schemes can go.', 'Kerb pricing, a sketch', '2 Nov'], ['The permit is the only thing keeping our street usable for residents.', 'Permit lottery, how it works', '20 Mar'], null],
    [['Pick the dull tool and keep it for ten years.', 'In defence of boring software', 'yesterday'], ['I kept the tool for six weeks. Switching is half the fun.', 'Why I quit tracking habits', '28 Nov'], ['Is the habit tracker an exception, or is the ten-year rule softer than it sounds?', 'Delu · yesterday']],
  ];
  G.TEN = TEN;
  const tensView = `<div class="tens"><div class="tens-h"><div><h3>Tensions</h3><p>Pairs of your own passages that can’t both be true. Delu found them while you wrote. Nothing here is rewritten or summarised.</p></div></div>
    <div class="tg-h">${kg()}<span>Parking reform <span class="ne">≠</span> Flat hunt</span></div><div class="tg-on">on: parking · flat · street</div>
    ${ten(TEN[0][0], TEN[0][1], TEN[0][2], { kf: true })}${ten(TEN[1][0], TEN[1][1], null)}
    <div class="tg-h">${kg()}<span>In defence of boring software <span class="ne">≠</span> Why I quit tracking habits</span></div><div class="tg-on">on: tool · keep</div>
    ${ten(TEN[2][0], TEN[2][1], TEN[2][2])}</div>`;
  const tensRow = `<div class="fl"><span class="lbl">Show</span><span class="mseg"><span class="is-on">All notes</span><span>Only this note</span></span><span class="lbl" style="margin-left:14px">Sorted</span><span class="fchip is-off">Most recent first ${ic('i-chev-d')}</span><span class="sp"></span><span class="lbl">${kbd('↑')} ${kbd('↓')} move</span></div>`;
  const tens = (id, theme) => G.win(id, theme, G.sidebar('field', { graph: true }), `<div class="main graphmain">${G.graphTop({ tens: true })}${tensRow}${tensView}${G.st(['3 tensions in 2 pairs of areas', 'from Delu’s contradiction notes', 'area names and “on:” words are taken from your notes'])}</div>`);
  frame('desktop-tensions', 'Tensions', 'The view that matters most. Two passages of yours, side by side, grouped by the areas they come from. Under a pair, the question Delu asked when it found it, in sans as in the margin. The list never invents a tension and never offers a resolution.',
    tens('desktop-tensions', 'light'), '<b>Names, settled:</b> “Pulls against” on lines and chips, “Tensions” for the view. Confirm (A) keeps a tension as a relation and writes <code>pulls_against:</code> to the first note’s frontmatter.');
  // proposals queue
  const PQ = [
    { rel: 'backs up', key: 'supports', a: ['A parking mandate is a tax nobody voted for, paid mostly by people who never use what it buys.', 'Stop making cities build parking', 'today'], b: ['A minimum lot size does to houses what a parking minimum does to cafés.', 'Minimum lot sizes are the same trick', '9 Oct'], why: G.PROP.why, icon: 'i-arrow-r' },
    { rel: 'expands on', key: 'expands_on', a: ['Two years on, new blocks near the tram were built with half the parking the old code asked for.', 'Buffalo after the minimums', '2 Nov'], b: ['Buffalo dropped its minimums in 2017 and the sky stayed where it was', 'Stop making cities build parking', 'today'], why: 'This reads like the detail behind your one Buffalo sentence.', icon: 'i-arrow-r' },
    { rel: 'pulls against', key: 'pulls_against', a: ['Paint is cheaper than pricing, and nobody has to pay to park.', 'Bus lanes, the cheap fix', '18 Sep'], b: ['Price the kerb properly and the permit schemes can go.', 'Kerb pricing, a sketch', '2 Nov'], why: 'One note keeps the kerb free, the other prices it. Do both hold on the same street?', icon: 'k-contra' },
  ];
  const pten = (p, o = {}) => `<article class="ten${o.kf ? ' is-kf' : ''}"><div class="vs">${well(...p.a)}<div class="ne pr">${ic(p.icon)}</div>${well(...p.b)}</div>
      <div class="chk">${ic('i-check')}both passages found word for word · left ${p.rel} right</div>
      <p class="rq">${ic('i-delu')}<span>${p.why}<small>Delu · shown here only</small></span></p>
      ${o.kf ? `<div class="acts"><button class="btn btn--primary">Confirm ${kbd('A')}</button><button class="btn">Not related ${kbd('D')}</button><button class="btn">Open both side by side ${kbd('↵')}</button><span class="wr" style="margin:0 0 0 8px;align-self:center">adds <code>${p.key}:</code> to the left note’s frontmatter</span></div>` : ''}</article>`;
  const propView = `<div class="tens"><div class="tens-h"><div><h3>Proposed</h3><p>Relations Delu thinks it sees between two of your notes. Each shows two passages of yours, found word for word, and one line on why. Nothing counts until you confirm it.</p></div></div>
    <div class="tg-h">${G.smp('prop')}<span>Backs up · Expands on</span></div><div class="tg-on">2 proposed</div>
    ${pten(PQ[0], { kf: true })}${pten(PQ[1])}
    <div class="tg-h">${G.pg()}<span>Pulls against</span></div><div class="tg-on">1 proposed · on: kerb · park</div>
    ${pten(PQ[2])}</div>`;
  const propRow = `<div class="fl"><span class="lbl">Show</span><span class="mseg"><span class="is-on">All notes</span><span>Only this note</span></span><span class="lbl" style="margin-left:14px">Relation</span><span class="fchip is-off">All ${ic('i-chev-d')}</span><span class="sp"></span><span class="lbl">${kbd('↑')} ${kbd('↓')} move</span></div>`;
  frame('desktop-proposals', 'Proposed relations, as a queue', 'After a pass over the library there can be many proposals, so they also have a view of their own beside Tensions. It reads like Tensions: two passages side by side, the relation between them, Delu’s line beneath. A confirms and writes the key to the left note; D says not related. The strip shows the relation checks’ own hourly cap and the daily cap they share with Delu.',
    G.win('desktop-proposals', 'light', G.sidebar('field', { graph: true }), `<div class="main graphmain">${G.graphTop({ prop: true })}${propRow}${propView}${G.st(['3 proposed', 'relation checks: 2 of 6 this hour', '$0.03 of $1.00 today, shared with Delu'], 'A confirm · D not related · ↵ open both')}</div>`),
    '<b>Left and right:</b> for Backs up and Expands on the left note is the one that backs up or expands on the right, and the left note gets the key. Pulls against has no direction; the more recently edited note sits left.');
  frame('desktop-tensions-dark', 'Tensions, dark', 'Wells lift one step; the plum glyph and the serif quotes carry the page.', tens('desktop-tensions-dark', 'dark'));

  // ---------- states ----------
  frame('desktop-graph-empty', 'Graph, nothing to draw yet', 'With one note there is no picture to draw, so the graph says so and stops. No sample text, because none of it would be yours.',
    G.win('desktop-graph-empty', 'light', G.sidebar('one', { graph: true }), graphMain(G.graphTop({ n: 0, p: 0 }), G.chips({ na: G.REL.map(r => r[0]), keys: false, right: '' }), `<div class="canvas"><div class="empty"><div class="em-ic">${ic('i-delu')}</div><h5>Nothing to draw yet</h5><p>Write a few notes and link them with <span class="kbd" style="font-size:12px">[[</span>. The graph fills in as you go.</p></div></div>`, G.st(['1 note', '0 connections']))));

  // ---------- a library where most notes are loose (audit 14, 4 Dec 2026) ----------
  // 412 notes, 7 of them connected. The canvas draws the 7 and fits to them; the other 405 never become dots.
  const LOOSE = { n: 405, row: ['Journal — 3 Dec', 'Meyer St viewing, questions', 'Books to reread'] };
  const looseMore = (n, left, on) => `<button class="loosemore${on ? ' is-on' : ''}" style="left:${left}px" aria-label="Show all ${LOOSE.n} loose notes"${on ? ' aria-expanded="true"' : ''}>+${n} more</button>`;
  const sparseSb = G.sidebar('field', { graph: true, cxn: 7, linked: ['Newsletter ideas, winter'] });
  const sparseSt = G.st(['412 notes · 7 connected · 405 loose', '14 connections · 12 lines drawn']);
  const sparseAria = 'Graph of the 7 connected notes; 405 loose notes are listed, not drawn';
  const sparseWide = `${G.graph10({ w: CW, h: CH, loose: LOOSE.row, looseTitle: 'Loose notes · 405', aria: sparseAria })}${looseMore(402, 822)}`;
  const sparseNarrow = `${G.graph10({ w: CWS, h: CH, s: 0.66, dx: -22, lmax: 22, loose: LOOSE.row.slice(0, 2), looseTitle: 'Loose notes · 405', aria: sparseAria })}${looseMore(403, 572, true)}`;
  const sparse = (id, theme, extra = '') => G.win(id, theme, sparseSb, graphMain(G.graphTop({ n: 1, p: 0 }), G.chips(), `<div class="canvas">${sparseWide}${extra}${G.zoom()}</div>`, sparseSt));
  frame('desktop-graph-loose', 'Graph, most notes loose', 'A library of 412 notes where only seven connect. The graph draws the seven, fitted to the pane and all labelled, as it would for a ten-note library. The other 405 are never dots: the newest wait in one row along the bottom, and the rest fold into “+402 more”. The strip counts both.',
    sparse('desktop-graph-loose', 'light'),
    '<b>The rule:</b> a note with no connection is never drawn on the canvas, at any library size. <b>Fit</b> means fit the connected notes, with 72 px margins and never past 100 %. <b>The row</b> is one line: as many of the most recently edited loose notes as fit, then the count of the rest.');
  frame('desktop-graph-loose-dark', 'Graph, most notes loose, dark', 'The same state in the dark tokens. Rings stay one step above the paper; nothing glows.', sparse('desktop-graph-loose-dark', 'dark'));
  const onbSparse = `<div class="card" style="left:20px;top:20px" role="dialog" aria-label="About the graph"><h5>${ic('i-graph')}7 notes connect so far</h5><p>The graph draws the notes that connect. The other 405 are loose. They wait in a row at the bottom instead of floating about, and each one joins in the moment you link it with <span class="kbd" style="font-size:10.5px">[[</span>.</p><div class="acts"><button class="btn">Show loose notes</button><button class="btn btn--primary">Got it</button></div></div>`;
  frame('desktop-graph-loose-first', 'Graph, first open, most notes loose', 'The first-open card has a second wording for a library with no areas yet. It says how many notes connect, where the rest went, and the one thing that brings a note in. It asks for nothing, and it goes away for good.',
    sparse('desktop-graph-loose-first', 'light', onbSparse),
    '<b>Which card:</b> a library with areas gets the card about areas and dashed lines (desktop-graph-onboarding). A library of twelve notes or more with no areas gets this one. Never both.');
  const lrow = ([t, f], i) => `<div class="cr is-loose${i === 0 ? ' is-sel' : ''}"><span class="lring"></span><span class="t">${t}</span><span class="m">${f}</span></div>`;
  const lgrp = (label, n, rows, first) => `<section><div class="cg-h"><span>${label}</span><span class="num">${n}</span></div>${rows.map((r, i) => lrow(r, first ? i : 1)).join('')}</section>`;
  const J = 'Journal', LA = 'Life admin', RN = 'Reading notes', ES = 'Essays', IN = 'Inbox';
  const looseList = `<aside class="sp" aria-label="Loose notes"><div class="cx-h"><span class="lring"></span><b>Loose notes</b><span class="num">405</span><span class="end"><button class="btn btn--ghost btn--icon" aria-label="Close">${ic('i-x')}</button></span></div>
    <p class="ln-i">Not tied to anything yet. Link one with <span class="kbd">[[</span> and it joins the graph.</p>
    <div class="cx-b">${lgrp('This week', 4, [['Journal — 3 Dec', J], ['Meyer St viewing, questions', LA], ['Books to reread', RN], ['Journal — 1 Dec', J]], true)}
    ${lgrp('November', 19, [['Journal — 30 Nov', J], ['Gift ideas', IN], ['Journal — 28 Nov', J], ['Boiler service, quotes', LA], ['Talk outline: boring software', ES], ['Journal — 26 Nov', J], ['Sourdough log', IN], ['Journal — 24 Nov', J], ['Lease renewal, dates', LA], ['Podcast notes: zoning', RN], ['Journal — 21 Nov', J], ['Words I keep misusing', ES], ['Journal — 19 Nov', J], ['Bike repair, parts list', LA], ['Journal — 17 Nov', J], ['Half an idea about queues', IN], ['Journal — 14 Nov', J], ['Dentist, follow-up', LA], ['Journal — 12 Nov', J]])}
    ${lgrp('Earlier in 2026', 208, [['Journal — 31 Oct', J], ['Journal — 29 Oct', J]])}</div>
    <div class="cx-f">405 loose · newest first</div></aside>`;
  frame('desktop-graph-loose-list', 'Loose notes, as a list', '“+402 more”, the row’s title, the pill in a library with areas and the palette command “Loose notes” all open the same list, in the side panel. Newest first, grouped by when you last edited them, with the folder at the right. A row opens its note. The list has one line of help and no other request.',
    G.win('desktop-graph-loose-list', 'light', sparseSb, graphMain(G.graphTop({ n: 1, p: 0 }), G.chips(), `<div class="canvas">${sparseNarrow}${G.zoom()}</div>`, sparseSt, looseList)),
    '<b>Rows:</b> the ring a loose note wears everywhere, the title in sans, the folder in mono. 36 px high (48 on touch). <b>Keys:</b> the first row is selected when the list opens; ↑ and ↓ move, ↵ opens the note, Esc closes the list. <b>Other sizes:</b> a drawer on a portrait tablet and a sheet on a phone, where the row gives way to the pill.');
  const fitO = { s: 0.6, cx: 145, cy: -37 };
  const idxSt = G.st(['412 notes', '398 links · 3 tensions', 'Indexing your notes on this device · 140/412']);
  frame('desktop-graph-indexing', 'Graph, still reading', 'Links are instant, so the graph draws them at once. Areas and similar notes wait for the meaning pass; the only sign of work is a number in the strip that changes at most once a second. No spinner, no progress bar.',
    G.win('desktop-graph-indexing', 'light', G.sidebar('field', { graph: true }), graphMain(G.graphTop(), G.chips({ na: ['sim', 'q'] }), `<div class="canvas">${world('index', CW, { ...fitO, areasOn: false })}${G.loose(63)}${G.zoom()}</div>`, idxSt)));
  frame('desktop-graph-indexing-notice', 'Graph, earlier-note search is off', 'Second crop of the same state. When earlier-note search is off the graph still works from links, tags and sources, and one strip above the canvas says what is missing. This is the only prompt.',
    `<div class="crop" id="desktop-graph-indexing-notice" data-theme="light" style="height:330px">${G.graphTop()}${G.chips({ na: ['sim', 'q'] })}<div class="canvas" style="flex:1"><div class="notice">${ic('i-delu')}<span>Similar notes and same questions need earlier-note search (30 MB, on this device).</span><button class="btn">Turn on</button><span class="x">${ic('i-x')}</span></div>${world('index', CW, { ...fitO, areasOn: false, h: 990, cy: 250 })}</div>${G.st(['412 notes', '398 links · 3 tensions', '<span class="hid">Similar and Same question unavailable</span>: earlier-note search is off'])}</div>`);
  const onb = `<div class="card" style="left:20px;top:20px" role="dialog" aria-label="About the graph"><h5>${ic('i-graph')}Your notes, grouped by how they connect</h5><p>Areas are named after their most connected note, in your words. A dashed line is a relation Delu proposes; it counts only if you confirm it.</p><div class="acts"><button class="btn">${kg()}Show tensions</button><button class="btn btn--primary">Got it</button></div></div>`;
  frame('desktop-graph-onboarding', 'Graph, first open', 'No tour. The first time the graph opens on a library of twelve notes or more, one small card explains the two things that are not obvious (how areas get their names, and what a dashed line is), then goes away for good.',
    G.win('desktop-graph-onboarding', 'light', G.sidebar('field', { graph: true }), graphMain(G.graphTop(), G.chips(), `<div class="canvas">${world('fit', CW, fitO)}${onb}${G.loose(63)}${G.zoom()}</div>`, G.st(['412 notes · 9 areas', '414 connections shown of 1,236', 'similar lines show around a focused note']))));

  // ---------- table ----------
  const T = 'Stop making cities build parking', SH = 'Shoup — The High Cost of Free Parking';
  const rowsT = [
    ['Checklist before publishing', 'link', T, 'you', null, 'Next up: Stop making cities build parking, once the sources are in.'],
    ['Flat hunt — shortlist', 'link', 'Permit lottery, how it works', 'you', null, 'Not doing the permit lottery again.'],
    ['Newsletter ideas, winter', 'link', T, 'you', null, 'Lead with the parking essay if it is done by January.'],
    [T, 'link', 'Buffalo after the minimums', 'you', null, 'Buffalo dropped its minimums in 2017 and the sky stayed where it was'],
    [T, 'link', SH, 'you', null, 'The long version is in Shoup — The High Cost of Free Parking.'],
    ['Weekly review, 30 Nov', 'link', T, 'you', null, 'Finish the parking draft before Friday.'],
    [T, 'sim', 'Jacobs — Death and Life of Great American Cities', 'Delu', 0.71, 'copied from one city’s code into the next for seventy years'],
    [T, 'sim', 'Minimum lot sizes are the same trick', 'Delu', 0.62, 'the cost of each space is folded into rents and menu prices'],
    [SH, 'sim', 'Flat hunt — shortlist', 'Delu', 0.58, 'Free parking is a subsidy paid by everyone'],
    [T, 'sim', 'Permit lottery, how it works', 'Delu', 0.55, 'everyone pays for parking whether or not they drive'],
    [T, 'q', 'Newsletter ideas, winter', 'Delu', 0.81, 'Who pays for the kerb?'],
    ['Why I quit tracking habits', 'q', 'Weekly review, 2 Nov', 'Delu', 0.77, 'What was the streak actually for?'],
    ['Buffalo after the minimums', 'cite', SH, 'you', null, 'Shoup predicted exactly this.'],
    ['Kerb pricing, a sketch', 'cite', SH, 'you', null, 'Shoup’s number is the one to beat.'],
    [T, 'cite', SH, 'you', null, 'The long version is in Shoup — The High Cost of Free Parking.'],
    ['Flat hunt — shortlist', 'tag', T, 'you', null, null, '#housing'],
    ['Jacobs — Death and Life of Great American Cities', 'tag', T, 'you', null, null, '#cities'],
    [SH, 'sup', T, 'your key', null, 'Free parking is a subsidy paid by everyone'],
    ['Kerb pricing, a sketch', 'elab', T, 'your key', null, 'Price the kerb properly and the permit schemes can go.'],
    [T, 'prop', 'Minimum lot sizes are the same trick', 'Delu', null, 'A parking mandate is a tax nobody voted for, paid mostly by people who never use what it buys.'],
    [T, 'contra', 'Flat hunt — shortlist', 'Delu', null, 'I would happily rent a flat without one.'],
    ['Kerb pricing, a sketch', 'contra', 'Permit lottery, how it works', 'Delu', null, 'Price the kerb properly and the permit schemes can go.'],
    ['In defence of boring software', 'contra', 'Why I quit tracking habits', 'Delu', null, 'Pick the dull tool and keep it for ten years.'],
  ];
  const tbl = `<div class="tbl"><table><colgroup><col style="width:226px"><col style="width:200px"><col style="width:226px"><col style="width:96px"><col style="width:112px"><col></colgroup>
    <thead><tr><th>From</th><th class="is-sort">Relation ${ic('i-sort')}</th><th>To</th><th>Source</th><th>Strength</th><th>Evidence</th></tr></thead><tbody>
    ${rowsT.map((r, i) => `<tr${i === 6 ? ' class="is-kf"' : ''}><td class="t">${r[0]}</td><td class="rel">${G.smp(r[1])}${r[1] === 'tag' ? 'shares tag' : G.relName[r[1]]}</td><td class="t">${r[2]}</td><td class="src">${r[3]}</td><td class="str">${r[4] ? `<span class="bar"><i style="width:${Math.round(r[4] * 100)}%"></i></span>${r[4].toFixed(2)}` : '—'}</td>${r[5] ? `<td class="ev">${r[5]}</td>` : `<td class="src">${r[6]}</td>`}</tr>`).join('')}
    </tbody></table></div>`;
  frame('desktop-graph-table', 'Table, the same graph as rows', 'The third layout. One row per relation, sortable by any column, filtered by the same chips. It is the screen-reader and keyboard path, and the best view for tidying. Source says who made the relation: you, your key, or Delu. Authored relations have no strength, so the cell is a dash; a tag row shows the tag where the passage would be. Evidence is the first passage, in serif because it is yours.',
    G.win('desktop-graph-table', 'light', G.sidebar('field', { graph: true }), `<div class="main graphmain">${G.graphTop({ layout: 'Table' })}${G.chips()}${tbl}${G.st(['1,236 connections', 'sorted by Relation', '23 of 1,236 in view'], '↑ ↓ move · ↵ open · ⌘↵ open beside')}</div>`));

  // ---------- settings ----------
  const srow = (b, small, r) => `<div class="srow"><div class="l"><b>${b}</b>${small ? `<small>${small}</small>` : ''}</div><div class="r">${r}</div></div>`;
  const sw = on => `<span class="sw${on ? ' is-on' : ''}"></span>`;
  const setNav = `<nav class="sb set-nav" aria-label="Settings sections"><div class="sb-top" style="padding-left:8px"><span class="wc"><i></i><i></i><i></i></span></div><div class="nv-exit" role="button" tabindex="0" aria-label="Back to Graph">${ic('i-chev-l')}<span class="t">Graph</span>${kbd('esc')}</div><div class="sb-label nv-lab">Settings</div>
    <ul class="sb-list" style="padding:0">${['General', 'Editor', 'Appearance'].map(t => `<li class="sb-item"><span class="t">${t}</span></li>`).join('')}<li class="sb-item">${ic('i-delu')}<span class="t">Delu</span></li><li class="sb-item is-active">${ic('i-graph')}<span class="t">Connections and graph</span></li>${['Vault and files', 'Shortcuts', 'About'].map(t => `<li class="sb-item"><span class="t">${t}</span></li>`).join('')}</ul></nav>`;
  const legend = [['link', 'links to', 'your [[links]]'], ['sim', 'similar', 'by meaning'], ['q', 'asks the same question', 'by meaning'], ['cite', 'cites', 'your sources'], ['tag', 'shares a tag', 'your tags'], ['sup', 'backs up', 'your key'], ['elab', 'expands on', 'your key'], ['contra', 'pulls against', 'Delu'], ['prop', 'proposed, not yet confirmed', 'your model']];
  const setBody = `<div class="set-body2"><div class="set-h"><h3>Connections and graph</h3><p>Delu connects your notes by what you wrote: links, tags, sources and meaning. It runs on this device. The only thing it adds to a note is a relation you confirm, as a key in the frontmatter.</p></div>
    <div>
      <div class="sec-label">In the editor</div>
      ${srow('Show connections count in the top bar', '“12 connections · 1 tension”, after the Delu status', sw(true))}
      <div class="sec-label" style="margin-top:22px">What Delu looks for</div>
      ${srow('Find similar notes', 'Uses the earlier-note search model. On when earlier-note search is on', sw(true))}
      ${srow('Same-question detection', 'Sentences ending in a question mark, compared by meaning', sw(true))}
      ${srow('How many similar notes per note', '3 to 10', '<span class="stepper"><span>−</span><b>5</b><span>+</span></span>')}
      ${srow('Ignore these folders for similar and same question', 'Notes stay on the graph, with links only', `<span class="fchipx">Journal/ ${ic('i-x')}</span><button class="btn" style="height:24px;font-size:12px">${ic('i-plus')}Folder</button>`)}
      ${srow('Source notes', 'Drives Cites', '<span class="fchipx">type: source</span><span class="fchipx">Reading notes/</span>')}
      <div class="sec-label" style="margin-top:22px">Your relation keys <span style="font-weight:500">· frontmatter keys, each a list of [[wikilinks]]</span></div>
      <div class="keys2">${[['Written when you confirm, and read', [['supports', 'sup', 'backs up'], ['expands_on', 'elab', 'expands on'], ['pulls_against', 'contra', 'pulls against'], ['same_question', 'q', 'same question']]], ['Also read, never written', [['related', null, 'related'], ['up', null, 'related'], ['contradicts', 'contra', 'pulls against'], ['elaborates', 'elab', 'expands on']]]].map(([h, ks]) => `<div><div class="kl">${h}</div><div class="keys">${ks.map(([k, t, l]) => `<code>${k}:</code><span class="ar">→</span><span class="to">${t ? G.smp(t) : G.smp('link')}${l}</span>`).join('')}</div></div>`).join('')}</div>
      <button class="btn" style="height:26px;font-size:12px;margin-bottom:6px">${ic('i-plus')}Add a key</button>
      <div class="sec-label" style="margin-top:22px">How relations are drawn</div>
      <div style="display:grid;max-width:380px;grid-template-columns:34px minmax(0,1fr) auto;gap:9px 10px;align-items:center;font-size:13px">${legend.map(([t, l, s]) => `<span>${G.smp(t)}</span><span>${l}</span><span style="font:400 11px var(--font-mono);color:var(--ink-3)">${s}</span>`).join('')}
</div>
    </div>
    <div>
      <div class="sec-label">Relations from your model</div>
      ${srow('Find relations with your model', 'A separate opt-in from Delu. Sends two short passages per pair, never the library', sw(true))}
      ${srow('Relation checks per hour', 'Their own cap. The cost counts toward the one daily cap you set for Delu', '<span class="stepper"><span>−</span><b>6</b><span>+</span></span>')}
      ${srow('Check the whole library once', 'About 250 checks for 412 notes. You see an estimate before anything is sent', '<button class="btn">Show estimate</button>')}
      ${srow('Confirming writes the relation to the note', 'One key in the frontmatter, as your own edit, with undo. Obsidian shows it as a linked property', '<span style="font-size:12px;color:var(--ink-3)">always on</span><span class="sw is-on is-locked"></span>')}
      <div class="sec-label" style="margin-top:22px">The graph</div>
      ${srow('Lay out the graph on battery', 'Off: new notes appear beside their neighbours until you press Tidy', sw(false))}
      ${srow('Reduce motion', 'The graph appears settled, with no movement', `<span class="input" style="flex:none;width:200px;height:28px;white-space:nowrap"><span>Follows the system</span><span class="end">${ic('i-chev-d')}</span></span>`)}
      ${srow('Rebuild the graph', 'Deletes the cache and rebuilds it. Your decisions in .delu/ are kept', `<button class="btn">${ic('i-refresh')}Rebuild</button>`)}
      <div class="privacy">${ic('i-lock')}<span>Links, tags, sources, areas, layout and paths are worked out on this device with no network. Similar notes use the 30 MB model you already downloaded. Tensions and proposed relations come from Delu, with your model. Its one-line reasons and your decisions live in <span style="font-family:var(--font-mono);font-size:11.5px">.delu/graph/</span>. A relation you confirm is the only thing added to a <span style="font-family:var(--font-mono);font-size:11.5px">.md</span> file: one frontmatter key, never Delu’s words.</span></div>
    </div></div>`;
  frame('settings-connections', 'Settings: connections and graph', 'One section, every row from the spec. Relation checks have their own switch and hourly cap, and share the daily cap with Delu. The keys Confirm writes are listed apart from the ones Delu only reads. The legend under the keys shows every line style, including the dashed one of a proposed relation.',
    `<div class="win win--set2" id="settings-connections" data-theme="light">${setNav}<div class="set-main"><header class="tb nv-tb"><span class="nv" role="group" aria-label="History"><button class="nv-b" aria-label="Back">${ic('n-back')}</button><button class="nv-b" aria-label="Forward" disabled>${ic('n-fwd')}</button></span><div class="crumb">Settings ${ic('i-chev-r')} <b>Connections and graph</b></div></header>${setBody}</div></div>`,
    '<b>Size:</b> drawn at 1440 × 1100 like the other desktop frames. The settings window itself keeps the 1180 × 820 layout of settings.png; there this section is one scrolling column.');
})(G);

// ---------- part e ----------
(function(G){
  const ic = G.ic, kbd = G.kbd, kg = G.kg;
  const frame = (id, title, desc, html, alt) => G.frames.push({ id, title, desc, html, alt });
  const dev = (id, kind, theme, app, cls = '') => `<div class="dev dev--${kind} ${cls}" id="${id}" data-theme="${theme}"><div class="sbar"><span>9:41</span><svg aria-hidden="true" class="i" viewBox="0 0 24 16"><use href="#i-battery"/></svg></div><div class="app">${app}</div><span class="home"></span></div>`;
  const mbar = (title, end = '', back = true) => `<header class="mbar">${back ? `<span class="ib">${ic('i-chev-l')}</span>` : ''}<span class="ttl">${title}</span><span class="end">${end}</span></header>`;
  const row = (cls, ct, gl = '') => `<div class="row ${cls}"><div class="hd"></div><div class="ct">${ct}</div><div class="mc">${gl ? `<div class="gl">${gl}</div>` : ''}</div></div>`;
  const noteTail = `<div class="doc">
    ${row('row--h2 row--first', '<h4 class="h2" style="margin:0">The objection I keep dodging</h4>')}
    ${row('row--p', '<p class="prose"><span class="an k-fallacy">Opponents of reform mostly just want to protect their own free spot at the kerb.</span> Buffalo dropped its minimums in 2017 and the sky stayed where it was. Who pays for the kerb?</p>', kg('fallacy'))}
    ${row('row--p', '<p class="prose">Nobody should be forced to pay for a space they don’t use. <span class="an k-contra">I would happily rent a flat without one.</span></p>', kg('contra'))}
    ${row('row--todo', '<ul class="todo"><li class="is-done"><span class="box">' + ic('i-check') + '</span><span class="prose">Find a source for the cost of a structured space</span></li><li><span class="box"></span><span class="prose">Deal with the spillover objection properly</span></li></ul>')}
  </div>`;
  const flat = [['prop', 'Minimum lot sizes are the same trick', 'proposed'], ['q', 'Newsletter ideas, winter', 'same question'], ['sup', 'Shoup — The High Cost of Free Parking', 'backs up'], ['elab', 'Kerb pricing, a sketch', 'expands on'], ['link', 'Buffalo after the minimums', 'links to'], ['link', 'Checklist before publishing', 'linked from'], ['sim', 'Jacobs — Death and Life of Great American Cities', 'similar']];
  const flatRows = (n = 6) => flat.slice(0, n).map(([t, a, m]) => `<div class="cr"><span style="width:30px;flex:none;display:grid;place-items:center">${G.smp(t)}</span><span class="t">${a}</span><span class="m">${m}</span></div>`).join('');
  const cxSheet = `<div class="sheet is-safe" role="dialog" aria-label="Connections" style="height:506px;overflow:hidden"><div class="grab"></div>
    <div class="cx-h"><b>Connections</b><span class="num">12</span><span class="end"><span class="mseg"><span class="is-on">List</span><span>Graph</span></span></span></div>
    <div class="cx-b">${G.cxGroups({ touch: true, only: ['tension'] })}${flatRows(4)}</div></div>`;
  const noteBar = mbar('Essays', `<span class="cnt" style="margin-right:6px">${ic('i-graph')}12${kg()}</span><span class="cnt">${ic('i-delu')}4</span><span class="ib">${ic('i-more')}</span>`);
  const pcx = (id, theme) => dev(id, 'phone', theme, noteBar + noteTail + cxSheet);
  frame('phone-connections', 'Phone: connections sheet', 'Opened from the chip in the note’s top bar. The sheet rises to content height, at most 60 % of the screen, so the sentence that causes the tension stays in view above it. The tension is a card with the two passages stacked; everything else is one 48 px row per connection, a proposed relation first.',
    pcx('phone-connections', 'light'), '<b>Sheet heights:</b> at content height the groups flatten to rows that carry their relation name, and only a tension keeps its card. Dragging to full height brings back the group headers and quotes.');
  const propSheet = `<div class="sheet is-safe" role="dialog" aria-label="Proposed relation"><div class="grab"></div>
    <div class="ph" style="height:36px">${G.smp('prop')}<span>This note backs up</span><span class="o">proposed · 1 of 2</span></div>
    <div style="font-weight:700;font-size:17px;letter-spacing:-0.015em">${G.PROP.other}</div>
    <div class="pwell"><div class="who">This note</div><p class="q">${G.PROP.qa}</p></div>
    <div class="pwell"><div class="who">Theirs</div><p class="q">${G.PROP.qb}</p></div>
    <div class="chk">${ic('i-check')}both passages found word for word</div>
    <p class="why">${ic('i-delu')}<span>${G.PROP.why}</span></p>
    <div class="pk-acts" style="grid-template-columns:1.1fr 1.2fr .8fr"><button class="btn btn--primary">Confirm</button><button class="btn">Not related</button><button class="btn">Open</button></div>
    <div class="sheet-hint">Confirm adds supports: to this note’s frontmatter. Undo for 8 seconds.</div></div>`;
  frame('phone-proposal', 'Phone: a proposed relation', 'The same card as a sheet, opened from the Proposed row of the Connections sheet. The two passages stack in wells, Delu’s line sits under them in sans, and Confirm is the primary action. After Confirm the sheet closes and a toast offers Undo.',
    dev('phone-proposal', 'phone', 'light', noteBar + noteTail + propSheet));
  frame('phone-proposal-confirmed', 'Phone: confirmed, with undo', 'The toast sits above the dock for 8 seconds. The note’s frontmatter now holds the key; nothing else in the file moved.',
    dev('phone-proposal-confirmed', 'phone', 'light', noteBar + noteTail + G.toast('bottom:calc(var(--safe-b) + 14px)', true)));
  frame('phone-connections-dark', 'Phone: connections sheet, dark', 'Same sheet, dark tokens. The sheet is a lighter surface, not a glow.', pcx('phone-connections-dark', 'dark'));

  // local graph, full screen
  const selcard = `<div class="selcard"><div style="display:flex;align-items:center;gap:10px">${kg()}<span style="font-weight:650;font-size:13.5px;color:var(--k-contra-ink)">Pulls against</span><span style="margin-left:auto;font:400 11.5px var(--font-mono);color:var(--ink-3)">Life admin · 14 Mar</span></div>
    <div style="font-weight:700;font-size:17px;letter-spacing:-0.015em;margin-top:6px">Flat hunt — shortlist</div>
    <div class="hscroll"><div class="well"><div class="who">This note</div><p class="q">I would happily rent a flat without one.</p></div><div class="well"><div class="who">Theirs</div><p class="q">No off-street parking is a dealbreaker. Not doing the permit lottery again.</p></div></div>
    <div style="display:grid;grid-template-columns:1fr 1.3fr 1fr;gap:8px;margin-top:12px"><button class="btn btn--primary" style="justify-content:center">Open</button><button class="btn" style="justify-content:center">Make centre</button><button class="btn" style="justify-content:center">Dismiss</button></div></div>`;
  frame('phone-local-graph', 'Phone: the compass, full screen', 'A pushed screen. The ring grows so the fingers have room, and the two side sectors label under their notes. Tap selects a neighbour and shows its passages in a row you can swipe; double-tap makes it the centre.',
    dev('phone-local-graph', 'phone', 'light', mbar('Connections', `<span class="mseg" style="margin-right:8px"><span>List</span><span class="is-on">Graph</span></span>`) + `<div class="mscreen"><div style="flex:1;display:grid;place-items:center;min-height:0"><div>${G.compass({ w: 358, h: 372, ring: 108, cy: 178, items: G.essayItems('FH'), step: { S: 25, W: 30, E: 30 }, weBelow: true, centreLabel: 'Stop making cities build parking' })}</div></div>${selcard}</div>`),
    '<b>Ring size:</b> 108 px on the phone, against 72 px elsewhere, so the south notes clear the 48 px touch target. <b>Buttons for gestures:</b> “Make centre” does what a double tap does. Pinch zooms this compass, and the Graph, and nothing else.');

  // graph
  const pgraph = G.graph412({ w: 390, h: 698, s: 0.3, cx: 250, cy: 330, mode: 'fit', discs: true, open: ['P'], elabel: false, kw: false, kwFor: 'P', er: 10, amax: 24, alp: { B: [-10, -74], H: [200, 0], C: [-100, 0], P: [0, 58], T: [200, 0] } });
  const graphBar = (f = false) => mbar('Graph', `<span class="ib">${ic('i-search')}</span><span class="ib"${f ? ' style="background:var(--paper-3)"' : ''}>${ic('i-filter')}</span>`);
  const top3 = [['contra', 'Flat hunt — shortlist', 'pulls against'], ['q', 'Newsletter ideas, winter', 'same question'], ['sup', 'Shoup — The High Cost of Free Parking', 'backs up']].map(([t, a, m]) => `<div class="cr"><span style="width:30px;flex:none;display:grid;place-items:center">${t === 'contra' ? kg() : G.smp(t)}</span><span class="t">${a}</span><span class="m">${m}</span></div>`).join('');
  const peekSheet = `<div class="sheet is-safe" role="dialog" aria-label="Selected note"><div class="grab"></div>
    <div class="pk-h"><span style="width:20px;height:20px;border-radius:50%;background:var(--hl);outline:1.5px solid var(--hl-edge);flex:none;margin-top:1px"></span><div><h5>Stop making cities build parking</h5><small>Essays · 12 connections · 1 tension</small></div></div>
    <div class="pk-acts"><button class="btn btn--primary">Open</button><button class="btn">Focus</button><button class="btn">Path</button></div>${top3}</div>`;
  const zoomP = (b) => `<div class="zoom" style="bottom:${b}px" role="group" aria-label="Zoom"><span>${ic('i-plus')}</span><span>${ic('i-minus')}</span><span>${ic('i-fit')}</span></div>`;
  frame('phone-graph', 'Phone: graph', 'Pushed from the library header. Areas stay as discs until you zoom into one; the area that holds your note opens. Tapping a note raises a peek sheet with its three strongest connections. One finger pans, the buttons zoom.',
    dev('phone-graph', 'phone', 'light', graphBar() + `<div class="mscreen"><div class="canvas" style="flex:1">${pgraph}${zoomP(322)}</div>${peekSheet}</div>`),
    '<b>Pinch, settled:</b> pinch-to-zoom is allowed on the Graph and the local graph only. The zoom buttons stay visible, so nothing depends on it. <b>Peek sheet:</b> 308 px, which is what a title, three 44 px actions and three 48 px rows need.');
  const chipsT = (off = []) => G.REL.map(([t, l]) => `<span class="fchip${off.includes(t) ? ' is-off' : ''}">${G.smp(t)}${l}</span>`).join('');
  const frow = (on, l, r) => `<div class="frow"><span class="radio${on ? ' is-on' : ''}"></span><span>${l}</span><span class="r">${r}</span></div>`;
  const filterSheet = `<div class="sheet is-safe" role="dialog" aria-label="Filters"><div class="grab"></div>
    <div class="cx-h"><b>Filters</b><span class="end"><button class="btn btn--ghost" style="height:40px">Reset</button></span></div>
    <div class="fsec" style="padding-top:6px">Show these relations</div><div class="fgrid">${chipsT(['tag'])}</div>
    <div style="margin-top:10px"><span class="fchip is-off">${kg()}Only tensions</span></div>
    <div class="fsec">Scope</div>
    ${frow(true, 'All notes', '412')}${frow(false, 'A folder', `Essays ${ic('i-chev-r')}`)}${frow(false, 'A tag', `#cities ${ic('i-chev-r')}`)}${frow(false, 'Edited in the last 30 days', '58')}
    <div style="display:flex;align-items:center;gap:12px;margin-top:12px"><span style="font:400 11.5px var(--font-mono);color:var(--ink-2)">Tags hidden · 1 type hidden</span><button class="btn btn--primary" style="margin-left:auto;padding:0 22px">Done</button></div></div>`;
  frame('phone-graph-filters', 'Phone: graph filters', 'The chip row moves into a sheet. Each chip still carries its line, so the sheet is also the legend. Scope sits under it: everything, one folder, one tag, or the last 30 days. The sheet says what is hidden before you close it.',
    dev('phone-graph-filters', 'phone', 'light', graphBar(true) + `<div class="mscreen"><div class="canvas" style="flex:1">${pgraph}</div>${filterSheet}</div>`));

  // tensions
  const T = G.TEN;
  const mten = (t, o = {}) => `<div class="mten">${o.swipe ? `<div class="under">Dismiss</div>` : ''}<div class="face"${o.swipe ? ' style="transform:translateX(-104px)"' : ''}>
      <div class="well"><p class="q">${t[0][0]}</p><div class="who" style="margin-top:4px">${t[0][1]} · ${t[0][2]}</div></div><div class="ne">${ic('k-contra')}</div>
      <div class="well"><p class="q">${t[1][0]}</p><div class="who" style="margin-top:4px">${t[1][1]} · ${t[1][2]}</div></div>
      ${t[2] ? `<p class="rq">${ic('i-delu')}<span>${t[2][0]}</span></p>` : ''}</div></div>`;
  frame('phone-tensions', 'Phone: tensions', 'A pushed list. The two passages stack, with the plum glyph between them and Delu’s question underneath. Cards swipe as margin cards do: left to dismiss, right to pin. The second card is caught mid-swipe.',
    dev('phone-tensions', 'phone', 'light', mbar('Tensions', `<span class="cnt" style="margin-right:6px">3</span><span class="ib">${ic('i-filter')}</span>`) + `<div class="mscreen"><div class="mlist">
      <div class="tg-h" style="margin-top:4px">${kg()}<span>Parking reform <span class="ne">≠</span> Flat hunt</span></div><div class="tg-on">on: parking · flat · street</div>
      ${mten(T[0])}${mten(T[1], { swipe: true })}
      <div class="tg-h">${kg()}<span style="min-width:0">In defence of boring software <span class="ne">≠</span> Why I quit tracking habits</span></div><div class="tg-on">on: tool · keep</div>
      ${mten(T[2])}</div><div class="dock"><span class="hint">Swipe left to dismiss · right to pin · tap to open both</span></div></div>`));

  // path
  const pchain = `<div class="chain" style="flex:1">
      <div class="step"><span class="dot cur"></span><span><b>Stop making cities build parking</b><small>Essays · this note</small></span></div>
      <div class="hop"><span class="ln"></span><div class="hb"><div class="rel">${G.smp('link')}links to</div><p class="q">The long version is in Shoup — The High Cost of Free Parking.</p></div></div>
      <div class="step"><span class="dot"></span><span><b>Shoup — The High Cost of Free Parking</b><small>Reading notes</small></span></div>
      <div class="hop"><span class="ln"></span><div class="hb"><div class="rel">${G.smp('sim')}similar <span class="num">0.58</span></div><div class="who">Shoup — The High Cost of Free Parking</div><p class="q">Free parking is a subsidy paid by everyone</p><div class="who" style="margin-top:8px">Flat hunt — shortlist</div><p class="q">the bill is folded into rents</p></div></div>
      <div class="step"><span class="dot"></span><span><b>Flat hunt — shortlist</b><small>Life admin · 14 Mar</small></span></div>
      <div class="frow" style="margin-top:22px"><span>Only use…</span><span class="r">6 of 8 types ${ic('i-chev-r')}</span></div>
      <p style="font-size:13.5px;color:var(--ink-3);line-height:1.45;margin-top:10px">These two also pull against each other directly. That line is left out here, so the path shows what else joins them.</p>
    </div>`;
  frame('phone-path', 'Phone: path', 'The chain alone, top to bottom: a title, the relation, the passage that carries it. The graph is one tap away for anyone who wants to see where the path runs.',
    dev('phone-path', 'phone', 'light', mbar('Path', `<span style="font:400 12px var(--font-mono);color:var(--ink-3);margin-right:14px">2 steps</span>`) + `<div class="mscreen">${pchain}<div class="dock"><button class="btn" style="flex:1;justify-content:center">${ic('i-route')}Another route</button><button class="btn btn--primary" style="flex:1;justify-content:center">${ic('i-graph')}See on graph</button></div></div>`));

  // tablets
  const spHeadT = (path = 'Path') => `<div class="sp-h"><h5>Stop making cities build parking</h5><div class="pth">Essays/stop-making-cities-build-parking.md</div><div class="pth">270 words · created 28 Nov · edited 2 min ago</div>
    <div class="acts" style="display:grid;grid-template-columns:1.3fr 1fr 1fr;gap:8px"><button class="btn btn--primary" style="justify-content:center">Open note ${kbd('↵')}</button><button class="btn" style="justify-content:center">Focus ${kbd('␣')}</button><button class="btn" style="justify-content:center">${path} ${kbd('P')}</button></div>
    <div class="acts"><span style="font-size:13.5px;color:var(--ink-3)">Depth</span><span class="mseg"><span class="is-on">1</span><span>2</span><span>3</span></span>${kbd('[')}${kbd(']')}</div></div>`;
  const tbT = (o = {}) => `<header class="tb"><span class="ib">${ic('i-sidebar')}</span><div class="crumb"><b>Graph</b></div><button class="btn" style="margin-left:4px">All notes ${ic('i-chev-d')}</button><div class="find">${ic('i-search')}<span>Find a note</span>${kbd('/')}</div>${o.seg ? `<span class="mseg"><span class="is-on">Links</span><span>${ic('i-table')}Table</span></span>` : ''}
    <div class="tb-right">${o.seg ? `<span class="tchip">${G.pg()}Proposed <span class="num">3</span></span>` : ''}<span class="tchip">${kg()}Tensions <span class="num">3</span></span><span class="ib">${ic('i-more')}</span></div></header>`;
  const stT = (l) => `<footer class="st">${l.map(s => `<span>${s}</span>`).join('')}<span class="end"><span>on this device</span></span></footer>`;
  const panelT = (ch) => `${spHeadT()}<div class="compass">${G.compass({ w: 379, h: ch, cy: ch / 2 - 14, items: G.essayItems(), axis: false })}</div><div class="cx-b">${G.cxGroups({ touch: true, only: ['tension', 'sameq', 'agree', 'links'] })}</div>`;
  frame('tablet-portrait-graph', 'Tablet portrait: graph with the panel as a drawer', 'Medium width has one pane, so the graph takes all of it and the selected note’s panel slides over from the right as a 380-default drawer on the flat scrim. The chip row scrolls sideways.',
    dev('tablet-portrait-graph', 'tp', 'light', `<div class="graphmain">${tbT()}${G.chips({ keys: false })}<div class="graphbody"><div class="canvas">${G.graph412({ w: 820, h: 1000, s: 0.86, cx: 300, cy: 90, mode: 'focus', lp: { FH: 't' } })}</div></div>${stT(['412 notes · 9 areas', 'focus: Stop making cities build parking · depth 1'])}</div><div class="scrim"></div><aside class="sp mdrawer" aria-label="Selected note">${panelT(206)}</aside>`));
  const tl = (id, theme) => dev(id, 'tl', theme, `<div class="graphmain">${tbT({ seg: true })}${G.chips()}<div class="graphbody has-sp"><div class="canvas">${G.graph412({ w: 840, h: 640, s: 0.74, cx: 235, cy: -75, mode: 'focus', lp: { FH: 't' } })}${G.zoom()}</div><aside class="sp" aria-label="Selected note">${panelT(230)}</aside></div>${stT(['412 notes · 9 areas', 'focus: Stop making cities build parking · depth 1', '12 connections · 9 notes'])}</div>`, 'has-hw');
  frame('tablet-landscape-graph', 'Tablet landscape: graph and panel', 'Expanded width, library closed: the graph and the 380-default panel side by side, as on desktop but at touch size. A hardware keyboard is attached, so key caps show on the chips and the panel’s actions.',
    tl('tablet-landscape-graph', 'light'), '<b>Key hints:</b> key caps show only while a hardware keyboard is attached.');
  frame('tablet-landscape-graph-dark', 'Tablet landscape: graph and panel, dark', 'Dimmed notes sit just above the paper; the focused neighbourhood and its labels carry the contrast.', tl('tablet-landscape-graph-dark', 'dark'));
})(G);

// ---------- part z ----------
(function(G){
  const fig = f => `
<figure class="shot" id="fig-${f.id}">
  <figcaption><h2>${f.title}</h2><p>${f.desc}${f.alt ? `<span class="alt">${f.alt}</span>` : ''}</p></figcaption>
  <div class="stage"><div class="trio"><div class="fwrap" data-frame="${f.id}"><div class="framecap">${f.id}</div>${f.html}</div></div></div>
</figure>`;
  G.page = () => `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Delupad — idea visualisation mockup</title>
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Bricolage+Grotesque:opsz,wght@12..96,400..800&family=Newsreader:ital,opsz,wght@0,6..72,300..600;1,6..72,300..600&family=Geist+Mono:wght@400;500&display=swap" rel="stylesheet">
<style>
/* Companion to mockup.html and mockup-mobile.html: the idea visualisation feature.
 * Tokens, atoms, desktop and device classes are copied from mockup-mobile.html unchanged; everything after "idea visualisation" is new.
 * Rules: design-notes.md §12. Generated by design/mockup-ideas.build.mjs, because the graphs are computed. */
${G.baseCss.replace(/^\s*\/\* Companion to mockup\.html[\s\S]*?\*\/\s*/, '')}
${G.css}
</style>
</head>
<body>
<svg width="0" height="0" style="position:absolute" aria-hidden="true"><defs>${G.baseSymbols}${G.icons}
</defs></svg>
<main class="board">
  <header class="board-head">
    <div>
      <h1 class="wordmark"><mark>delu</mark> pad</h1>
      <p class="lede">Idea visualisation. A list of what this note touches, a small compass around it, a graph of the whole library, the pairs of your own passages that can’t both be true, and the relations Delu proposes for you to confirm.</p>
      <div class="board-tools"><button class="btn" id="flip">Flip every frame to dark</button><span style="color:var(--ink-3);font-size:13px">Design mockup, December 2026. ${G.frames.length} frames, spec §16.</span></div>
    </div>
    <ul class="voices" aria-label="Who is speaking">
      <li><span class="v-serif">Serif is you.</span><span>Every quoted passage on these frames is the writer’s own sentence, word for word.</span></li>
      <li><span class="v-sans">Sans is the app.</span><span>Chrome, relation names, your note titles, and Delu’s question or one-line reason. Delu’s words never enter a note.</span></li>
      <li><span class="v-mono">Mono is the file.</span><span>Paths, keywords lifted from your notes, counts and scores.</span></li>
    </ul>
  </header>
  <div class="legend" aria-label="Relation types" style="font-family:var(--font-ui);font-size:14px;align-items:flex-start">
    ${G.REL.map(([t, l]) => `<span style="display:inline-flex;gap:8px;align-items:center">${G.smp(t)}<span>${l}</span></span>`).join('')}
    <span style="display:inline-flex;gap:8px;align-items:center">${G.svg(22, 22, G.node(11, 11, 9, 'cur'))}<span>The note you are in<small style="display:inline;margin-left:6px">pear means yours, here</small></span></span>
  </div>
  <div class="sizes">
    <div><b>Desktop</b><code>1440 × 1100, wide class</code><br>Sidebar, graph or editor, 380-default panel.</div>
    <div><b>Phone</b><code>390 × 844, compact</code><br>List first. Sheets and pushed screens.</div>
    <div><b>Tablet portrait</b><code>820 × 1180, medium</code><br>Graph full width, panel as a drawer.</div>
    <div><b>Tablet landscape</b><code>1180 × 820, expanded</code><br>Graph plus the 380-default panel, library closed.</div>
  </div>
${G.frames.map(fig).join('\n')}
</main>
<script>
(function(){
  var q=new URLSearchParams(location.search),shot=q.get('shot'),theme=q.get('theme');
  var frames=[].slice.call(document.querySelectorAll('.win,.dev,.crop'));
  if(theme)frames.forEach(function(f){f.setAttribute('data-theme',theme)});
  var el=shot&&document.getElementById(shot);
  if(el){document.body.classList.add('shot-mode');el.closest('.shot').classList.add('is-shot');el.parentNode.classList.add('is-shot');}
  var btn=document.getElementById('flip'),orig=frames.map(function(f){return f.getAttribute('data-theme')}),flipped=false;
  btn.addEventListener('click',function(){flipped=!flipped;frames.forEach(function(f,i){f.setAttribute('data-theme',flipped?(orig[i]==='dark'?'light':'dark'):orig[i])});btn.textContent=flipped?'Flip every frame back':'Flip every frame to dark';});
})();
</script>
</body>
</html>
`;
  fs.writeFileSync(REPO + '/design/mockup-ideas.html', G.page());
  console.log('frames: ' + G.frames.map(f => f.id).join(' '));
})(G);

// ---------- part s: render the frames to PNG (design-notes.md §12.7) ----------
(function(G){
  const arg = process.argv.find(a => a === '--shots' || a.startsWith('--shots='));
  if (!arg) return;
  const only = arg.includes('=') ? arg.split('=')[1].split(',') : null;
  const findChrome = () => {
    if (process.env.CHROME_HEADLESS_SHELL) return process.env.CHROME_HEADLESS_SHELL;
    const base = path.join(os.homedir(), '.cache/puppeteer/chrome-headless-shell');
    if (fs.existsSync(base)) for (const v of fs.readdirSync(base).sort().reverse()) for (const d of fs.readdirSync(path.join(base, v))) { const p = path.join(base, v, d, 'chrome-headless-shell'); if (fs.existsSync(p)) return p; }
    return 'chrome-headless-shell';
  };
  // window = frame + bezel + 48; desktop and phone at 2x, tablets at 1.5x
  const size = id => id === 'desktop-graph-indexing-notice' ? [1240, 378, 2] : id.startsWith('phone-') ? [458, 912, 2] : id.startsWith('tablet-portrait-') ? [896, 1256, 1.5] : id.startsWith('tablet-landscape-') ? [1256, 896, 1.5] : [1488, 1148, 2];
  const chrome = findChrome(), out = REPO + '/design/ideas';
  fs.mkdirSync(out, { recursive: true });
  let magick = true;
  for (const f of G.frames) {
    if (only && !only.includes(f.id)) continue;
    const [w, h, k] = size(f.id), png = `${out}/${f.id}.png`;
    execFileSync(chrome, ['--headless', '--hide-scrollbars', `--force-device-scale-factor=${k}`, `--window-size=${w},${h}`, '--virtual-time-budget=6000', `--screenshot=${png}`, `file://${REPO}/design/mockup-ideas.html?shot=${f.id}`], { stdio: 'ignore' });
    // 256-colour palette, to keep the folder small
    if (magick) try { execFileSync('magick', [png, '+dither', '-colors', '256', '-define', 'png:compression-level=9', 'PNG8:' + png], { stdio: 'ignore' }); } catch { magick = false; console.warn('magick not found: PNGs left as full colour'); }
    console.log('shot: ' + f.id);
  }
})(G);
