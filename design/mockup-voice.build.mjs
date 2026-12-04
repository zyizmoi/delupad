// Builds design/mockup-voice.html: the voice capture flow (docs/spec/specs/voice-capture.md §16).
// Run: node design/mockup-voice.build.mjs
// Add --shots to also render every frame to design/voice/<frame id>.png (needs chrome-headless-shell; set
// CHROME_HEADLESS_SHELL to its path if it is not on PATH; a Puppeteer cache is found by itself), or --shots=id,id for some.
// It copies the <style> and icon <defs> of mockup-mobile.html, so the tokens cannot drift. Rules: DESIGN.md §11b, design/motion.md §4 (Voice capture) and §5 (Delu).
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';
const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const BASE = fs.readFileSync(REPO + '/design/mockup-mobile.html', 'utf8');
const baseCss = BASE.slice(BASE.indexOf('<style>') + 7, BASE.indexOf('</style>')).replace(/^\s*\/\* Companion to mockup\.html[\s\S]*?\*\/\s*/, '');
const baseSymbols = BASE.slice(BASE.indexOf('<defs>') + 6, BASE.indexOf('</defs>'));

// ---------- helpers ----------
const ic = (id, cls = '') => `<svg class="i ${cls}" aria-hidden="true"><use href="#${id}"/></svg>`;
const kbd = k => `<span class="kbd">${k}</span>`;
const kg = (k, cls = '') => `<span class="kg k-${k} ${cls}"><svg class="i" aria-hidden="true"><use href="#k-${k === 'question' ? 'question' : k}"/></svg></span>`;
const frames = [];   // every renderable frame: { id, kind }
const figs = [];     // figures on the board: { id, title, desc, alt, items: [html] }
const fwrap = (id, html) => `<div class="fwrap" data-frame="${id}"><div class="framecap">${id}</div>${html}</div>`;
const fig = (id, title, desc, items, alt) => figs.push({ id, title, desc, alt, items });

// ---------- icons added for the voice frames (16 grid, 1.5 stroke, drawn to match the set: project artwork) ----------
const icons = `
<symbol id="i-mic" viewBox="0 0 16 16"><rect x="5.75" y="1.75" width="4.5" height="7.5" rx="2.25"/><path d="M3.25 7.5a4.75 4.75 0 0 0 9.5 0M8 12.25v2"/></symbol>
<symbol id="i-mic-off" viewBox="0 0 16 16"><path d="M10.25 5.9V4a2.25 2.25 0 0 0-4.2-1.1M5.75 5.75V7a2.25 2.25 0 0 0 3.6 1.8M3.25 7.5a4.75 4.75 0 0 0 7.9 3.55M12.75 7.5c0 .6-.1 1.2-.3 1.7M8 12.25v2M2.25 2.25l11.5 11.5"/></symbol>
<symbol id="i-stop" viewBox="0 0 16 16"><rect x="4" y="4" width="8" height="8" rx="1.75" fill="currentColor" stroke="none"/></symbol>
<symbol id="i-pause" viewBox="0 0 16 16"><path d="M5.75 3.75v8.5M10.25 3.75v8.5"/></symbol>
<symbol id="i-play" viewBox="0 0 16 16"><path d="M5.25 3.5v9l7.25-4.5z"/></symbol>
<symbol id="i-trash" viewBox="0 0 16 16"><path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.5 8.5h6l.5-8.5M6.75 7v4M9.25 7v4"/></symbol>
<symbol id="i-split" viewBox="0 0 16 16"><rect x="3" y="2.75" width="10" height="3" rx="1"/><rect x="3" y="10.25" width="10" height="3" rx="1"/><path d="M1.75 8h1.5M5.25 8h1.5M9.25 8h1.5M12.75 8h1.5"/></symbol>
<symbol id="i-insert" viewBox="0 0 16 16"><path d="M2.5 3.5h11M2.5 12.5h11M7 8h6.5M2.75 6 5 8 2.75 10"/></symbol>
<symbol id="i-arrow-r" viewBox="0 0 16 16"><path d="M3 8h10M9.5 4.5 13 8l-3.5 3.5"/></symbol>
<symbol id="i-next" viewBox="0 0 16 16"><path d="M13 8a5 5 0 1 1-1.6-3.7M13 2.5v3h-3"/></symbol>
<symbol id="i-cloud" viewBox="0 0 16 16"><path d="M4.75 12.5a3 3 0 0 1-.5-5.96 4 4 0 0 1 7.7.96 2.5 2.5 0 0 1-.45 5z"/></symbol>
<symbol id="i-clock" viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.75"/><path d="M8 4.75V8l2.25 1.5"/></symbol>
<symbol id="i-recover" viewBox="0 0 16 16"><path d="M3 8a5 5 0 1 0 1.6-3.7M3 2.5v3h3"/><path d="M8 5.5V8l1.75 1.25"/></symbol>
<symbol id="i-lock-open" viewBox="0 0 16 16"><rect x="3.5" y="7" width="9" height="6.5" rx="1.5"/><path d="M5.5 7V5a2.5 2.5 0 0 1 4.8-1"/></symbol>
<symbol id="i-graph" viewBox="0 0 16 16"><circle cx="4" cy="4.5" r="1.75"/><circle cx="12" cy="6" r="1.75"/><circle cx="6.5" cy="12" r="1.75"/><path d="M5.7 4.9 10.3 5.7M4.6 6.2l1.3 4.1M10.8 7.3 7.7 10.8"/></symbol>
<symbol id="i-download" viewBox="0 0 16 16"><path d="M8 2.5v8M4.5 7 8 10.5 11.5 7M3 13.5h10"/></symbol>
<symbol id="k-question" viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.75"/><path d="M6.35 6.5a1.7 1.7 0 1 1 2.55 1.45c-.6.35-.9.75-.9 1.3"/><path d="M8 11.4h.01"/></symbol>`;

// ---------- Delu's face. The four layers of design/motion.md §5 (pad, corner, eyes, mouth; app: delu_face.rs), cut from the kit's
// small symbol the way scripts/brand-assets.sh cuts the app's, so a change to the kit redraws every face here on the next build.
// In a voice surface Delu is a character, not the app's logo, so it is one colour: the ink of the text beside it (currentColor),
// with the eyes and the mouth showing the surface through (a mask here; the app paints them in the surface's colour).
// Every voice state is a pose of those layers: a scale or a shift, no new drawing. The logo files never change (design/logo/README.md §6). ----------
const KIT = n => [...fs.readFileSync(`${REPO}/design/logo/svg/${n}.svg`, 'utf8').matchAll(/<path[^>]* d="([^"]+)"/g)].map(m => m[1]);
const [K_SOLID, K_EAR] = KIT('delu-pad-symbol-small-black');
const [K_PAD, K_EYE_L, K_EYE_R, K_MOUTH] = K_SOLID.split('Z').map(s => s.trim()).filter(Boolean).map(s => s + ' Z');
const K_WAVE = KIT('delu-pad-symbol-small-worried-black')[0].split('Z').map(s => s.trim()).filter(Boolean)[3] + ' Z';   // the worried mouth (logo README §7)
const U22 = 256 / 22;   // the app's poses are in 22nds of the pad (delu_face.rs)
const around = (ox, oy, sx, sy, dx = 0, dy = 0) => ` transform="translate(${ox + dx} ${oy + dy}) scale(${sx} ${sy}) translate(${-ox} ${-oy})"`;
const posed = (el, t) => t ? `<g${t}>${el}</g>` : el;   // the pose sits on a wrapper, so CSS transform-origin on the layer itself never meets a transform attribute
const FACE = {
  pad: `<path class="pad" d="${K_PAD}"/>`,
  ear: (s = 1) => posed(`<path class="ear" d="${K_EAR}"/>`, s === 1 ? '' : around(192, 64, s, s)),
  shut: (flip) => posed(`<path class="eyes shut" d="${K_EYE_L} ${K_EYE_R}"/>`, flip ? around(128, 136, 1, -1) : ''),
  open: (s = 1, dx = 0, dy = 0) => posed('<g class="eyes open"><ellipse cx="88" cy="138" rx="17" ry="19"/><ellipse cx="168" cy="138" rx="17" ry="19"/></g>', s === 1 && !dx && !dy ? '' : around(128, 138, s, s, dx * U22, dy * U22)),
  mouth: (s = 1, dx = 0) => posed(`<path class="mouth" d="${K_MOUTH}"/>`, s === 1 && !dx ? '' : around(128, 190, s, s, dx * U22, 0)),
  wave: () => `<path class="mouth wave" d="${K_WAVE}"/>`,
};
// Each pose is [corner, eyes, mouth], with the numbers of Held::pose in delu_face.rs. The mouth closes up when Delu attends and opens when it is moved.
// dream: the logo, at rest. listen: "perk up", held (eyes wide, corner standing, mouth shut small). hear: still listening, eyes level, the mouth let go.
// write and look: eyes down on the words, lips together. hmm: "sheepish", held (eyes down and away, corner drooped, mouth pursed aside). gotit: glad eyes and an open "o", for the hop.
const POSE = {
  dream: () => [FACE.ear(), FACE.shut(), FACE.mouth()], listen: () => [FACE.ear(1.25), FACE.open(1.18), FACE.mouth(0.6)], hear: () => [FACE.ear(1.25), FACE.open(), FACE.mouth()],
  write: () => [FACE.ear(), FACE.open(1, 0, 1.1), FACE.mouth(0.7)], look: () => [FACE.ear(), FACE.open(1, 0, 1.1), FACE.mouth(0.7)], hmm: () => [FACE.ear(0.7), FACE.open(1, -1.2, 1.1), FACE.mouth(0.6, 0.6)],
  gotit: () => [FACE.ear(), FACE.shut(true), FACE.mouth(1.2)],
  // worry: something Delu tried went wrong. The kit's worried face: the logo with a soft wave for a mouth (Held::Worried).
  worry: () => [FACE.ear(), FACE.shut(), FACE.wave()],
};
let padN = 0;
const pad = (state = 'dream', size = 28, cls = '') => { const id = 'vn-pad-' + (++padN), [ear, eyes, mouth] = POSE[state]();
  return `<svg class="vn-pad ${cls}" data-pad="${state}" width="${size}" height="${size}" viewBox="14 6 232 232" aria-hidden="true"><mask id="${id}" maskUnits="userSpaceOnUse" x="-40" y="-40" width="336" height="336"><g fill="#fff">${FACE.pad}${ear}</g><g fill="#000">${eyes}${mouth}</g></mask><rect x="-40" y="-40" width="336" height="336" fill="currentColor" mask="url(#${id})"/></svg>`; };
// The springs of design/motion.md §2, as CSS linear() curves: a damped step response over a fixed time, ending at exactly 1.
const spring = z => { const w = 6.9 / z, wd = w * Math.sqrt(1 - z * z); return t => t >= 1 ? 1 : 1 - Math.exp(-z * w * t) * (Math.cos(wd * t) + z / Math.sqrt(1 - z * z) * Math.sin(wd * t)); };
const linear = f => 'linear(' + Array.from({ length: 49 }, (_, i) => f(i / 48).toFixed(4)).join(',') + ')';
const SPRING = { soft: linear(spring(0.82)), pop: linear(spring(0.6)), hop: linear(spring(0.42)) };


// ---------- CSS added on top of the copied mockup CSS ----------
const css = `
/* ================= voice capture (docs/spec/specs/voice-capture.md §16, DESIGN.md §11b) ================= */
/* No new colours. These names only say which existing token a voice part uses. */
:root,[data-theme="light"],[data-theme="dark"]{
  --vn-live:var(--ink); --vn-live-ink:var(--paper);   /* the mic while it is open: the "on" of a switch, never red */
  --vn-ghost:var(--rule-2);                            /* dashed: the voice note before it is filed (spec §8.3) */
  --vn-proposed:var(--ink-4);                          /* dashed: Delu's suggestion, not yet yours (as proposed relations) */
  --vn-unsure:var(--ink-3);                            /* a word the speech engine was unsure of, in the card only */
  --vn-meter:var(--ink); --vn-meter-off:var(--rule-2);
  /* motion tokens of design/motion.md §2 that the base sheet does not carry yet */
  --dur-exit:120ms; --dur-medium:240ms; --dur-beat:560ms; --nudge:1px; --shift-s:4px; --shift-m:8px; --hop:3px;
  --spring-pop:${SPRING.pop}; --spring-hop:${SPRING.hop};
}
.fwrap .win,.fwrap .crop{margin:0}
.framecap b{color:var(--ink-2);font-weight:500}
.alt{display:block;margin-top:6px;color:var(--ink-3);font-size:13.5px}
.alt b{font-weight:650;color:var(--ink-2)}
.mono{font-family:var(--font-mono);font-variant-numeric:tabular-nums}
.serif{font-family:var(--font-prose)}
.toast{position:absolute;bottom:20px;z-index:var(--z-pop);display:flex;align-items:center;gap:10px;min-width:356px;height:44px;padding:0 8px 0 12px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-md);box-shadow:var(--shadow-pop);font-size:13px;color:var(--ink);white-space:nowrap}
.toast svg.i{color:var(--ink-3);flex:none}
.toast i{font-style:normal;font-weight:650}
.toast .btn{height:28px}
.toast .btn:first-of-type{margin-left:auto}
.dev .toast{left:16px;right:16px;min-width:0;height:52px;font-size:14.5px;bottom:calc(var(--safe-b) + 70px)}
.dev .toast .btn{height:40px;padding:0 12px}
.dev .toast span.tx{overflow:hidden;text-overflow:ellipsis;min-width:0}
.dev--tp .toast{left:50%;right:auto;transform:translateX(-50%);min-width:420px;bottom:16px}

/* --- the mic control: one control, in the top bar, the phone dock and the library header --- */
.vn-mic .t{font:500 11.5px var(--font-mono);font-variant-numeric:tabular-nums}
.vn-mic.is-hover{background:var(--paper-3)}
.vn-mic.is-press{background:var(--paper-3);transform:translateY(1px)}
.vn-mic.is-live,.vn-mic.is-hold,.vn-mic.is-locked,.dock .round.vn-mic.is-live,.dock .round.vn-mic.is-hold,.dock .round.vn-mic.is-locked{background:var(--vn-live);border-color:var(--vn-live);color:var(--vn-live-ink)}
.vn-mic.is-live svg.i,.vn-mic.is-hold svg.i,.vn-mic.is-locked svg.i{color:var(--vn-live-ink)}
.vn-mic.is-hold{outline:2px solid var(--ink);outline-offset:2px}
.vn-mic.is-blocked,.dock .round.vn-mic.is-blocked{background:var(--paper-2);color:var(--ink-3)}
.vn-mic.is-na,.dock .round.vn-mic.is-na{background:var(--paper-2);color:var(--ink-4);border-color:var(--rule);cursor:not-allowed}
.vn-mic.is-na svg.i,.vn-mic.is-blocked svg.i{color:inherit}
.ib.vn-mic.is-live{border-radius:50%;width:40px;height:40px;margin:4px}
.vn-tip{position:absolute;z-index:var(--z-pop);background:var(--ink);color:var(--paper);font-size:12px;font-weight:500;padding:5px 6px 5px 9px;border-radius:var(--r-sm);white-space:nowrap;display:flex;gap:8px;align-items:center}
.vn-tip .kbd{background:transparent;border-color:var(--ink-3);color:var(--paper-3)}
.vn-tip small{color:var(--ink-4);font-size:12px}

/* --- the pad --- */
.vn-pad{display:block;flex:none;color:var(--ink)}
.vn-padtile{width:44px;height:44px;border-radius:var(--r-md);background:var(--paper-3);display:grid;place-items:center}

/* --- level: a line of pencil strokes that ink in with the voice. Still when the room is quiet --- */
.vn-meter{display:flex;align-items:center;gap:3px;height:16px}
.vn-meter i{width:3px;border-radius:1.5px;background:var(--vn-meter-off);flex:none}
.vn-meter i.on{background:var(--vn-meter)}
.vn-meter.is-dot i{display:none}
.vn-meter.is-dot::before{content:"";width:8px;height:8px;border-radius:50%;background:var(--vn-meter-off)}
.vn-meter.is-dot.on::before{background:var(--vn-meter)}

/* --- surfaces: a popover under the top-bar mic on wide screens, a sheet on the phone, a docked card on the portrait tablet --- */
.vn-pop{position:absolute;z-index:var(--z-pop);top:6px;right:14px;width:404px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-lg);box-shadow:var(--shadow-pop);font-size:13px;line-height:1.4;color:var(--ink)}
.vn-pop.is-narrow{width:340px}
.vn-h{display:flex;align-items:center;gap:10px;padding:12px 10px 0 14px;min-height:40px}
.vn-h b{font-weight:650;font-size:13.5px}
.vn-h .t{font:500 12px var(--font-mono);font-variant-numeric:tabular-nums;color:var(--ink-2)}
.vn-h .m{margin-left:auto;font:400 11px var(--font-mono);color:var(--ink-3);white-space:nowrap}
.vn-h .btn--icon{margin-left:2px}
.vn-h .m+.btn--icon{margin-left:0}
.vn-sub{padding:0 14px 0 52px;margin-top:-4px;color:var(--ink-2);font-size:12.5px}
.vn-b{padding:10px 14px 14px}
.vn-live{font-family:var(--font-prose);font-size:17px;line-height:1.45;font-weight:var(--prose-w);color:var(--ink);font-variant-numeric:oldstyle-nums}
.vn-live .old{color:var(--ink-3)}
.vn-live .part{color:var(--ink-3)}
.vn-live.is-clip{max-height:calc(1.45em * 5);overflow:hidden;display:flex;flex-direction:column;justify-content:flex-end}
.vn-row2{display:flex;align-items:center;gap:10px;margin:2px 0 10px}
.vn-row2 .m{font:400 11px var(--font-mono);color:var(--ink-3)}
.vn-acts{display:flex;gap:6px;align-items:center;margin-top:12px}
.vn-acts .sp{flex:1}
.vn-foot{display:flex;gap:12px;align-items:center;padding:8px 14px;border-top:1px solid var(--rule);background:var(--paper-2);border-radius:0 0 13px 13px;font:400 11px var(--font-mono);color:var(--ink-3);white-space:nowrap}
.vn-foot .end{margin-left:auto}
.vn-foot svg.i{width:13px;height:13px}
.vn-note{display:flex;gap:8px;align-items:flex-start;margin-top:10px;padding:8px 10px;border-radius:var(--r-sm);background:var(--well);font-size:12.5px;color:var(--ink-2);line-height:1.45}
.vn-note svg.i{margin-top:1px;color:var(--ink-3)}
.vn-note .btn{margin-left:auto;flex:none}

/* --- the filing card --- */
.vn-target{display:grid;grid-template-columns:18px minmax(0,1fr) auto;gap:10px;align-items:center;min-height:44px;padding:6px 8px 6px 10px;border:1px solid var(--rule-2);border-radius:var(--r-md);background:var(--raised)}
.vn-target>svg.i{color:var(--ink-3)}
.vn-target b{display:block;font-weight:650;font-size:13.5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.vn-target small{display:block;font:400 11px var(--font-mono);color:var(--ink-3)}
.vn-target .r{display:flex;align-items:center;gap:6px;color:var(--ink-3);font-size:12px}
.vn-target.is-sel{border-color:var(--ink);outline:1px solid var(--ink)}
.vn-target+.vn-target{margin-top:6px}
.vn-opts{display:grid;gap:1px}
.vn-opt{display:grid;grid-template-columns:auto minmax(0,1fr) auto;gap:10px;align-items:center;min-height:34px;padding:0 8px;border-radius:var(--r-sm);color:var(--ink-2)}
.vn-opt b{font-weight:550;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.vn-opt small{font:400 11px var(--font-mono);color:var(--ink-3);white-space:nowrap}
.vn-opt.is-sel{background:var(--paper-3);color:var(--ink)}
.vn-opt.is-sel b{font-weight:650}
.vn-opt svg.i{color:var(--ink-3)}
.vn-lbl{font-size:12px;font-weight:600;color:var(--ink-3);margin:12px 0 6px}
.vn-lbl:first-child{margin-top:0}
.vn-why{display:grid;grid-template-columns:auto minmax(0,1fr);gap:8px;align-items:baseline;margin-top:8px;padding:7px 10px;border-radius:var(--r-sm);background:var(--well)}
.vn-why .k{font:400 11px var(--font-mono);color:var(--ink-3)}
.vn-why q{font-family:var(--font-prose);font-size:15px;line-height:1.38;quotes:none;color:var(--ink)}
.vn-spot{display:flex;align-items:center;gap:8px;margin-top:10px;color:var(--ink-2);font-size:12.5px;min-height:28px}
.vn-spot>svg.i{color:var(--ink-3)}
.vn-spot i{font-family:var(--font-prose);font-size:14.5px;color:var(--ink)}
.vn-spot .x{white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0}
.vn-spot .end{margin-left:auto;display:flex;gap:2px;flex:none}
.vn-spot .btn{height:26px;padding:0 8px;font-size:12px}
.vn-prev{margin-top:4px}
.vn-ctx{font-family:var(--font-prose);font-size:14.5px;line-height:1.4;color:var(--ink-3);padding:0 11px;display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow:hidden}
.vn-ctx.one{-webkit-line-clamp:1}
.vn-ctx.is-h{font-family:var(--font-ui);font-weight:700;font-size:14px;letter-spacing:-0.01em}
.vn-ghost{margin:6px 0;padding:8px 10px;border:1px dashed var(--vn-ghost);border-radius:var(--r-sm);font-family:var(--font-prose);font-size:16px;line-height:1.45;font-weight:var(--prose-w);color:var(--ink);font-variant-numeric:oldstyle-nums}
.vn-ghost.clamp>span{display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:4;overflow:hidden}
.vn-ghost.clamp2>span{-webkit-line-clamp:2}
.vn-ghost.is-edit{border-style:solid;border-color:var(--rule-3)}
.vn-low{color:var(--vn-unsure);text-decoration:underline dotted 1px var(--vn-unsure);text-underline-offset:4px;text-decoration-skip-ink:none}
.vn-said{display:flex;align-items:center;gap:8px;font-size:12px;color:var(--ink-3);margin-top:2px}
.vn-said u{color:var(--ink-2);text-decoration-color:var(--rule-2);text-underline-offset:3px}
.vn-menu{position:absolute;z-index:calc(var(--z-pop) + 1);width:240px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-md);box-shadow:var(--shadow-pop);padding:6px;font-size:13px}
.vn-menu .mr{display:flex;align-items:center;gap:10px;height:30px;padding:0 8px;border-radius:var(--r-sm)}
.vn-menu .mr svg.i{color:var(--ink-3)}
.vn-menu .mr .kbd{margin-left:auto}
.vn-menu .mr.is-sel{background:var(--paper-3)}
.vn-menu .mr.is-del{color:#e7000b}
[data-theme="dark"] .vn-menu .mr.is-del{color:#ff6467}
.vn-menu .mr.is-del svg.i{color:inherit}
.vn-menu .mh{padding:6px 8px 8px;font:400 11px var(--font-mono);color:var(--ink-3);border-bottom:1px solid var(--rule);margin:0 -6px 6px;padding-left:14px}
.vn-menu hr{border:0;border-top:1px solid var(--rule);margin:6px -6px}
/* the title of a new note: the field is yours; Delu's suggestion is dashed and sans until you take it */
.vn-field{display:flex;align-items:center;gap:8px;min-height:36px;padding:6px 10px;border:1px solid var(--rule-3);border-radius:var(--r-sm);background:var(--raised);font-weight:650;font-size:14px;letter-spacing:-0.01em;line-height:1.3}
.vn-lbl{display:flex;align-items:baseline}
.vn-lbl .src{margin-left:auto;font:400 11px var(--font-mono);letter-spacing:0;color:var(--ink-3);white-space:nowrap}
.vn-sugg{display:grid;grid-template-columns:16px minmax(0,1fr) auto;gap:8px;align-items:center;margin-top:6px;min-height:44px;padding:5px 6px 5px 10px;border:1px dashed var(--vn-proposed);border-radius:var(--r-sm);color:var(--ink-2)}
.vn-sugg>svg.i{color:var(--ink-3)}
.vn-sugg small{display:block;font-size:11.5px;color:var(--ink-3);font-weight:500;line-height:1.3}
.vn-sugg .t{display:block;font-weight:500;font-size:14px;color:var(--ink-2);line-height:1.3}
.vn-sugg .btn{height:28px}
.vn-sugg.is-wait,.vn-sugg.is-taken{border-color:transparent;padding-left:0;grid-template-columns:minmax(0,1fr) auto;font:400 11px var(--font-mono);color:var(--ink-3)}
.vn-sugg.is-taken u{color:var(--ink-2);text-decoration-color:var(--rule-2);text-underline-offset:3px;cursor:pointer}
.vn-in{display:flex;align-items:center;gap:8px;margin-top:8px;font-size:12.5px;color:var(--ink-2)}
.vn-in .btn{height:26px;padding:0 8px;font-size:12px;font-family:var(--font-mono);font-weight:500}
.vn-wr{margin-top:10px;font:400 11px var(--font-mono);color:var(--ink-3)}
.vn-wr code{font:500 11px var(--font-mono);color:var(--ink-2)}
/* a voice note about two or three things */
.vn-part{display:grid;grid-template-columns:22px minmax(0,1fr);gap:10px}
.vn-part .no{width:22px;height:22px;border-radius:var(--r-sm);background:var(--paper-3);display:grid;place-items:center;font:500 11px var(--font-mono);color:var(--ink-2);margin-top:8px}
.vn-part .vn-ghost{margin:0 0 6px;font-size:15px}
.vn-to{display:flex;align-items:center;gap:8px;font-size:12.5px;color:var(--ink-2);min-height:26px}
.vn-to b{font-weight:650;color:var(--ink);white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0}
.vn-to small{font:400 11px var(--font-mono);color:var(--ink-3);white-space:nowrap}
.vn-to svg.i{color:var(--ink-3)}
.vn-to .end{margin-left:auto;color:var(--ink-3);display:flex}
.vn-gap{display:flex;align-items:center;gap:8px;margin:8px 0 8px 32px;font:400 11px var(--font-mono);color:var(--ink-3);white-space:nowrap}
.vn-gap::before,.vn-gap::after{content:"";flex:1;height:1px;background:var(--rule)}

/* --- the picker --- */
.vn-pick{position:absolute;z-index:calc(var(--z-pop) + 1);width:404px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-lg);box-shadow:var(--shadow-pop);font-size:13px;overflow:hidden}
.vn-pick .pal-in{height:44px;font-size:15px;padding:0 12px;gap:10px}
.vn-pick .pal-in svg{width:16px;height:16px}
.vn-pick .sec{padding:10px 14px 4px;font-size:12px;font-weight:600;color:var(--ink-3)}
.vn-pick .list{padding:0 6px 6px;display:grid;gap:1px}
.vn-pr{display:grid;grid-template-columns:18px minmax(0,1fr) auto;gap:10px;align-items:center;min-height:36px;padding:5px 8px;border-radius:var(--r-sm)}
.vn-pr>svg.i{color:var(--ink-3)}
.vn-pr b{font-weight:600;display:block;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.vn-pr b u{text-decoration:none;font-weight:750;background:var(--hl-mark);border-radius:2px}
.vn-pr q{display:block;font-family:var(--font-prose);font-size:14.5px;line-height:1.35;color:var(--ink-2);quotes:none;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.vn-pr q::before{content:"matches  ";font:400 11px var(--font-mono);color:var(--ink-3)}
.vn-pr small{font:400 11px var(--font-mono);color:var(--ink-3);white-space:nowrap}
.vn-pr.is-sel{background:var(--paper-3)}

/* --- show in note: the voice note as a ghost block between real blocks. It is an overlay, not in the file --- */
.vn-ingh{position:relative;border:1px dashed var(--vn-ghost);border-radius:var(--r-sm);margin:-8px -12px;padding:7px 11px}
.vn-ingh .tag{position:absolute;top:-9px;left:10px;background:var(--paper);padding:0 6px;font:400 11px var(--font-mono);color:var(--ink-3);white-space:nowrap}
.vn-ingh.is-lift{background:var(--raised);border-style:solid;border-color:var(--rule-2);box-shadow:var(--shadow-pop)}
.vn-ingh.is-lift .tag{background:var(--raised)}
.vn-alt{height:0;border-top:1px dashed var(--rule-2);position:relative;margin:14px 0 -2px}
.vn-alt>span{position:absolute;right:0;top:-10px;background:var(--paper);padding:0 0 0 8px;font:400 11px var(--font-mono);color:var(--ink-3);display:flex;gap:6px;align-items:center}
.vn-bar{position:absolute;left:50%;bottom:20px;transform:translateX(-50%);z-index:var(--z-pop);display:flex;align-items:center;gap:6px;height:44px;padding:0 8px 0 14px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-md);box-shadow:var(--shadow-pop);font-size:13px;white-space:nowrap}
.vn-bar .x{color:var(--ink-2);margin-right:8px}
.vn-bar .x i{font-family:var(--font-prose);font-size:14.5px;color:var(--ink)}
.vn-bar .sep{width:1px;height:20px;background:var(--rule-2);margin:0 4px}
.dev .vn-bar{height:60px;padding:0 6px 0 8px;border-radius:var(--r-lg);bottom:calc(var(--safe-b) + 10px);left:12px;right:12px;transform:none;font-size:14.5px}
.dev .vn-bar .sp{flex:1}
.dev--tp .vn-bar{left:50%;right:auto;transform:translateX(-50%);min-width:520px;bottom:16px}
.row.is-tucked .prose{outline:1px solid var(--rule-3);outline-offset:7px;border-radius:2px}

/* --- sheets and dialogs: why the mic, and where the voice goes --- */
.vn-dlg{position:absolute;z-index:calc(var(--z-modal) + 1);left:50%;top:210px;transform:translateX(-50%);width:448px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-lg);box-shadow:var(--shadow-pop);padding:22px 22px 18px;font-size:14px;line-height:1.5}
.vn-dlg h4,.vn-sh h4{margin:14px 0 6px;font-size:19px;font-weight:700;letter-spacing:-0.02em;line-height:1.2;color:var(--ink)}
.vn-dlg p,.vn-sh p{color:var(--ink-2)}
.vn-flow{display:flex;align-items:center;gap:8px;flex-wrap:wrap;margin-top:14px;padding:9px 12px;border-radius:var(--r-sm);background:var(--well);font:400 11.5px var(--font-mono);color:var(--ink-2)}
.vn-flow svg.i{width:13px;height:13px;color:var(--ink-3)}
.vn-flow b{font-weight:500;color:var(--ink)}
.vn-dlg .vn-acts{margin-top:18px}
.vn-choice{display:grid;grid-template-columns:18px minmax(0,1fr) auto;gap:12px;align-items:center;padding:10px 4px;border-top:1px solid var(--rule)}
.vn-choice:first-of-type{margin-top:12px}
.vn-choice>svg.i{color:var(--ink-3)}
.vn-choice b{display:block;font-weight:650;font-size:13.5px;color:var(--ink)}
.vn-choice small{display:block;font-size:12.5px;color:var(--ink-3);line-height:1.4}
.vn-choice .chev{color:var(--ink-3)}
.vn-sh.sheet{padding-bottom:calc(var(--safe-b) + 10px)}
.vn-sh .vn-acts{display:grid;gap:8px;margin-top:16px}
.vn-sh .vn-acts .btn{height:48px;justify-content:center;font-size:15px}
.vn-sh .vn-flow{font-size:12px}
.vn-sh .vn-choice{padding:12px 0;min-height:60px}
.vn-sh .vn-choice b{font-size:15px}
.vn-sh .vn-choice small{font-size:13px}

/* --- touch: the listening sheet, the card as a sheet, hold to talk --- */
.vn-sheet{padding:8px 18px calc(var(--safe-b) + 8px)}
.vn-sheet .vn-h{padding:0;min-height:44px;gap:12px}
.vn-sheet .vn-h b{font-size:16px}
.vn-sheet .vn-h .t{font-size:13.5px}
.vn-sheet .vn-h .m{font-size:11.5px}
.vn-sheet .vn-sub{padding:0 0 0 48px;font-size:14px;margin-top:-6px}
.vn-sheet .vn-live{font-size:18.5px;line-height:1.45}
.vn-sheet .vn-live.is-clip{max-height:calc(1.45em * 6)}
.vn-sheet .vn-meter{margin:6px 0 12px 48px}
.vn-big{display:grid;grid-template-columns:1fr auto 1fr;align-items:center;margin-top:18px}
.vn-big .stop{width:68px;height:68px;border-radius:50%;background:var(--vn-live);color:var(--vn-live-ink);display:grid;place-items:center}
.vn-big .stop svg.i{width:28px;height:28px}
.vn-big .side{display:grid;justify-items:center;gap:4px;font-size:12.5px;color:var(--ink-2);font-weight:550}
.vn-big .side .round{width:48px;height:48px;border-radius:50%;border:1px solid var(--rule-2);background:var(--raised);display:grid;place-items:center;color:var(--ink)}
.vn-big .side .round svg.i{width:20px;height:20px}
.vn-big .mid{display:grid;justify-items:center;gap:4px;font-size:12.5px;font-weight:650}
.vn-cap{text-align:center;margin-top:10px;font:400 11.5px var(--font-mono);color:var(--ink-3)}
.vn-sheet .vn-target{min-height:52px;padding:6px 10px 6px 12px}
.vn-sheet .vn-target b{font-size:15px}
.vn-sheet .vn-target small{font-size:11.5px}
.vn-sheet .vn-why{margin-top:8px}
.vn-sheet .vn-why q{font-size:16px}
.vn-sheet .vn-spot{font-size:14px;min-height:44px;margin-top:4px}
.vn-sheet .vn-spot i{font-size:16px}
.vn-sheet .vn-spot .btn{height:40px;font-size:13.5px;padding:0 10px}
.vn-sheet .vn-ctx{font-size:15px;padding:0 13px}
.vn-sheet .vn-ghost{font-size:16.5px;padding:8px 12px}
.vn-sheet .vn-acts3{display:grid;grid-template-columns:1.35fr 1.25fr .8fr;gap:8px;margin-top:12px}
.vn-sheet .vn-acts3 .btn{height:48px;justify-content:center;font-size:14.5px;padding:0 6px}
.vn-sheet .vn-opt{min-height:48px;font-size:15px;padding:0 10px;border-radius:var(--r-md)}
.vn-sheet .vn-opt small{font-size:11.5px}
.vn-sheet .vn-lbl{font-size:12.5px;font-weight:650;margin:12px 0 4px}
.vn-sheet .vn-field{min-height:48px;font-size:15.5px;border-radius:var(--r-md);padding:6px 12px}
.vn-sheet .vn-sugg{min-height:56px;border-radius:var(--r-md);padding:6px 6px 6px 12px}
.vn-sheet .vn-sugg .t{font-size:15.5px}
.vn-sheet .vn-sugg small{font-size:12.5px}
.vn-sheet .vn-sugg .btn{height:44px}
.vn-sheet .vn-sugg.is-wait,.vn-sheet .vn-sugg.is-taken{font-size:11.5px;padding-left:0}
.vn-sheet .vn-in{font-size:14px}
.vn-sheet .vn-in .btn{height:36px;font-size:12.5px}
.vn-sheet .vn-wr{font-size:11.5px}
.vn-sheet .vn-part .vn-ghost{font-size:15.5px}
.vn-sheet .vn-to{font-size:14px;min-height:36px}
.vn-sheet .vn-note{font-size:13.5px}
.vn-sheet .vn-foot{margin:12px -18px calc(-1 * var(--safe-b) - 8px);padding:8px 18px calc(var(--safe-b) + 2px);border-radius:0;font-size:11.5px}
.dev--tp .vn-dock{position:absolute;z-index:300;left:50%;bottom:16px;transform:translateX(-50%);width:620px;border:1px solid var(--rule-2);border-radius:22px;padding:8px 20px 14px}
.dev--tp .vn-dock .vn-foot{margin:12px -20px -14px;border-radius:0 0 21px 21px;padding:8px 20px}
.dev--tp .vn-pop{width:440px;top:6px;right:10px;font-size:14.5px}
.dev--tp .vn-pop .vn-live{font-size:18px}
.dev--tp .vn-pop .vn-h b{font-size:15px}
/* hold to talk: the lock rail above the thumb, the way out to the side */
.vn-holdbar{flex:1;min-width:0;height:48px;display:flex;align-items:center;gap:10px;padding:0 4px 0 8px;white-space:nowrap}
.vn-holdbar .t{font:500 13.5px var(--font-mono);font-variant-numeric:tabular-nums}
.vn-holdbar .x{margin-left:auto;flex:none;display:flex;align-items:center;gap:4px;color:var(--ink-3);font-size:13.5px;font-weight:550}
.vn-rail{position:absolute;z-index:320;width:56px;border-radius:28px;background:var(--raised);border:1px solid var(--rule-2);box-shadow:var(--shadow-pop);display:flex;flex-direction:column;align-items:center;padding:12px 0 10px;gap:6px;color:var(--ink-3)}
.vn-rail .lk{width:36px;height:36px;border-radius:50%;display:grid;place-items:center;color:var(--ink-2)}
.vn-rail.is-on .lk{background:var(--vn-live);color:var(--vn-live-ink)}
.vn-rail svg.i{width:18px;height:18px}
.vn-hint{position:absolute;z-index:320;font-size:12.5px;font-weight:550;color:var(--ink-2);background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-pill);padding:5px 12px;white-space:nowrap}
.vn-strip{flex:none;background:var(--raised);border-top:1px solid var(--rule-2);padding:10px 18px 12px}
.vn-strip .vn-live{font-size:17.5px}
.vn-strip .vn-row2{margin:0 0 6px}

/* --- unfiled --- */
.vn-page{padding:28px 40px 0;max-width:800px;overflow:hidden}
.vn-page h3,.vn-uh h3{font-size:28px;font-weight:750;letter-spacing:-0.025em;line-height:1.1}
.vn-page .intro{color:var(--ink-2);font-size:14.5px;margin:6px 0 20px;max-width:64ch}
.vn-u{display:grid;grid-template-columns:minmax(0,1fr) auto;gap:4px 16px;align-items:center;padding:14px 0;border-top:1px solid var(--rule)}
.vn-u .q{font-family:var(--font-prose);font-size:18px;line-height:1.4;font-weight:var(--prose-w);display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow:hidden}
.vn-u .m{grid-column:1;font:400 11px var(--font-mono);color:var(--ink-3);display:flex;gap:6px;flex-wrap:wrap}
.vn-u .st8{grid-column:1;display:flex;gap:6px;align-items:center;font-size:12.5px;font-weight:600;color:var(--ink-2)}
.vn-u .st8 svg.i{width:14px;height:14px;color:var(--ink-3)}
.vn-u .acts{grid-column:2;grid-row:1 / span 3;display:flex;gap:6px}
.vn-u.is-kf{outline:2px solid var(--focus);outline-offset:6px;border-radius:2px}
.vn-u .wait{font-size:14px;color:var(--ink-2)}
.vn-u .q,.vn-u .wait{grid-column:1}
.vn-banner{display:flex;align-items:center;gap:10px;min-height:36px;padding:4px 10px 4px 20px;background:var(--paper-2);border-bottom:1px solid var(--rule);font-size:12.5px;color:var(--ink-2)}
.vn-banner i{font-style:normal;font-weight:650;color:var(--ink)}
.vn-banner .btn{height:24px;padding:0 8px;font-size:12px}
.vn-banner .x{margin-left:auto;color:var(--ink-3);display:grid;place-items:center;width:24px;height:24px}
.dev .vn-u{padding:12px 18px;gap:4px 10px}
.dev .vn-u .q{font-size:17.5px}
.dev .vn-u .m{font-size:11.5px}
.dev .vn-u .st8{font-size:13.5px}
.dev .vn-uh{padding:4px 18px 12px}
.dev .vn-uh p{color:var(--ink-2);font-size:14.5px;margin-top:6px;line-height:1.45}
.dev--tp .vn-u{padding:14px 0}
.dev--tp .vn-page{padding:22px 36px 0;max-width:none;margin:0 auto;width:692px}

/* --- settings, voice --- */
.vn-set{padding:26px 40px 0;display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1fr);gap:0 48px;align-content:start}
.vn-set .set-h{grid-column:1/-1}
.vn-set .grp{margin-bottom:22px}
.vn-set .opt{border-top:1px solid var(--rule);padding:5px 0;min-height:40px}
.vn-set .opt:first-of-type{border-top:0}
.vn-set .opt>span{min-width:0}
.vn-set .opt small{display:block;margin:1px 0 0;line-height:1.4}
.vn-set .opt .sw,.vn-set .opt .seg,.vn-set .opt .btn,.vn-set .opt .kbd,.vn-set .opt .stepper{margin-left:auto;flex:none}
.vn-set .seg{grid-auto-flow:column;grid-template-columns:none;grid-auto-columns:minmax(52px,auto)}
.vn-set .seg div{padding:0 10px;height:26px}
.vn-eng{display:grid;gap:2px}
.vn-eng .prov-row small{white-space:normal}
.dev .vn-set{display:block;padding:4px 20px 0}
.dev .vn-set .opt{min-height:56px;padding:6px 0}
.dev .vn-set .seg div{height:36px;padding:0 12px}
.dev--tp .vn-set{display:grid;padding:20px 36px 0;gap:0 36px}

/* --- outside the app (Android) and over other apps (macOS) --- */
.vn-os{flex:1;min-height:0;background:var(--paper-3);padding:10px 12px;display:flex;flex-direction:column;gap:10px;overflow:hidden}
.vn-os .lab{font:500 11.5px var(--font-mono);color:var(--ink-3);margin:6px 6px 0}
.vn-notif{background:var(--raised);border-radius:22px;padding:14px 16px;display:grid;grid-template-columns:28px minmax(0,1fr);gap:4px 12px;font-size:14.5px}
.vn-notif b{font-weight:650}
.vn-notif small{font-size:13.5px;color:var(--ink-2)}
.vn-notif .na{grid-column:2;display:flex;gap:20px;margin-top:6px;font-weight:650;font-size:14px}
.vn-tiles{display:grid;grid-template-columns:1fr 1fr;gap:10px}
.vn-tile{height:68px;border-radius:26px;background:var(--raised);display:flex;align-items:center;gap:12px;padding:0 16px;font-weight:600;font-size:14.5px}
.vn-tile small{display:block;font-weight:400;font-size:12.5px;color:var(--ink-3)}
.vn-tile.is-on{background:var(--vn-live);color:var(--vn-live-ink)}
.vn-tile.is-on small{color:var(--rule-2)}
.vn-tile svg.i{width:20px;height:20px}
.vn-widget{align-self:flex-start;width:176px;height:176px;border-radius:28px;background:var(--paper);border:1px solid var(--rule);display:grid;grid-template-rows:auto 1fr auto;padding:14px;font-size:13.5px}
.vn-widget .big{width:64px;height:64px;border-radius:50%;background:var(--vn-live);color:var(--vn-live-ink);display:grid;place-items:center;align-self:center;justify-self:center}
.vn-widget .big svg.i{width:26px;height:26px}
.vn-lockscr{flex:1;min-height:0;background:var(--paper-2);display:flex;flex-direction:column;align-items:center;padding:36px 28px calc(var(--safe-b) + 20px);text-align:center}
.vn-lockscr .clock{font-weight:750;font-size:64px;letter-spacing:-0.04em;line-height:1}
.vn-lockscr .vn-live{font-size:19px;text-align:left;margin-top:auto;align-self:stretch}
.vn-float{position:absolute;z-index:5;width:380px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-lg);box-shadow:var(--shadow-pop);font-size:13px}
.vn-desktop{position:relative;height:100%;background:var(--paper-3);overflow:hidden}
.vn-otherapp{position:absolute;border:1px solid var(--rule-2);border-radius:12px;background:var(--paper-2);overflow:hidden}
.vn-otherapp .bar{height:36px;border-bottom:1px solid var(--rule);display:flex;align-items:center;padding:0 12px;gap:8px;color:var(--ink-3);font-size:12.5px}
.vn-otherapp .ln{height:9px;border-radius:5px;background:var(--rule);margin:14px 22px 0}

/* --- state boards: small cells that show one control or card in each state --- */
.crop{width:1192px;border-radius:12px;border:1px solid var(--rule-2);background:var(--paper);color:var(--ink);overflow:hidden;position:relative;font-size:var(--t-ui);line-height:1.4;flex:none}
.cells{display:grid;gap:1px;background:var(--rule)}
.cell{background:var(--paper);padding:14px 16px 16px;position:relative;min-width:0}
.cell>.cap{font:500 11px var(--font-mono);color:var(--ink-3);margin-bottom:12px;display:flex;gap:8px}
.cell>.cap b{font-weight:500;color:var(--ink-2)}
.cell .vn-pop,.cell .vn-dlg,.cell .toast,.cell .vn-menu,.cell .vn-pick{position:relative;top:auto;right:auto;left:auto;bottom:auto;transform:none}
.cell .vn-pop{width:auto;max-width:404px}
.cell .vn-pop,.cell .toast,.cell .vn-menu,.cell .vn-float{box-shadow:var(--shadow-note)}
.cell.is-bar{background:var(--paper)}
.cellrow{display:flex;align-items:center;gap:10px;min-height:48px}
.cellrow .dock{border:1px solid var(--rule);border-radius:var(--r-lg);padding:8px 10px;--safe-b:10px}
.cellrow .tbx{display:flex;align-items:center;gap:10px;height:44px;padding:0 12px;border:1px solid var(--rule);border-radius:var(--r-md)}
.cellrow .libx{display:flex;align-items:center;height:56px;padding:0 4px 0 14px;border:1px solid var(--rule);border-radius:var(--r-md);background:var(--paper-2);font-weight:750;font-size:19px;letter-spacing:-0.02em;gap:8px}
.touchcell{--safe-b:0px;font-size:15px}
.touchcell .btn{height:44px;padding:0 14px;font-size:14.5px;border-radius:var(--r-md)}

/* --- motion (design/motion.md §4 Voice capture, §5 Delu): only in the live sketch. One shot each, nothing at rest --- */
@keyframes vn-drop{from{opacity:0;transform:translateY(calc(-1 * var(--shift-s)))}to{opacity:1;transform:none}}
@keyframes vn-rise{from{opacity:0;transform:translateY(var(--shift-m))}to{opacity:1;transform:none}}
@keyframes vn-sheet{from{transform:translateY(100%)}to{transform:none}}
@keyframes vn-fade{from{opacity:0}to{opacity:1}}
@keyframes vn-toast{from{transform:translateY(var(--shift-m))}to{transform:none}}
@keyframes vn-toast-c{from{transform:translate(-50%,var(--shift-m))}to{transform:translate(-50%,0)}}
@keyframes vn-hop{0%{transform:translateY(var(--nudge));animation-timing-function:var(--ease-out)}30%{transform:translateY(calc(-1 * var(--hop)));animation-timing-function:var(--spring-hop)}100%{transform:none}}
@keyframes vn-tuck{0%{outline-color:var(--rule-3)}100%{outline-color:transparent}}
@keyframes vn-perk{from{transform:scale(.8)}to{transform:none}}
@keyframes vn-wide{from{transform:scaleY(.1)}to{transform:none}}
@keyframes vn-lips{from{transform:scale(1.667)}to{transform:none}}
.vn-pad .ear{transform-box:view-box;transform-origin:192px 64px}
.vn-pad .eyes{transform-box:view-box;transform-origin:128px 138px}
.vn-pad .mouth{transform-box:view-box;transform-origin:128px 190px}
.play .a-drop{animation:vn-drop var(--dur-short) var(--ease-out) backwards}
.play .a-rise{animation:vn-rise var(--dur-medium) var(--ease-out) backwards}
.play .a-sheet{animation:vn-sheet var(--dur-medium) var(--ease-out) backwards}
.play .a-swap>*{animation:vn-fade var(--dur-micro) var(--ease-out) backwards}
.play .a-toast{animation:vn-fade var(--dur-short) var(--ease-out) backwards,vn-toast 320ms var(--spring-pop) backwards}
.play .a-toast-c{animation:vn-fade var(--dur-short) var(--ease-out) backwards,vn-toast-c 320ms var(--spring-pop) backwards}
.play .a-hop{animation:vn-hop var(--dur-beat) 120ms backwards}
.play .a-tuck .prose{outline:1px solid transparent;outline-offset:7px;border-radius:2px;animation:vn-tuck var(--dur-short) var(--ease-out) backwards}
.play .a-perk .ear{animation:vn-perk var(--dur-beat) var(--spring-hop) backwards}
.play .a-perk .eyes{animation:vn-wide var(--dur-short) var(--ease-out) backwards}
.play .a-perk .mouth{animation:vn-lips var(--dur-beat) var(--ease-out) backwards}
/* the Reduced level: fades of the same length, no travel, no spring, and Delu holds still */
.play.is-still .a-drop,.play.is-still .a-rise,.play.is-still .a-sheet{animation-name:vn-fade}
.play.is-still .a-toast,.play.is-still .a-toast-c{animation:vn-fade var(--dur-medium) var(--ease-out) backwards}
.play.is-still .a-hop,.play.is-still .a-perk .ear,.play.is-still .a-perk .eyes,.play.is-still .a-perk .mouth{animation:none}
.play [data-go],.play [data-act]{cursor:pointer}
.playbar{display:flex;gap:8px;align-items:center;flex-wrap:wrap;margin:0 0 var(--s4)}
.playbar .seg{display:inline-grid;grid-auto-flow:column;grid-template-columns:none;grid-auto-columns:auto}
.playbar .seg div{padding:0 12px;cursor:pointer}
.playbar label{display:inline-flex;gap:8px;align-items:center;font-size:13px;color:var(--ink-2);cursor:pointer}
.playbar .lbl{font-size:13px;color:var(--ink-3)}
.playnote{font:400 12px var(--font-mono);color:var(--ink-3);margin-top:10px;min-height:18px}
body.shot-mode .playfig,body.shot-mode .cast{display:none}
body.play-solo .board-head,body.play-solo .cast,body.play-solo .sizes,body.play-solo .shot:not(.playfig){display:none}
body.play-solo .playfig{margin-top:0}
body.shot-mode .alt,body.shot-mode .legend,body.shot-mode .sizes{display:none}
`;


const cssMore = `
.k-question{--k:var(--k-counter);--k-tint:var(--k-counter-tint);--k-ink:var(--k-counter-ink)}
.an.k-question{text-decoration-line:none}
.dock .peek.is-tight{padding:0 6px 0 10px;gap:5px}
.dev--phone .dock{gap:7px}
.vn-stage{position:relative;min-height:0;overflow:hidden}
.dev .vn-stage{flex:1;display:flex;flex-direction:column}
.lib-u{margin:0 8px;padding:0 10px}
.lib-u .vn-u{padding:10px 0;border-top:0;border-bottom:1px solid var(--rule)}
.lib-u .vn-u:last-child{border-bottom:0}
.lib-u .vn-u .q{-webkit-line-clamp:1;font-size:16.5px}
`;

// ---------- what was said. Every string here is the user's own speech, so it is always set in serif ----------
const T = {
  a: 'So the real question is who pays when a city stops asking for parking. If the developer builds too few spaces, the cars don’t vanish, they end up on the street outside, and the neighbours carry that cost. About thirty, no, forty percent of the kerb on my street is already somebody’s free storage. Unless the kerb is priced, which nobody wants to say out loud.',
  aShort: 'So the real question is who pays when a city stops asking for parking. If the developer builds too few spaces, the cars don’t vanish, they end up on the street outside, and the neighbours carry that cost.',
  b: 'The thing about boring tools is you stop noticing them, and that’s the point. I’ve had the same text editor for nine years and I couldn’t tell you what version it is.',
  c: 'Remember to look at that thing Mara said about the lease, the bit about the break clause.',
  d: 'I think minimum lot sizes are the same trick as parking minimums. You make the cheap option illegal, then you act surprised when housing is expensive. It’s a rule about land dressed up as a rule about safety.',
  s1: 'So the real question is who pays when a city stops asking for parking. If the developer builds too few spaces, the cars end up on the street outside.',
  s2: 'Oh, and separately, I need to ask Mara about the break clause on the lease before we sign on Friday.',
  s3: 'And the newsletter, maybe the next one should just be the parking piece cut down to five hundred words.',
};
const FIRST = 'I think minimum lot sizes are the same trick as parking';   // spec §7.5: first sentence, cut at a word, at most 60 characters
const SUGG = 'Minimum lot sizes are the same trick';                       // every word of it was said (rule 2)
const NOTE = 'Stop making cities build parking';

// ---------- desktop scaffold ----------
const TREE = [['d', 'Essays', 7], ['2a', NOTE], ['2', 'In defence of boring software'], ['2', 'Why I quit tracking habits'], ['d', 'Reading notes', 38], ['2', 'Shoup — The High Cost of Free Parking'], ['2', 'Jacobs — Death and Life of Great American Cities'], ['r', 'Life admin', 12], ['r', 'Journal', 214]];
const sidebar = (o = {}) => { const n = o.unfiled ?? 3, act = o.active || 'note';
  return `<nav class="sb" aria-label="Notes">
  <div class="sb-top"><span class="wc"><i></i><i></i><i></i></span>${ic('i-sidebar')}</div>
  <div class="vault"><span class="logo"><svg class="mk" aria-hidden="true"><use href="#i-logo-s"/></svg></span>Field Notes${ic('i-chev-d')}</div>
  <div class="sb-search">${ic('i-search')}<span>Search or jump to…</span>${kbd('⌘K')}</div>
  <ul class="sb-list"><li class="sb-item">${ic('i-today')}<span class="t">Today</span></li><li class="sb-item">${ic('i-inbox')}<span class="t">Inbox</span>${o.bare ? '' : '<span class="n">3</span>'}</li><li class="sb-item">${ic('i-pin')}<span class="t">Pinned</span></li>${n ? `<li class="sb-item${act === 'unfiled' ? ' is-active' : ''}" data-go="unfiled">${ic('i-mic')}<span class="t">Unfiled</span><span class="n">${n}</span></li>` : ''}<li class="sb-item">${ic('i-graph')}<span class="t">Graph</span><span class="n" style="font-size:10px">⇧⌘G</span></li></ul>
  <div class="sb-label">Notes</div>
  <ul class="sb-list">${(o.tree || TREE).map(([k, t, c]) => k[0] === '2' ? `<li class="sb-item lv2${k === '2a' && act === 'note' ? ' is-active' : ''}"><span class="t">${t}</span></li>` : `<li class="sb-item">${ic(k === 'd' ? 'i-chev-d' : 'i-chev-r')}<span class="t">${t}</span><span class="n">${c}</span></li>`).join('')}</ul>
  ${o.bare ? '' : `<div class="sb-label">Linked here</div>
  <ul class="sb-list"><li class="sb-item">${ic('i-link')}<span class="t">Newsletter ideas, winter</span></li><li class="sb-item">${ic('i-link')}<span class="t">Checklist before publishing</span></li></ul>`}
  <div class="sb-foot"><span>~/Notes · ${o.files || '412 files'}</span><button class="btn btn--ghost btn--icon" aria-label="Settings">${ic('i-gear')}</button></div>
</nav>`; };
// the mic in the top bar. states: rest hover press live hold locked blocked na
const micTop = (s = 'rest', t = '0:42') => ({
  rest: `<button class="btn vn-mic" aria-label="Speak a note" data-go="listening">${ic('i-mic')} Speak</button>`,
  hover: `<button class="btn vn-mic is-hover" aria-label="Speak a note">${ic('i-mic')} Speak</button>`,
  press: `<button class="btn vn-mic is-press" aria-label="Speak a note">${ic('i-mic')} Speak</button>`,
  live: `<button class="btn vn-mic is-live" aria-label="Stop listening" data-go="stop">${ic('i-stop')}<span class="t">${t}</span></button>`,
  hold: `<button class="btn vn-mic is-hold" aria-label="Listening while held">${ic('i-mic')}<span class="t">0:03</span></button>`,
  locked: `<button class="btn vn-mic is-locked" aria-label="Stop listening">${ic('i-lock')}<span class="t">${t}</span></button>`,
  blocked: `<button class="btn vn-mic is-blocked" aria-label="The microphone is blocked">${ic('i-mic-off')} Speak</button>`,
  na: `<button class="btn vn-mic is-na" aria-label="No microphone" disabled>${ic('i-mic')} Speak</button>`,
}[s]);
const topbar = (o = {}) => `<header class="tb"><div class="crumb">${o.crumb || `Essays ${ic('i-chev-r')} <b>${NOTE}</b>`}</div>
  <div class="tb-right">${o.reader === false ? '' : `<span class="reader-state">${ic('i-delu')}<span>${o.reader || '<b>Delu</b> · read to ¶5 · 4 notes · 1 open point'}</span></span>
    <button class="btn btn--ghost">After each paragraph ${ic('i-chev-d')}</button>`}
    ${micTop(o.mic || 'rest', o.t)}${o.reader === false ? '' : `<button class="btn btn--hl">Check me ${kbd('⌘↵')}</button>`}
    <button class="btn btn--ghost btn--icon" aria-label="More">${ic('i-more')}</button></div></header>`;
const statusbar = (o = {}) => `<footer class="st"><span class="path">${o.path || '~/Notes/Essays/stop-making-cities-build-parking.md'}</span><span class="saved">${o.saved || 'saved'}</span>
  <span class="end"><span><span class="dot"></span>${o.reader || 'Delu reads again when you finish a paragraph'}</span><span>${o.words || '266 words'}</span><span class="saved">Markdown</span></span></footer>`;
const drow = (cls, ct, mc = '', hd = '') => `<div class="row ${cls}">${hd ? `<div class="hd">${hd}</div>` : ''}<div class="ct">${ct}</div>${mc ? `<div class="mc">${mc}</div>` : ''}</div>`;
const P1 = 'Almost every new building in an American city arrives with a legal quota of parking spaces attached. A café owes so many per hundred square metres, an apartment so many per bedroom, a bowling alley so many per lane. The numbers look like engineering. <span class="an k-counter">They are closer to folklore, copied from one city’s code into the next for seventy years.</span> And the bill is real even though nobody is handed it: the cost of each space is folded into rents and menu prices, so <mark class="hl">everyone pays for parking whether or not they drive</mark>.';
const P2 = 'Scrap the mandates and <span class="an k-assume">developers will build exactly as much parking as their tenants are willing to pay for.</span> They know their buildings better than a zoning table does, and they are the ones who lose money when they guess wrong. The long version is in <a class="wl" href="#">Shoup — The High Cost of Free Parking</a>.';
const P3 = '<span class="an k-fallacy">Opponents of reform mostly just want to protect their own free spot at the kerb.</span> Buffalo dropped its minimums in 2017 and the sky stayed where it was, so the fear of chaos looks overblown.';
const P4 = 'Nobody should be forced to pay for a space they don’t use. <span class="an k-contra">I would happily rent a flat without one.</span>';
const CALLOUT = '<div class="callout"><span class="glyph">!</span><p class="prose"><b>Thesis, one line.</b> A parking mandate is a tax nobody voted for, paid mostly by people who never use what it buys.</p></div>';
const TODO = (caret = true) => `<ul class="todo"><li class="is-done"><span class="box">${ic('i-check')}</span><span class="prose">Find a source for the cost of a structured space</span></li><li><span class="box"></span><span class="prose">Deal with the spillover objection properly</span></li><li><span class="box"></span><span class="prose">Reread chapter one of <a class="wl" href="#">Shoup — The High Cost of Free Parking</a>${caret ? '<span class="caret"></span>' : ''}</span></li></ul>`;
const mnote = (k, label, body, o = {}) => `<aside class="mn k-${k} ${o.cls || ''}"${o.y != null ? ` style="--y:${o.y}px"` : ''}><div class="mn-head">${k === 'you' ? '<span class="kg k-you"></span>' : kg(k)}<span class="mn-kind">${label}</span>${o.sub ? `<span class="sub">${o.sub}</span>` : ''}${o.end ? `<span class="end">${o.end}</span>` : ''}</div>${o.quote || ''}<p class="mn-body">${body}</p>${o.extra || ''}</aside>`;
const MN = {
  counter: mnote('counter', 'Counterpoint', 'Many quotas trace back to the ITE <i>Parking Generation</i> surveys. The samples are small and suburban, but they are data. “Folklore” hands a critic an easy rebuttal.'),
  you: mnote('you', 'You', 'Pull-quote? Find the cost-per-space source first.', { sub: 'on your highlight', y: 124 }),
  assume: mnote('assume', 'Unstated assumption', 'This holds only if the developer carries the whole cost of building too little. If tenants park on the next street instead, the neighbours pay and the developer does not. Are you also arguing that kerb parking should be priced?'),
  fallacy: mnote('fallacy', 'Fallacy', 'Their motive does not make the spillover worry false. Answer the claim first.', { sub: 'appeal to motive', end: ic('i-reply') + '1' }),
  contra: mnote('contra', 'Contradicts an earlier note', 'Both can be true if your point is choice. Which do you mean?', { cls: 'is-pinned', y: -6, end: ic('i-pin'), quote: '<blockquote class="mn-quote">“No off-street parking is a dealbreaker. Not doing the permit lottery again.”<cite>Flat hunt — shortlist · 14 Mar</cite></blockquote>' }),
};
const readCard = (o = {}) => mnote('question', 'Question', 'You said thirty, then forty percent. Which one do you stand by?', { cls: 'is-active', y: -10, sub: 'ambiguity', end: '3 of 5', extra: `<p class="mn-meta">read just now, after you filed it · hy4-flash</p><div class="mn-actions"><button class="btn btn--primary">Fair point ${kbd('A')}</button><button class="btn">Dismiss ${kbd('D')}</button><button class="btn">Argue back ${kbd('R')}</button><button class="btn btn--icon" aria-label="Pin">${ic('i-pin')}</button></div>` });
const TA_READ = T.a.replace('About thirty, no, forty percent', '<span class="an k-question is-active">About thirty, no, forty percent</span>');
// the essay. o.voice: none | filed | tucked | read | ghost | lift | alt ; o.mn: false hides the margin notes (a surface covers them)
const essay = (o = {}) => { const mn = o.mn !== false, v = o.voice || 'none', H = ic('i-plus') + ic('i-drag');
  const ghost = (cls = '', tag = 'voice note · not in the file yet') => `<div class="vn-ingh ${cls}"><span class="tag">${tag}</span><p class="prose">${T.a}</p></div>`;
  const vrow = { none: '', filed: drow('row--p', `<p class="prose">${T.a}</p>`), tucked: drow('row--p a-tuck', `<p class="prose">${T.a}</p>`), hover: drow('row--p is-hover', `<p class="prose">${T.a}</p>`, '', H),
    read: drow('row--p', `<p class="prose">${TA_READ}</p>`, readCard()),
    ghost: drow('row--p is-hover', ghost(), '', H), lift: drow('row--p is-hover is-source', ghost(), '', H),
    alt: '' }[v];
  const alt = n => `<div class="row"><div class="ct"><div class="vn-alt"><span>spot ${n} ${kbd(String(n))}</span></div></div></div>`;
  return `<div class="doc">
  ${drow('row--title', `<h3 class="title">${NOTE}</h3>`)}
  ${drow('row--props', '<div class="props"><span class="chip">draft</span><span class="chip">#cities</span><span class="chip">#housing</span><span>edited 2 min ago</span></div>')}
  ${drow('row--p" style="margin-top:0', `<p class="prose">${P1}</p>`, mn ? MN.counter + MN.you : '')}
  ${drow('row--h2', '<h4 class="h2" style="margin:0">Let the market count the spaces</h4>')}
  ${drow('row--p', `<p class="prose">${P2}</p>`, mn ? MN.assume : '')}
  ${vrow}
  ${drow('row--box', v === 'lift' ? `<div style="position:relative">${CALLOUT}<div class="vn-ingh is-lift" style="position:absolute;z-index:var(--z-pop);left:28px;right:-28px;top:-118px;margin:0"><span class="tag">voice note · not in the file yet</span><p class="prose">${T.a}</p></div></div><div class="dropline" style="margin:12px 0 0 0"><span>not inside a callout · it lands after it</span></div>` : CALLOUT)}
  ${o.alts ? alt(2) : ''}
  ${drow('row--h2', '<h4 class="h2" style="margin:0">The objection I keep dodging</h4>')}
  ${drow('row--p', `<p class="prose">${P3}</p>`, mn && v !== 'read' ? MN.fallacy : '')}
  ${drow('row--p', `<p class="prose">${P4}</p>`, mn ? MN.contra : '')}
  ${o.alts ? alt(3) : ''}
  ${drow('row--todo', TODO(o.caret !== false))}
  </div>`; };
const deskMain = (o = {}) => `<div class="main">${o.banner || ''}${topbar(o.top)}<div class="vn-stage">${o.body ?? essay(o.essay)}${o.over || ''}</div>${statusbar(o.st)}</div>`;
const winInner = (o = {}) => `${o.nav || sidebar(o.sb)}${deskMain(o)}${o.winOver || ''}`;
const win = (id, theme, o = {}) => `<div class="win" id="${id}" data-theme="${theme}">${winInner(o)}</div>`;

// ---------- phone and tablet scaffold ----------
const SBAR = '<div class="sbar"><span>9:41</span><svg aria-hidden="true" class="i" viewBox="0 0 24 16"><use href="#i-battery"/></svg></div>';
const dev = (id, kind, theme, app, cls = '') => `<div class="dev dev--${kind} ${cls}" id="${id}" data-theme="${theme}">${SBAR}<div class="app">${app}</div><span class="home"></span></div>`;
const mbar = (title, end = '', back = true) => `<header class="mbar">${back ? `<span class="ib">${ic('i-chev-l')}</span>` : ''}<span class="ttl">${title}</span><span class="end">${end}</span></header>`;
const noteBar = (n = 4) => mbar('Essays', `<span class="cnt">${ic('i-delu')}${n}</span><span class="ib">${ic('i-more')}</span>`);
const micDock = (s = 'rest') => ({
  rest: `<span class="round vn-mic" role="button" aria-label="Speak a note" data-go="listening">${ic('i-mic')}</span>`,
  press: `<span class="round vn-mic is-press" role="button">${ic('i-mic')}</span>`,
  live: `<span class="round vn-mic is-live" role="button" aria-label="Stop listening" data-go="stop">${ic('i-stop')}</span>`,
  hold: `<span class="round vn-mic is-hold" role="button">${ic('i-mic')}</span>`,
  locked: `<span class="round vn-mic is-locked" role="button">${ic('i-lock')}</span>`,
  blocked: `<span class="round vn-mic is-blocked" role="button" aria-label="The microphone is blocked">${ic('i-mic-off')}</span>`,
  na: `<span class="round vn-mic is-na" role="button" aria-label="No microphone">${ic('i-mic')}</span>`,
}[s]);
const dock = (mic = 'rest', n = '4 notes') => `<div class="dock"><span class="round">${ic('i-search')}</span><span class="peek is-tight">${ic('i-delu')}${n}<span class="kgs">${kg('assume')}${kg('contra')}</span></span>${micDock(mic)}<button class="btn btn--hl">Check me</button></div>`;
const prow = (cls, ct, gl = '') => `<div class="row ${cls}"><div class="hd"></div><div class="ct">${ct}</div><div class="mc">${gl ? `<div class="gl">${gl}</div>` : ''}</div></div>`;
const P2S = 'Scrap the mandates and <span class="an k-assume">developers will build exactly as much parking as their tenants are willing to pay for.</span> They know their buildings better than a zoning table does, and they are the ones who lose money when they guess wrong.';
// the note on a phone or tablet. o.voice as in essay(); o.from: 'top' (title first) or 'mid' (starts at the section the voice note lands in)
const tdoc = (o = {}) => { const v = o.voice || 'none', tp = o.tp;
  const ghost = (cls = '') => `<div class="vn-ingh ${cls}"><span class="tag">voice note · not in the file yet</span><p class="prose">${T.a}</p></div>`;
  const vrow = { none: '', filed: prow('row--p', `<p class="prose">${T.a}</p>`), tucked: prow('row--p a-tuck', `<p class="prose">${T.a}</p>`),
    read: prow('row--p', `<p class="prose">${TA_READ}</p>`, kg('question', 'is-on')),
    ghost: prow('row--p is-current', ghost()).replace('<div class="hd"></div>', `<div class="hd"><span class="grip">${ic('i-drag')}</span></div>`),
    lift: prow('row--p is-current', ghost('is-lift')).replace('<div class="hd"></div>', `<div class="hd"><span class="grip">${ic('i-drag')}</span></div>`) }[v];
  const top = o.from === 'mid' ? '' : prow('row--title', `<h3 class="title">${NOTE}</h3>`) + prow('row--props', '<div class="props"><span class="chip">draft</span><span class="chip">#cities</span><span>2 min ago</span></div>') +
    prow('row--p', `<p class="prose">${tp ? P1 : 'Almost every new building in an American city arrives with a legal quota of parking spaces attached. The numbers look like engineering. <span class="an k-counter">They are closer to folklore, copied from one city’s code into the next for seventy years.</span>'}</p>`, kg('counter'));
  return `<div class="doc">${top}
    ${prow('row--h2' + (o.from === 'mid' ? ' row--first' : ''), '<h4 class="h2" style="margin:0">Let the market count the spaces</h4>')}
    ${prow('row--p', `<p class="prose">${tp ? P2 : P2S}</p>`, kg('assume'))}
    ${vrow}${o.card || ''}
    ${prow('row--box', CALLOUT)}
    ${prow('row--h2', '<h4 class="h2" style="margin:0">The objection I keep dodging</h4>')}
    ${prow('row--p', `<p class="prose">${P3}</p>`, kg('fallacy'))}
    ${prow('row--p', `<p class="prose">${P4}</p>`, kg('contra'))}
    ${prow('row--todo', TODO(false))}
  </div>`; };
const phoneInner = (o = {}) => (o.bar ?? noteBar(o.n)) + `<div class="vn-stage">${o.body ?? tdoc(o.doc)}${o.dock === false ? '' : (o.dockHtml || dock(o.mic))}${o.over || ''}</div>`;
const phone = (id, theme, o = {}) => dev(id, 'phone', theme, phoneInner(o), o.cls);
const micTab = (s = 'rest', t = '0:42') => ({
  rest: `<button class="btn btn--icon vn-mic" aria-label="Speak a note" data-go="listening">${ic('i-mic')}</button>`,
  live: `<button class="btn vn-mic is-live" aria-label="Stop listening" data-go="stop">${ic('i-stop')}<span class="t" style="font-size:13px">${t}</span></button>`,
  blocked: `<button class="btn btn--icon vn-mic is-blocked">${ic('i-mic-off')}</button>`,
}[s]);
const tabTop = (o = {}) => `<header class="tb"><span class="ib">${ic('i-sidebar')}</span><div class="crumb"><b>${o.title || NOTE}</b></div>
  <div class="tb-right">${o.reader === false ? '' : `<span class="reader-state">${ic('i-delu')}<span>${o.reader || '4 notes · 1 open point'}</span></span><button class="btn btn--ghost">After each paragraph ${ic('i-chev-d')}</button>`}${micTab(o.mic || 'rest', o.t)}${o.reader === false ? '' : '<button class="btn btn--hl">Check me</button>'}<span class="ib">${ic('i-more')}</span></div></header>`;
const tabSt = (o = {}) => `<footer class="st"><span class="path">${o.path || 'Essays/stop-making-cities-build-parking.md'}</span><span class="saved">saved</span><span class="end"><span><span class="dot"></span>${o.reader || 'Delu reads when you finish a paragraph'}</span><span>${o.words || '266 words'}</span></span></footer>`;
const tablet = (id, theme, o = {}) => dev(id, 'tp', theme, tabTop(o.top) + `<div class="vn-stage">${o.body ?? tdoc({ tp: true, ...(o.doc || {}) })}${o.over || ''}</div>` + tabSt(o.st), o.cls);


// ---------- components ----------
const STROKES = [8, 12, 6, 14, 10, 7, 13, 9, 15, 6, 11, 14, 8, 12, 7, 10, 14, 9, 6, 12, 10, 8, 13, 7, 11, 6, 9, 13];
// the level: strokes ink in from the left with the voice; level 0 is a quiet room and nothing moves
const meter = (level = 0) => { const on = Math.round(level * STROKES.length);
  return `<span class="vn-meter" role="img" aria-label="${on ? 'hearing you' : 'quiet'}" data-meter>${STROKES.map((h, i) => `<i style="height:${h}px"${i < on ? ' class="on"' : ''}></i>`).join('')}</span>`; };
const LIVE = {
  short: `So the real question is who pays when a city stops asking for <span class="part">parking</span>`,
  long: `So the real question is who pays when a city stops asking for parking. If the developer builds too few spaces, the cars don’t vanish, they end up on the street outside, and the neighbours <span class="part">carry that</span>`,
  scroll: `<span class="old">…the cars don’t vanish, they end up on the street outside, and the neighbours carry that cost.</span> About thirty, no, forty percent of the kerb on my street is already somebody’s free storage. Unless the kerb is priced, which nobody <span class="part">wants to say</span>`,
  done: T.a,
};
const WHERE = { mac: 'on this mac', phone: 'on this phone', web: 'in this browser', tablet: 'on this tablet', cloud: '→ openai' };
// the listening surface. s: starting live quiet left paused pausedQuiet pausedCall finishing cloud
const listenParts = (s = 'live', o = {}) => { const touch = o.touch, sz = touch ? 36 : 28, where = WHERE[s === 'cloud' ? 'cloud' : (o.where || 'mac')];
  const P = {
    starting: { pad: 'dream', title: 'Starting', t: '', level: 0, words: '', note: '' },
    live: { pad: 'listen', title: 'Listening', t: o.t || '0:42', level: 0.62, words: LIVE[o.words || 'long'] },
    quiet: { pad: 'hear', title: 'Listening', t: '0:47', level: 0, words: LIVE.done.split(' free storage.')[0] + ' free storage.' },
    left: { pad: 'listen', title: 'Listening', t: '0:30 left', level: 0.4, words: LIVE.scroll },
    cloud: { pad: 'listen', title: 'Listening', t: '0:42', level: 0.55, words: LIVE.long },
    paused: { pad: 'dream', title: 'Paused', t: '0:42', level: 0, words: LIVE.long.replace(/ <span class="part">.*$/, ''), paused: 1 },
    pausedQuiet: { pad: 'dream', title: 'Paused', t: '1:17', level: 0, words: LIVE.long.replace(/ <span class="part">.*$/, ''), paused: 1, note: 'Paused after 30 s of quiet.' },
    pausedCall: { pad: 'dream', title: 'Paused', t: '0:42', level: 0, words: LIVE.long.replace(/ <span class="part">.*$/, ''), paused: 1, note: 'Paused: a call took the microphone. Everything so far is kept.' },
    finishing: { pad: 'write', title: 'Finishing…', t: '0:58', level: 0, words: LIVE.done, fin: 1 },
  }[s];
  const head = `<div class="vn-h">${pad(P.pad, sz)}<b data-title>${P.title}</b>${P.t ? `<span class="t" data-time>${P.t}</span>` : ''}<span class="m">${where}</span></div>`;
  const live = `<p class="vn-live is-clip" data-live aria-live="off"><span>${P.words}</span></p>`;
  const note = P.note ? `<div class="vn-note">${ic('i-pause')}<span>${P.note}</span></div>` : '';
  return { P, head, live, note, where }; };
const listenPop = (s = 'live', o = {}) => { const { P, head, live, note } = listenParts(s, o);
  const acts = P.fin ? `<div class="vn-acts"><button class="btn" disabled>${ic('i-stop')} Stop</button><span class="sp"></span><span class="m" style="font:400 11px var(--font-mono);color:var(--ink-3)">settling the last words</span></div>`
    : P.paused ? `<div class="vn-acts"><button class="btn btn--primary" data-go="listening">${ic('i-play')} Resume</button><button class="btn" data-go="stop">${ic('i-stop')} Stop ${kbd('⌘⇧M')}</button><span class="sp"></span><button class="btn btn--ghost" data-go="rest">Cancel ${kbd('esc')}</button></div>`
    : `<div class="vn-acts"><button class="btn btn--primary" data-go="stop">${ic('i-stop')} Stop ${kbd('⌘⇧M')}</button><button class="btn" data-go="paused">${ic('i-pause')} Pause</button><span class="sp"></span><button class="btn btn--ghost" data-go="rest">Cancel ${kbd('esc')}</button></div>`;
  return `<div class="vn-pop ${o.cls || ''}" role="dialog" aria-label="Listening" data-surface>${head}<div class="vn-b"><div class="vn-row2">${meter(P.level)}</div>${live}${note}${acts}</div>
    <div class="vn-foot"><span>${s === 'cloud' ? 'your voice goes to openai with your key' : 'on this device · no recording is kept'}</span></div></div>`; };
const listenSheet = (s = 'live', o = {}) => { const { P, head, live, note } = listenParts(s, { ...o, touch: true, where: o.where || 'phone' });
  const big = P.fin ? `<div class="vn-big"><span></span><span class="mid"><span class="stop" style="background:var(--paper-3);color:var(--ink-4)">${ic('i-stop')}</span>Finishing…</span><span></span></div>`
    : `<div class="vn-big"><span class="side" data-go="${P.paused ? 'listening' : 'paused'}"><span class="round">${ic(P.paused ? 'i-play' : 'i-pause')}</span>${P.paused ? 'Resume' : 'Pause'}</span><span class="mid" data-go="stop"><span class="stop" role="button" aria-label="Stop">${ic('i-stop')}</span>Stop</span><span class="side" data-go="rest"><span class="round">${ic('i-x')}</span>Cancel</span></div>`;
  return `<div class="sheet vn-sheet ${o.cls || ''}" role="dialog" aria-label="Listening" data-surface><div class="grab"></div>${head}${meter(P.level)}${live}${note}${big}
    <div class="vn-cap">${s === 'cloud' ? 'your voice goes to openai with your key' : 'no recording is kept · nothing is heard until you press speak'}</div></div>`; };

// ---------- the filing card ----------
const targetRow = (icon, title, sub, o = {}) => `<div class="vn-target${o.sel ? ' is-sel' : ''}" role="button"${o.go ? ` data-go="${o.go}"` : ''}${o.act ? ` data-act="${o.act}"` : ''}>${ic(icon)}<span><b>${title}</b><small>${sub}</small></span><span class="r">${o.r ?? ic('i-chev-d')}</span></div>`;
const optRow = (n, title, folder, sel, touch) => `<div class="vn-opt${sel ? ' is-sel' : ''}" role="option" data-act="opt">${touch ? ic('i-doc') : kbd(String(n))}<b>${title}</b><small>${folder}</small></div>`;
const why = q => `<div class="vn-why"><span class="k">matches</span><q>${q}</q></div>`;
const spot = (html, o = {}) => `<div class="vn-spot">${ic('i-insert')}<span class="x">${html}</span><span class="end"><button class="btn btn--ghost" data-go="placing">Show in note</button>${o.touch ? '' : `<button class="btn btn--ghost btn--icon" aria-label="Next spot" style="width:26px">${ic('i-next')}</button>`}</span></div>`;
const preview = (before, text, after, o = {}) => `<div class="vn-prev">${before ? `<p class="vn-ctx${o.bh ? ' is-h' : ''}">${before}</p>` : ''}<p class="vn-ghost${o.clamp ? ' clamp' : ''}${o.edit ? ' is-edit' : ''}"><span>${text}</span></p>${after ? `<p class="vn-ctx one${o.ah ? ' is-h' : ''}">${after}</p>` : ''}</div>`;
const acts = (primary, o = {}) => o.touch
  ? `<div class="vn-acts3"><button class="btn btn--primary"${o.off ? ' disabled' : ''} data-go="${o.go || 'filed'}">${primary}</button><button class="btn" data-go="picker">${o.second || 'Somewhere else'}</button><button class="btn btn--ghost" data-go="later">Later</button></div>`
  : `<div class="vn-acts"><button class="btn btn--primary"${o.off ? ' disabled' : ''} data-go="${o.go || 'filed'}">${primary} ${o.off ? '' : kbd('↵')}</button><button class="btn" data-go="picker">${o.second || 'Somewhere else'}</button><span class="sp"></span><button class="btn btn--ghost" data-go="later">Later ${kbd('esc')}</button></div>`;
// Delu's suggested title. st: wait | shown | taken | none
const titleBlock = (st = 'shown', o = {}) => { const taken = st === 'taken';
  const row = { none: '',
    wait: `<div class="vn-sugg is-wait"><span>thinking of a title</span></div>`,
    shown: `<div class="vn-sugg" data-sugg>${ic('i-delu')}<span><small>Delu suggests</small><span class="t">${SUGG}</span></span><button class="btn" data-act="use">Use it${o.touch ? '' : ' ' + kbd('A')}</button></div>`,
    taken: `<div class="vn-sugg is-taken"><span>Delu’s suggestion, taken by you · <u data-act="unuse">Undo</u></span></div>` }[st];
  return `<div class="vn-lbl">Title<span class="src">${taken ? '' : 'your first words'}</span></div><div class="vn-field" data-field><span>${taken ? SUGG : FIRST}</span></div>${row}
    <div class="vn-in"><span>in</span><button class="btn">Essays/ ${ic('i-chev-d')}</button></div>`; };
const cardFoot = (o = {}) => { const by = o.by || (o.local ? 'suggested on this device' : 'suggested with your model');
  return `<div class="vn-foot"><span>${by}</span><span class="end">${o.touch ? o.metaText : 'not in any note yet'}</span></div>`; };
const CARD = {
  sure: o => ({ pad: 'look', title: 'Where should this go?', sub: 'It continues a note you’ve written.',
    body: targetRow('i-doc', NOTE, 'Essays/', { go: 'picker' }) + why('they are the ones who lose money when they guess wrong') +
      spot('after ¶ <i>Scrap the mandates and developers…</i>', o) +
      preview('…and they are the ones who lose money when they guess wrong. The long version is in Shoup — The High Cost of Free Parking.', o.text || T.a, 'Thesis, one line. A parking mandate is a tax nobody voted for…', { clamp: o.touch, edit: o.edit }) +
      (o.extra || '') + acts('Put it here', o) }),
  likely: o => ({ pad: 'look', title: 'Where should this go?', sub: 'Probably one of these.',
    body: `<div class="vn-opts" role="listbox">${optRow(1, 'In defence of boring software', 'Essays/', true, o.touch)}${optRow(2, 'Why I quit tracking habits', 'Essays/', false, o.touch)}${optRow(3, 'Newsletter ideas, winter', 'Inbox/', false, o.touch)}</div>` +
      why('Boring software is software you can forget you are using') + spot('at the end of <i>What boring buys you</i>', o) +
      preview('The upgrade treadmill is a tax on attention, and nobody sends you the bill.', T.b, 'The counter-case: boring can rot', { ah: true, clamp: o.touch }) + acts('Put it here', o) }),
  unsure: o => ({ pad: 'hmm', title: 'Not sure where this goes.', sub: 'Pick a place, or leave it for later. It’s saved either way.',
    body: targetRow('i-compose', 'New note', 'a note of its own', { r: '', act: 'pick' }) + targetRow('i-inbox', 'Inbox', 'Inbox.md, at the end', { r: '', act: 'pick' }) +
      `<div class="vn-lbl">or maybe</div><div class="vn-opts">${optRow(1, 'Flat hunt — shortlist', 'Life admin/', false, o.touch)}${optRow(2, 'Meyer St viewing, questions', 'Life admin/', false, o.touch)}${o.touch ? '' : optRow(3, 'Permit lottery, how it works', 'Life admin/', false, o.touch)}</div>` +
      preview('', T.c, '') + acts('Put it here', { ...o, off: true }) }),
  new: o => ({ pad: 'listen', title: 'Where should this go?', sub: 'This sounds new.',
    body: targetRow('i-compose', 'New note', 'none of your notes is close', { go: 'picker' }) + titleBlock(o.title || 'shown', o) + preview('', T.d, '', { clamp: true }) +
      (o.touch ? '' : `<div class="vn-lbl">or add to</div><div class="vn-opts">${optRow(1, NOTE, 'Essays/', false)}${optRow(2, 'Jacobs — Death and Life of Great American Cities', 'Reading notes/', false)}</div>`) +
      acts('Create note', o) + `<div class="vn-wr">Create note makes <code>Essays/‹title›.md</code>. Its text is what you said, word for word.</div>` }),
  empty: o => ({ pad: 'listen', title: 'Where should this go?', sub: 'Your first note, or the Inbox.',
    body: targetRow('i-compose', 'New note', 'in your notes folder', { r: '', sel: true }) + targetRow('i-inbox', 'Inbox', 'Inbox.md, made the first time you use it', { r: '' }) +
      `<div class="vn-lbl">Title<span class="src">your first words</span></div><div class="vn-field"><span>${FIRST}</span></div>` + preview('', T.d, '', { clamp: true }) + acts('Create note', { ...o, second: 'Inbox' }) }),
  split: o => { const parts = o.n === 3 ? [[T.s1, NOTE, 'after ¶ Scrap the mandates…', '2.4 s'], [T.s2, 'Flat hunt — shortlist', 'at the end', '1.9 s'], [T.s3, 'Newsletter ideas, winter', 'at the end']] : [[T.s1, NOTE, 'after ¶ Scrap the mandates…', '2.4 s'], [T.s2, 'Flat hunt — shortlist', 'at the end']];
    return { pad: 'look', title: `This sounds like ${parts.length} things`, sub: 'Each part can go to its own note.',
      body: parts.map(([t, note, sp, gap], i) => `<div class="vn-part"><span class="no">${i + 1}</span><div><p class="vn-ghost${o.touch || o.n === 3 ? ' clamp' : ''}${o.n === 3 ? ' clamp2' : ''}"><span>${t}</span></p><div class="vn-to">${ic('i-arrow-r')}<b>${note}</b><small>${sp}</small><span class="end">${ic('i-chev-d')}</span></div></div></div>${gap ? `<div class="vn-gap">a ${gap} pause · <u data-go="sure" style="text-underline-offset:3px;text-decoration-color:var(--rule-2);cursor:pointer">join these two</u></div>` : ''}`).join('') +
        acts('Put them there', { ...o, second: 'Keep together' }) }; },
};
const cardInner = (band, o = {}) => { const c = CARD[band](o), sz = o.touch ? 36 : 28, metaText = o.meta || ('0:58 · ' + WHERE[o.where || (o.touch ? 'phone' : 'mac')]);
  // touch: the header keeps the question on one line, so when and where move to the foot
  return `<div class="vn-h">${pad(c.pad, sz)}<b>${c.title}</b>${o.touch ? `<span class="ib" style="margin:-2px -10px -2px auto">${ic('i-more')}</span>` : `<span class="m">${metaText}</span><button class="btn btn--ghost btn--icon" aria-label="More">${ic('i-more')}</button>`}</div><p class="vn-sub">${c.sub}</p>` + (o.touch ? `<div style="margin-top:12px">${c.body}</div>` : `<div class="vn-b">${c.body}</div>`) + cardFoot({ ...o, metaText }); };
const cardPop = (band, o = {}) => `<div class="vn-pop ${o.cls || ''}" role="dialog" aria-label="File this voice note" data-surface data-band="${band}">${cardInner(band, o)}</div>`;
const cardSheet = (band, o = {}) => `<div class="sheet vn-sheet ${o.cls || ''}" role="dialog" aria-label="File this voice note" data-surface data-band="${band}"><div class="grab"></div>${cardInner(band, { ...o, touch: true })}</div>`;
const cardDock = (band, o = {}) => cardSheet(band, { ...o, cls: 'vn-dock ' + (o.cls || ''), where: 'tablet' });

// ---------- the picker ----------
const pickRow = (icon, title, o = {}) => `<div class="vn-pr${o.sel ? ' is-sel' : ''}">${ic(icon)}<span><b>${title}</b>${o.q ? `<q>${o.q}</q>` : ''}</span><small>${o.r || ''}</small></div>`;
const pickerBody = (o = {}) => o.search
  ? `<div class="pal-in">${ic('i-search')}<span>lot</span><span class="caret"></span></div>
    <div class="sec">Notes</div><div class="list">${pickRow('i-doc', 'Minimum <u>lot</u> sizes, links', { r: 'Reading notes/', sel: true })}${pickRow('i-doc', 'Permit <u>lot</u>tery, how it works', { r: 'Life admin/' })}${pickRow('i-doc', 'Park<u>l</u>ets, <u>o</u>ne year la<u>t</u>er', { r: 'Journal/' })}</div>
    <div class="sec">Or</div><div class="list">${pickRow('i-compose', 'New note', { r: 'your first words as its title' })}${pickRow('i-inbox', 'Inbox', { r: 'Inbox.md' })}</div>`
  : `<div class="pal-in">${ic('i-search')}<span class="ph">Search every note…</span></div>
    <div class="sec">Suggested</div><div class="list">${pickRow('i-doc', NOTE, { q: 'they are the ones who lose money when they guess wrong', r: 'Essays/', sel: true })}${pickRow('i-doc', 'Kerb pricing, a sketch', { q: 'A free kerb is a subsidy with no line in any budget', r: 'Essays/' })}${pickRow('i-doc', 'Shoup — The High Cost of Free Parking', { q: 'Spillover is what cities fear most', r: 'Reading notes/' })}</div>
    <div class="sec">Or</div><div class="list">${pickRow('i-compose', 'New note', { r: 'a note of its own' })}${pickRow('i-inbox', 'Inbox', { r: 'Inbox.md, at the end' })}</div>`;
const pickerPop = (o = {}) => `<div class="vn-pick" style="${o.style || ''}" role="dialog" aria-label="Choose a note">${pickerBody(o)}<div class="pal-foot" style="padding:8px 12px"><span>${kbd('↑')} ${kbd('↓')} move</span><span>${kbd('↵')} choose</span><span class="end"><span>${kbd('⌘.')} more</span></span></div></div>`;
const rowMenu = (style = '') => `<div class="vn-menu" style="${style}" role="menu"><div class="mr">${ic('i-doc')}Open the note</div><div class="mr is-sel">${ic('i-mic-off')}Never suggest for voice</div></div>`;

// ---------- toasts and banners ----------
const toast = (k = 'filed', o = {}) => ({
  filed: `<div class="toast ${o.cls || ''}" role="status" style="${o.style || ''}" data-toast>${pad('gotit', 22, 'a-hop')}<span class="tx">Added to <i>${o.short ? 'Stop making cities…' : NOTE}</i></span><button class="btn" data-go="undo">Undo${o.touch ? '' : ' ' + kbd('⌘Z')}</button><button class="btn btn--ghost" data-go="read">Open</button></div>`,
  created: `<div class="toast ${o.cls || ''}" role="status" style="${o.style || ''}" data-toast>${pad('gotit', 22, 'a-hop')}<span class="tx">Made <i>${o.short ? 'Minimum lot sizes…' : SUGG}</i></span><button class="btn" data-go="undo">Undo${o.touch ? '' : ' ' + kbd('⌘Z')}</button><button class="btn btn--ghost">Open</button></div>`,
  split: `<div class="toast" role="status" style="${o.style || ''}">${pad('gotit', 22)}<span class="tx">Added to <i>2 notes</i></span><button class="btn">Undo both ${kbd('⌘Z')}</button></div>`,
  inbox: `<div class="toast" role="status" style="${o.style || ''}">${pad('gotit', 22)}<span class="tx">Put in <i>Inbox</i></span><button class="btn">Undo ${kbd('⌘Z')}</button><button class="btn btn--ghost">Open</button></div>`,
  deleted: `<div class="toast" role="status" style="${o.style || ''}">${ic('i-trash')}<span class="tx">Deleted</span><button class="btn">Undo ${kbd('⌘Z')}</button></div>`,
  later: `<div class="toast" role="status" style="${o.style || ''}" data-toast>${ic('i-mic')}<span class="tx">Saved to <i>Unfiled</i></span><button class="btn" data-go="unfiled">Show</button></div>`,
  refused: `<div class="toast" role="status" style="${o.style || ''}">${ic('i-x')}<span class="tx">You’ve changed this since, so delete it by hand</span></div>`,
}[k]);
const bannerTwice = `<div class="vn-banner" role="status">${ic('i-mic')}<span>Filed twice: in <i>${NOTE}</i> and <i>Kerb pricing, a sketch</i>.</span><button class="btn">Keep in the first</button><button class="btn">Keep in the second</button><span class="x">${ic('i-x')}</span></div>`;

// ---------- why the mic, and where the voice goes ----------
const flow = (...steps) => `<div class="vn-flow">${steps.map((s, i) => (i ? ic('i-arrow-r') : '') + `<span>${s}</span>`).join('')}</div>`;
const SHEET = {
  explain: (w = 'this Mac') => ({ lead: `<div class="vn-padtile">${pad('listen', 30)}</div>`, h: 'Delu needs your microphone to hear you',
    p: `Your voice is turned into text on ${w}, and nothing is recorded. Nothing is heard until you press Speak.`, flow: flow('<b>your voice</b>', `text, on ${w.toLowerCase()}`, 'your notes'),
    acts: [['Continue', 'primary'], ['Not now', '']], cap: w === 'this Mac' ? 'macOS asks next' : 'Android asks next' }),
  explainWeb: () => ({ lead: `<div class="vn-padtile">${pad('listen', 30)}</div>`, h: 'Delu needs your microphone to hear you',
    p: 'Your voice is turned into text by your browser, on this computer, and nothing is recorded. Nothing is heard until you press Speak.', flow: flow('<b>your voice</b>', 'text, in this browser', 'your notes'),
    acts: [['Continue', 'primary'], ['Not now', '']], cap: 'your browser asks next' }),
  chrome: () => ({ lead: `<div class="vn-padtile">${ic('i-cloud')}</div>`, h: 'Use Chrome’s speech?',
    p: 'Chrome sends your voice to Google to turn it into text. Google’s terms apply. You can use on-device speech or your own key instead.', flow: flow('<b>your voice</b>', '<b>google</b>', 'text, in this browser'),
    acts: [['Use Chrome’s speech', 'primary'], ['Not now', '']], cap: 'remembered for this browser · change it in Settings, Voice' }),
  android: () => ({ lead: `<div class="vn-padtile">${ic('i-cloud')}</div>`, h: 'Use this phone’s speech service?',
    p: 'Your phone’s speech service may send your voice to its maker’s servers to turn it into text. Their terms apply. You can download on-device speech or use your own key instead.', flow: flow('<b>your voice</b>', '<b>the phone maker</b>', 'text, on this phone'),
    acts: [['Use the phone’s speech', 'primary'], ['Not now', '']], cap: 'remembered for this phone · change it in Settings, Voice' }),
};
const choices = (touch) => `<h4>No on-device speech here</h4><p>This phone can’t turn speech into text by itself yet. Pick how Delu should hear you.</p>
  <div class="vn-choice">${ic('i-download')}<span><b>Download English speech</b><small>About 60 MB, through Android. After that your voice never leaves this phone.</small></span><span class="chev">${ic('i-chev-r')}</span></div>
  <div class="vn-choice">${ic('i-key')}<span><b>Use your own key</b><small>OpenAI or Groq. Your voice goes to them with your key.</small></span><span class="chev">${ic('i-chev-r')}</span></div>
  <div class="vn-choice">${ic('i-cloud')}<span><b>Use this phone’s speech service</b><small>May send your voice to the phone maker’s servers.</small></span><span class="chev">${ic('i-chev-r')}</span></div>`;
const dialog = (k, arg) => { const s = SHEET[k](arg);
  return `<div class="scrim"></div><div class="vn-dlg" role="dialog" aria-label="${s.h}">${s.lead}<h4>${s.h}</h4><p>${s.p}</p>${s.flow}<div class="vn-acts"><button class="btn btn--primary">${s.acts[0][0]} ${kbd('↵')}</button><button class="btn">${s.acts[1][0]} ${kbd('esc')}</button></div><div class="vn-cap" style="text-align:left">${s.cap}</div></div>`; };
const sheetOf = (k, arg) => { const s = SHEET[k](arg);
  return `<div class="scrim"></div><div class="sheet vn-sh" role="dialog" aria-label="${s.h}"><div class="grab"></div>${s.lead}<h4>${s.h}</h4><p>${s.p}</p>${s.flow}<div class="vn-acts"><button class="btn btn--primary">${s.acts[0][0]}</button><button class="btn">${s.acts[1][0]}</button></div><div class="vn-cap">${s.cap}</div></div>`; };

// ---------- errors: said plainly, at the mic, with one way forward ----------
const ERR = {
  nomic: ['i-mic-off', 'No microphone found', 'Plug one in, or check your sound settings.', 'Open sound settings'],
  denied: ['i-mic-off', 'Delu can’t use the microphone', 'Allow it in System Settings, Privacy & Security, Microphone. Delu won’t ask again by itself.', 'Open System Settings'],
  deniedAndroid: ['i-mic-off', 'Delu can’t use the microphone', 'Allow the microphone in this app’s settings. Delu won’t ask again by itself.', 'Open app settings'],
  deniedWeb: ['i-mic-off', 'This site can’t use the microphone', 'Tap the icon left of the address, then allow Microphone for this site.', 'Show me where'],
  inuse: ['i-mic-off', 'Another app is using the microphone', 'Speak works again when it lets go.', ''],
  key: ['i-key', 'Your speech key didn’t work', 'Check it in Settings. The voice note is in Unfiled with its recording, waiting to be turned into text.', 'Open Settings'],
  busy: ['i-cloud', 'The speech service is busy', 'Trying again at 14.36. The voice note is safe in Unfiled.', 'Try now'],
  nothing: ['i-mic', 'Didn’t hear anything.', 'Nothing was saved.', 'Speak again'],
  full: ['i-mic-off', 'Your device is full, so listening stopped', 'What was heard is saved in Unfiled.', 'Show it'],
  pack: ['i-download', 'Getting English speech ready · 40 %', 'A one-time download through macOS. Speak works when it’s done.', ''],
};
const errPop = (k, o = {}) => { const [icon, h, p, act] = ERR[k];
  return `<div class="vn-pop is-narrow ${o.cls || ''}" role="alert" style="${o.style || ''}"><div class="vn-h">${k === 'nothing' ? pad('worry', 28) : `<span class="kg" style="background:var(--paper-3);color:var(--ink-2);width:28px;height:28px">${ic(icon)}</span>`}<b>${h}</b></div><div class="vn-b" style="padding-top:4px"><p style="color:var(--ink-2);padding-left:38px">${p}</p>${act ? `<div class="vn-acts" style="padding-left:38px"><button class="btn">${act}</button></div>` : ''}</div></div>`; };
const errSheet = (k) => { const [icon, h, p, act] = ERR[k];
  return `<div class="sheet vn-sh" role="alert"><div class="grab"></div>${k === 'nothing' ? `<div class="vn-padtile">${pad('worry', 30)}</div>` : `<div class="vn-padtile">${ic(icon)}</div>`}<h4>${h}</h4><p>${p}</p>${act ? `<div class="vn-acts"><button class="btn${k === 'nothing' ? ' btn--primary' : ''}">${act}</button></div>` : ''}</div>`; };


// ---------- unfiled ----------
const UNFILED = [
  { q: T.c, m: ['today 14.32', '0:07', 'on this mac'] },
  { q: 'What if the newsletter went out every other week, and the off weeks were just one link and one sentence about why.', m: ['today 09.05', '0:21', 'on this phone'] },
  { st: ['i-recover', 'Recovered from 14.32'], q: 'The landlord said the permit comes with the flat but I never saw that in writing, so before we', m: ['yesterday 14.32', '1:12', 'on this phone', 'the last few seconds were lost'] },
  { st: ['i-cloud', 'Waiting for the network'], wait: 'It’ll be turned into text when you’re back online.', m: ['yesterday 18.40', '2:03 of sound, kept for 24 h', '→ openai'], act: 'Use on-device speech instead' },
];
const urow = (u, o = {}) => `<div class="vn-u${o.kf ? ' is-kf' : ''}">${u.st ? `<div class="st8">${ic(u.st[0])}${u.st[1]}</div>` : ''}${u.q ? `<p class="q">${u.q}</p>` : `<p class="wait">${u.wait}</p>`}<div class="m">${u.m.join(' · ')}</div>
  ${o.acts === false ? '' : `<div class="acts">${u.act && !o.touch ? `<button class="btn">${u.act}</button>` : `<button class="btn${o.kf ? ' btn--primary' : ''}" data-go="sure">${u.q ? 'File' : 'Details'}${o.kf ? ' ' + kbd('↵') : ''}</button>`}${o.touch ? '' : `<button class="btn btn--ghost btn--icon" aria-label="More">${ic('i-more')}</button>`}</div>`}</div>`;
const unfiledPage = (o = {}) => `<div class="vn-page"><h3>Unfiled</h3><p class="intro">Voice notes you haven’t placed yet. They stay here until you file or delete them.</p>${UNFILED.map((u, i) => urow(u, { kf: i === 0 && !o.touch, touch: o.touch })).join('')}<div class="vn-u" style="border-top:1px solid var(--rule);padding:0"></div></div>`;

// ---------- settings, voice ----------
const opt = (label, hint, ctl) => `<div class="opt"><span>${label}${hint ? `<small>${hint}</small>` : ''}</span>${ctl}</div>`;
const sw = on => `<span class="sw${on ? ' is-on' : ''}" role="switch" aria-checked="${!!on}"></span>`;
const seg = (items, on) => `<div class="seg">${items.map((t, i) => `<div${i === on ? ' class="is-on"' : ''}>${t}</div>`).join('')}</div>`;
const setSpeech = (o = {}) => `<div class="grp"><div class="sec-label">Speech</div>
  <div class="prov vn-eng"><div class="prov-row is-sel"><span class="tile">${ic('i-mic')}</span><span><b>${o.where || 'On this Mac'}</b><small>Apple speech, on the device. No recording is kept.</small></span><span class="state ok">${ic('i-check', 'ok-i')}In use</span></div>
  <div class="prov-row"><span class="tile">${ic('i-key')}</span><span><b>Your own key</b><small>OpenAI or Groq. Your voice goes to them with your key.</small></span><span class="state">Add key</span></div></div>
  <div class="privacy">${ic('i-lock')}<span>Your voice is turned into text ${(o.where || 'On this Mac').replace('On ', 'on ')}. No audio file is written, and nothing is heard until you press Speak.</span></div></div>`;
const setTalk = (o = {}) => `<div class="grp"><div class="sec-label">Speaking</div>
  ${opt('English', '', seg(['British', 'American'], 0))}
  ${opt('Longest voice note', 'Listening stops and saves at the limit.', seg(['2', '5', '10', '30 min'], 2))}
  ${opt('Leave out um and uh', 'Only um, uh, er, erm, hmm and mm, and only on their own. Show what I said keeps the original.', sw(false))}
  ${o.touch ? '' : opt('Shortcut', 'Tap to start and stop. Hold to talk.', `<span class="kbd">⌘⇧M</span>`)}</div>`;
const setFiling = () => `<div class="grp"><div class="sec-label">Filing</div>
  ${opt('Delu suggests where it goes', 'To suggest where a voice note goes, Delu sends its text and the titles of up to 8 notes, with one short passage each, to your model.', sw(true))}
  ${opt('Delu suggests a title for new notes', 'For a new note, Delu sends the voice note’s text to your model and suggests a title made of your own words. You choose whether to use it.', sw(true))}
  ${opt('Delu reads voice notes after filing', 'One read of the new paragraphs. It counts toward the hourly cap.', sw(true))}
  ${opt('Put voice notes straight into Inbox', 'Skips the card. Every filing still shows Undo.', sw(false))}</div>`;
const setKeep = () => `<div class="grp"><div class="sec-label">Recordings and history</div>
  ${opt('Keep recordings', 'Recordings are saved in your notes folder, next to your notes. They sync like any file.', sw(false))}
  ${opt('Keep filed voice notes for', 'So you can see what you said or take one back out. With git sync, deleted files stay in your history.', seg(['1 day', '30 days', 'Forever'], 1))}</div>`;
const setHead = '<div class="set-h"><h3>Voice</h3><p>Speak a note from anywhere. What you said goes in as you said it; Delu only suggests where.</p></div>';
const setNav = (act = 'Voice') => `<nav class="sb" aria-label="Settings"><div class="sb-top"><span class="wc"><i></i><i></i><i></i></span>${ic('i-sidebar')}</div><div class="vault">${ic('i-chev-l')}<span style="margin-left:-2px">Settings</span></div><ul class="sb-list set-nav" style="padding:0 8px">${[['i-gear', 'General'], ['i-compose', 'Editor'], ['i-delu', 'Delu'], ['i-mic', 'Voice'], ['i-graph', 'Connections'], ['i-folder', 'Library and sync'], ['i-kbd', 'Shortcuts']].map(([i, t]) => `<li class="sb-item${t === act ? ' is-active' : ''}">${ic(i)}<span class="t">${t}</span></li>`).join('')}</ul><div class="sb-foot"><span>delu pad 0.1.0</span></div></nav>`;

// ---------- the block menu on a spoken paragraph ----------
const provMenu = (style = '', o = {}) => `<div class="vn-menu" style="width:264px;${style}" role="menu"><div class="mh">Spoken 4 Dec 14.32 · ${o.where || 'on this Mac'}</div>
  <div class="mr is-sel">${ic('i-mic')}Show what I said</div><div class="mr">${ic('i-undo')}Take it back out</div><hr>
  <div class="mr">${ic('i-up')}Move up${o.touch ? '' : kbd('⌥↑')}</div><div class="mr">${ic('i-copy')}Duplicate</div><div class="mr is-del">${ic('i-trash')}Delete</div></div>`;
const saidPop = (style = '') => `<div class="vn-pop is-narrow" style="${style}" role="dialog" aria-label="What I said"><div class="vn-h"><b>What I said</b><span class="m">as heard · apple speech</span></div><div class="vn-b" style="padding-top:6px"><p class="vn-live" style="font-size:15.5px">So the real question is who pays when a city stops asking for parking. If the developer builds too few spaces, <span class="vn-low">um,</span> the cars don’t vanish, they end up on the street outside…</p><div class="vn-acts"><button class="btn">Copy</button><span class="sp"></span><span style="font:400 11px var(--font-mono);color:var(--ink-3)">kept for 30 days</span></div></div></div>`;

// ---------- frames ----------
const F = (id, kind, html) => { frames.push({ id, kind }); return fwrap(id, html); };
const D = (id, theme, o) => F(id, 'desktop', win(id, theme, o));
const Ph = (id, theme, o) => F(id, 'phone', phone(id, theme, o));
const Tb = (id, theme, o) => F(id, 'tablet', tablet(id, theme, o));
const board = (id, theme, cols, cells, o = {}) => F(id, 'crop', `<div class="crop" id="${id}" data-theme="${theme}"><div class="cells" style="grid-template-columns:repeat(${cols},minmax(0,1fr))">${cells.map(([cap, html, span]) => `<div class="cell${o.touch ? ' touchcell' : ''}"${span ? ` style="grid-column:span ${span}"` : ''}><div class="cap">${cap}</div>${html}</div>`).join('')}${'<div class="cell"></div>'.repeat((cols - cells.reduce((n, c) => n + (c[2] || 1), 0) % cols) % cols)}</div></div>`);
const tip = (style) => `<div class="vn-tip" role="tooltip" style="${style}">Speak ${kbd('⌘⇧M')}<small>hold to talk</small></div>`;
const palette = `<div class="scrim"></div><div class="pal" role="dialog" aria-label="Command palette"><div class="pal-in">${ic('i-search')}<span>&gt; speak</span><span class="caret"></span></div>
  <div class="pal-sec">Commands</div><div class="pal-list"><div class="pal-row is-sel"><span class="ico">${ic('i-mic')}</span><span><u>Speak</u> a note<span class="sub">hold the keys to talk, tap to start and stop</span></span><span class="r">${kbd('⌘⇧M')}</span></div>
  <div class="pal-row"><span class="ico">${ic('i-mic')}</span><span>Show unfiled voice notes<span class="sub">3 waiting</span></span><span class="r"></span></div>
  <div class="pal-row"><span class="ico">${ic('i-gear')}</span><span>Settings: Voice</span><span class="r"></span></div></div>
  <div class="pal-foot"><span>${kbd('↑')} ${kbd('↓')} move</span><span>${kbd('↵')} run</span><span class="end"><span>${kbd('esc')} close</span></span></div></div>`;
const libScreen = (o = {}) => `<div class="lib"><div class="lib-head"><span class="logo"><svg class="mk" aria-hidden="true"><use href="#i-logo"/></svg></span>Field Notes<span class="chev">${ic('i-chev-d')}</span><span class="end"><span class="ib vn-mic${o.mic === 'live' ? ' is-live' : ''}" role="button" aria-label="Speak a note" data-go="listening">${ic(o.mic === 'live' ? 'i-stop' : 'i-mic')}</span><span class="ib">${ic('i-graph')}</span><span class="ib">${ic('i-gear')}</span></span></div>
  <div class="lib-search">${ic('i-search')}<span>Search or jump to…</span></div>
  <div class="lib-label" style="padding-top:6px;display:flex">Unfiled<span style="margin-left:auto;font:500 12px var(--font-mono)">3</span></div>
  <div class="lib-u">${urow(UNFILED[0], { acts: false })}${urow(UNFILED[1], { acts: false })}<div class="lib-item" style="padding:0;color:var(--ink-3);font-size:14px;min-height:44px">Show all 3${ic('i-chev-r')}</div></div>
  <ul class="lib-list" style="margin-top:6px"><li class="lib-item">${ic('i-today')}<span class="t">Today</span></li><li class="lib-item">${ic('i-inbox')}<span class="t">Inbox</span><span class="n">3</span></li><li class="lib-item">${ic('i-pin')}<span class="t">Pinned</span></li></ul><div class="lib-label">Notes</div>
  <ul class="lib-list"><li class="lib-item">${ic('i-chev-d')}<span class="t">Essays</span><span class="n">7</span></li><li class="lib-item lv2 two"><span class="t">${NOTE}<small>2 min ago · 4 margin notes</small></span></li><li class="lib-item lv2 two"><span class="t">In defence of boring software<small>yesterday · 1 open point</small></span></li><li class="lib-item">${ic('i-chev-r')}<span class="t">Reading notes</span><span class="n">38</span></li></ul></div>
  <div class="dock" style="background:var(--paper-2)"><span class="path">~/Notes · 412 files</span><span class="round">${ic('i-folder-plus')}</span><button class="btn btn--primary">${ic('i-compose')} New note</button></div>`;
const libPhone = (id, theme, o = {}) => F(id, 'phone', dev(id, 'phone', theme, `<div class="vn-stage">${libScreen(o)}${o.over || ''}</div>`));
const touchRing = style => `<span class="touch" style="${style}"></span>`;
const holdDock = (k = 'hold') => `<div class="dock"><div class="vn-holdbar"><span class="t">0:03</span>${meter(k === 'cancel' ? 0 : 0.5).replace('vn-meter"', 'vn-meter" style="overflow:hidden;flex:1;min-width:0"')}<span class="x"${k === 'cancel' ? ' style="color:var(--ink)"' : ''}>${ic('i-chev-l')}${k === 'cancel' ? 'release to cancel' : 'slide to cancel'}</span></div>${k === 'cancel' ? `<span class="round vn-mic" role="button">${ic('i-mic')}</span>` : micDock(k === 'lock' ? 'locked' : 'hold')}<button class="btn btn--hl" disabled>Check me</button></div>`;
const holdOver = (k = 'hold') => `<div class="vn-pop" style="left:12px;right:12px;width:auto;top:8px"><div class="vn-b" style="padding:12px 16px"><p class="vn-live" style="font-size:17.5px">${k === 'cancel' ? '<span class="old">So the real question is who pays when</span>' : LIVE.short.replace('a city stops asking for <span class="part">parking</span>', '<span class="part">a city</span>')}</p></div></div>
  ${k === 'cancel' ? '' : `<div class="vn-rail${k === 'lock' ? ' is-on' : ''}" style="left:217px;bottom:100px"><span class="lk">${ic(k === 'lock' ? 'i-lock' : 'i-lock-open')}</span>${k === 'lock' ? '' : ic('i-up')}</div>`}
  ${k === 'hold' ? `<span class="vn-hint" style="right:14px;bottom:226px">slide up to lock</span>` : k === 'lock' ? `<span class="vn-hint" style="right:14px;bottom:166px">locked · let go and keep talking</span>` : `<span class="vn-hint" style="left:14px;bottom:100px">nothing is kept</span>`}
  ${touchRing(k === 'hold' ? 'left:221px;bottom:32px' : k === 'lock' ? 'left:221px;bottom:108px' : 'left:118px;bottom:32px')}`;
const placeBar = (o = {}) => o.touch
  ? `<div class="vn-bar" role="toolbar"><span class="ib">${ic('i-up')}</span><span class="ib">${ic('i-down')}</span><span class="sp"></span><button class="btn" data-go="sure">Cancel</button><button class="btn btn--primary" data-go="filed">Put it here</button></div>`
  : `<div class="vn-bar" role="toolbar"><span class="x">after ¶ <i>Scrap the mandates and developers…</i></span><button class="btn btn--icon" aria-label="Move up">${ic('i-up')}</button><button class="btn btn--icon" aria-label="Move down">${ic('i-down')}</button><span class="sep"></span><button class="btn btn--primary" data-go="filed">Put it here ${kbd('↵')}</button><button class="btn" data-go="sure">Cancel ${kbd('esc')}</button></div>`;
const readSheet = `<div class="sheet is-safe k-question" role="dialog" aria-label="Question"><div class="grab"></div><div class="sheet-tabs">${kg('counter', 'is-off')}${kg('assume', 'is-off')}${kg('question')}${kg('fallacy', 'is-off')}${kg('contra', 'is-off')}<span class="pos">3 of 5</span></div>
  <h4>Question <span>· ambiguity</span></h4><p class="body">You said thirty, then forty percent. Which one do you stand by?</p><p class="meta">read just now, after you filed it · hy4-flash</p>
  <div class="sheet-actions"><button class="btn btn--primary">Fair point</button><button class="btn">Dismiss</button><button class="btn">Argue back</button><button class="btn btn--icon" aria-label="Pin">${ic('i-pin')}</button></div><div class="sheet-hint">Delu read this because you spoke it. It never comments on how speech is worded.</div></div>`;
const readIcard = `<div class="row row--card has-open"><div class="hd"></div><div class="ct"><div class="icard k-question"><div class="mn-head">${kg('question')}<span class="mn-kind">Question</span><span class="sub">ambiguity</span><span class="end">3 of 5</span></div><p class="mn-body" style="padding-left:30px">You said thirty, then forty percent. Which one do you stand by?</p><p class="mn-meta">read just now, after you filed it · hy4-flash</p><div class="mn-actions"><button class="btn btn--primary">Fair point</button><button class="btn">Dismiss</button><button class="btn">Argue back</button><button class="btn btn--icon" aria-label="Pin">${ic('i-pin')}</button></div></div></div></div>`;


const cssTouch = `
.dev .vn-pick{position:static;width:auto;border:0;box-shadow:none;background:none;border-radius:0;font-size:15px;margin:0 -8px}
.dev .vn-pick .pal-in{height:48px;border:1px solid var(--rule-3);border-radius:var(--r-md);margin:0 8px 6px;font-size:15.5px}
.dev .vn-pick .vn-pr{min-height:56px;padding:6px 10px;border-radius:var(--r-md)}
.dev .vn-pick .vn-pr q{font-size:15.5px}
.dev .vn-pick .vn-pr small{font-size:11.5px}
.dev .vn-pick .sec{font-size:12.5px;font-weight:650;padding:12px 10px 4px}
.dev .vn-menu{position:static;width:auto !important;border:0;box-shadow:none;background:none;padding:0;font-size:15.5px}
.dev .vn-menu .mr{height:52px;padding:0 4px;gap:14px}
.dev .vn-menu .mr svg.i{width:20px;height:20px}
.dev .vn-menu .mh{font-size:11.5px;margin:0 0 6px;padding:2px 4px 12px}
.dev .vn-menu hr{margin:6px 0}
.dev .vn-menu .mr.is-sel{background:none}
.dev .vn-set .opt:has(.seg){flex-wrap:wrap;gap:8px;padding:10px 0 12px}
.dev .vn-set .opt:has(.seg)>span{flex:0 0 100%}
.dev .vn-set .opt:has(.seg) .seg{margin-left:0}
.vn-empty{display:grid;justify-items:center;text-align:center;gap:8px;width:300px;margin:0 auto;padding-top:300px}
.vn-empty h4{font-size:19px;font-weight:700;letter-spacing:-0.02em;margin:6px 0 0}
.vn-empty p{color:var(--ink-2);font-size:14px;line-height:1.5}
.cast{display:flex;flex-wrap:wrap;gap:var(--s5) var(--s6);margin-top:var(--s6);font-size:14px;color:var(--ink-2);align-items:flex-start}
.cast div{display:grid;grid-template-columns:44px minmax(0,200px);gap:12px;align-items:center}
.cast b{display:block;color:var(--ink);font-weight:650}
`;

// ================= the figures =================
const sp = 'left:408px;transform:translateX(-50%)';   // bottom centre of the text column on desktop
const scrim = '<div class="scrim"></div>';

fig('entry', 'Speak: where it starts', 'One control on every surface: beside Check me in the top bar, in the phone dock between the notes pill and Check me, and in the phone library header for capture when no note is open. It is an ordinary button, never pear: pear means yours, and Check me keeps the only pear button. A new Unfiled row sits under Pinned and shows only when something waits there.', [
  D('desktop-entry', 'light', { top: { mic: 'hover' }, over: tip('top:3px;right:150px') }),
  Ph('phone-entry-dock', 'light', {}),
  libPhone('phone-entry-library', 'light'),
  Tb('tablet-entry', 'light', {}),
  D('desktop-palette-speak', 'light', { winOver: palette }),
], '<b>Keys:</b> ⌘⇧M taps to start and stop; held, it is push to talk. The palette row is <code>&gt; Speak a note</code>. In Focus the button hides with the bars and the keys still work.');

const micCells = () => [
  ...[['rest', 'top bar · rest'], ['hover', 'hover'], ['press', 'pressed · 1 px down, 90 ms'], ['live', 'listening · tap started'], ['hold', 'holding · push to talk'], ['locked', 'locked'], ['blocked', 'blocked · permission denied'], ['na', 'unavailable · no mic or engine']].map(([s, cap]) => [cap, `<div class="cellrow"><div class="tbx">${micTop(s)}<button class="btn btn--hl">Check me ${kbd('⌘↵')}</button></div></div>`]),
  ...[['rest', 'phone dock · rest'], ['live', 'listening'], ['blocked', 'blocked'], ['na', 'unavailable']].map(([s, cap]) => [cap, `<div class="cellrow"><div class="dock">${micDock(s)}<button class="btn btn--hl">Check me</button></div></div>`]),
  ['library header · rest', `<div class="cellrow"><div class="libx">Field Notes<span class="ib vn-mic" style="margin-left:18px">${ic('i-mic')}</span><span class="ib">${ic('i-gear')}</span></div></div>`],
  ['library header · listening', `<div class="cellrow"><div class="libx">Field Notes<span class="ib vn-mic is-live" style="margin-left:18px">${ic('i-stop')}</span><span class="ib">${ic('i-gear')}</span></div></div>`],
  ['tablet top bar · rest', `<div class="cellrow touchcell"><div class="tbx" style="height:56px">${micTab('rest')}<button class="btn btn--hl">Check me</button></div></div>`],
  ['tablet top bar · listening', `<div class="cellrow touchcell"><div class="tbx" style="height:56px">${micTab('live')}<button class="btn btn--hl">Check me</button></div></div>`],
];
fig('mic-states', 'The mic control, every state', 'Open means ink: the same “on” as a switch. There is no red dot and nothing pulses; the elapsed time in mono is the sign of life, and it changes once a second. Blocked keeps its shape and can still be tapped, because the tap is what explains how to allow the microphone. Unavailable is the plain disabled style.', [
  board('mic-states', 'light', 4, micCells()), board('mic-states-dark', 'dark', 4, micCells()),
]);

fig('first-time', 'First time: why the mic, and where your voice goes', 'Delu’s own sheet comes before the system prompt and says three facts: where speech becomes text, that nothing is recorded, and that nothing is heard until you press. The data path is drawn as one mono line. Where there is no on-device speech, the choices are listed with what each one sends; cloud speech built into a browser or a phone is allowed only after its own consent sheet, which names who receives the audio.', [
  D('desktop-explainer', 'light', { top: { mic: 'press' }, winOver: dialog('explain', 'this Mac') }),
  Ph('phone-explainer', 'light', { over: sheetOf('explain', 'this phone') }),
  Ph('phone-no-engine', 'light', { over: scrim + `<div class="sheet vn-sh" role="dialog" aria-label="No on-device speech here"><div class="grab"></div>${choices(true)}<div class="vn-acts"><button class="btn">Not now</button></div></div>` }),
  Ph('phone-consent-cloud', 'light', { over: sheetOf('chrome') }),
  Ph('phone-consent-android', 'light', { over: sheetOf('android') }),
  D('desktop-consent-cloud', 'light', { top: { mic: 'press' }, winOver: dialog('chrome') }),
], '<b>Delu appears once here</b>, perked up, on the sheet that asks for the microphone. The consent sheets carry a plain cloud icon instead: a decision about where audio goes is not the place for a character.');

fig('listening', 'Listening', 'Wide screens: a popover under the top-bar mic, over the margin column, so it never covers the line being written. Phone: a bottom sheet with a large Stop. The words appear in serif as the engine hears them, because they are yours; words still settling are grey. Header, level and controls stay put; only the words scroll, newest at the bottom. The level is a line of pencil strokes that ink in with the voice and sit still in a quiet room.', [
  D('desktop-listening', 'light', { top: { mic: 'live' }, over: listenPop('live') }),
  D('desktop-listening-dark', 'dark', { top: { mic: 'live' }, over: listenPop('live') }),
  Ph('phone-listening', 'light', { mic: 'live', over: listenSheet('live') }),
  Ph('phone-listening-dark', 'dark', { mic: 'live', over: listenSheet('left') }),
  Ph('phone-paused', 'light', { mic: 'live', over: listenSheet('pausedQuiet') }),
  Ph('phone-listening-cloud', 'light', { mic: 'live', over: listenSheet('cloud') }),
  Tb('tablet-listening', 'light', { top: { mic: 'live' }, over: listenPop('live', { where: 'tablet' }) }),
], '<b>Delu:</b> at rest it is the logo in one colour, eyes shut over a small round mouth. When listening starts it perks up, once: the eyes open wide, the mouth closes up and the turned corner stands up like an ear, and it holds that pose. Paused, it shuts its eyes again. It never moves while you talk, and its mouth never mimes speech.');
fig('listening-states', 'Listening, every state', 'Starting shows the surface at once and the word “Listening” only when the engine is ready. Quiet: the strokes are flat and nothing repaints. The last 30 seconds replace the elapsed time with what is left. Paused keeps every word. A cloud engine says where the audio is going, every time, in mono.', [
  board('listening-states', 'light', 3, [['starting · under 300 ms', listenPop('starting')], ['listening · first words', listenPop('live', { words: 'short', t: '0:04' })], ['quiet room · nothing moves', listenPop('quiet')],
    ['0:30 left · older words scroll off', listenPop('left')], ['paused by you', listenPop('paused')], ['paused after 30 s of quiet', listenPop('pausedQuiet')],
    ['paused by a call', listenPop('pausedCall')], ['finishing', listenPop('finishing')], ['cloud engine · → openai', listenPop('cloud')]]),
]);

fig('hold', 'Hold to talk, slide to lock or cancel', 'Press for longer than 300 ms and the mic listens while held. The button does not move under the thumb; the rest of the dock becomes the elapsed time, the level and the way out. A rail above the thumb carries the lock: slide up 48 px and listening continues after release. Slide away and nothing is kept. The words show at the top of the screen, clear of the hand.', [
  Ph('phone-hold', 'light', { dockHtml: holdDock('hold'), over: holdOver('hold') }),
  Ph('phone-hold-lock', 'light', { dockHtml: holdDock('lock'), over: holdOver('lock') }),
  Ph('phone-hold-cancel', 'light', { dockHtml: holdDock('cancel'), over: holdOver('cancel') }),
], '<b>Follows the finger 1:1</b> and lands on the soft spring. With a keyboard: hold ⌘⇧M, press Space to lock, Esc to cancel.');

fig('transcribing', 'Finishing: speech becomes text', 'After Stop the engine settles the last words. The surface says “Finishing…” for a few seconds at most, the grey words turn to ink, and Delu looks down at them. With a cloud engine and no network the voice note is saved at once and turned into text later; the sheet says so and offers on-device speech instead.', [
  D('desktop-transcribing', 'light', { top: { mic: 'live', t: '0:58' }, over: listenPop('finishing') }),
  Ph('phone-transcribing', 'light', { mic: 'live', over: listenSheet('finishing') }),
  Ph('phone-waiting-network', 'light', { over: `<div class="sheet vn-sh" role="status"><div class="grab"></div><div class="vn-padtile">${ic('i-cloud')}</div><h4>Saved</h4><p>It’ll be turned into text when you’re back online. It waits in Unfiled.</p><div class="vn-acts"><button class="btn">Use on-device speech instead</button><button class="btn btn--primary">OK</button></div><div class="vn-cap">2:03 of sound · kept on this phone for 24 h · → openai</div></div>` }),
]);

fig('card-sure', 'Where should this go? Sure', 'One note, the spot in it, and the reason: a passage of your own that the voice note matches, found on the device. The preview shows the spot before anything is written: the end of the block before, what you said inside a dashed outline, the start of the block after. Put it here is the one tap; it is never pressed for you.', [
  D('desktop-card-sure', 'light', { over: cardPop('sure') }),
  D('desktop-card-sure-dark', 'dark', { over: cardPop('sure') }),
  Ph('phone-card-sure', 'light', { doc: { from: 'mid' }, over: cardSheet('sure') }),
  Ph('phone-card-sure-dark', 'dark', { doc: { from: 'mid' }, over: cardSheet('sure') }),
  Tb('tablet-card-sure', 'light', { over: cardDock('sure') }),
], '<b>No scores.</b> Confidence shows as what the card offers, in words: “It continues a note you’ve written”, “Probably one of these”, “Not sure where this goes”, “This sounds new”.');
fig('card-likely', 'Likely: one of three', 'The top three as rows, the first selected and previewed. Rows, not chips: three note titles do not fit side by side at 390. Keys 1 to 3 pick one; the reason, spot and preview follow the selection.', [
  D('desktop-card-likely', 'light', { over: cardPop('likely') }),
  Ph('phone-card-likely', 'light', { doc: { from: 'mid' }, over: cardSheet('likely') }),
  Tb('tablet-card-likely', 'light', { over: cardDock('likely') }),
]);
fig('card-unsure', 'Unsure: Delu does not guess', 'Nothing is selected and Put it here is off until you pick. New note and Inbox come first, then “or maybe”. Delu looks sheepish.', [
  D('desktop-card-unsure', 'light', { over: cardPop('unsure') }),
  Ph('phone-card-unsure', 'light', { doc: { from: 'mid' }, over: cardSheet('unsure') }),
]);
fig('card-new', 'New topic, and the title Delu suggests', 'The title field starts with your first words and is what Create note writes if you do nothing. Under it Delu may suggest a title: sans, dashed outline, Delu mark, exactly the mark of a proposed relation. Use it moves the suggestion into the field, where it becomes yours and can be edited; the row then says so and offers Undo. The body of the note is what you said, word for word.', [
  D('desktop-card-new', 'light', { over: cardPop('new') }),
  D('desktop-card-new-taken', 'light', { over: cardPop('new', { title: 'taken' }) }),
  Ph('phone-card-new', 'light', { doc: { from: 'mid' }, over: cardSheet('new') }),
  Ph('phone-card-new-taken', 'light', { doc: { from: 'mid' }, over: cardSheet('new', { title: 'taken' }) }),
  Ph('phone-card-new-dark', 'dark', { doc: { from: 'mid' }, over: cardSheet('new') }),
  Tb('tablet-card-new', 'light', { over: cardDock('new') }),
  board('title-states', 'light', 2, [['thinking · the row is reserved, nothing moves later', `<div style="max-width:376px">${titleBlock('wait')}</div>`], ['suggested · sans, dashed, not yet yours', `<div style="max-width:376px">${titleBlock('shown')}</div>`], ['taken · it is in the field and it is yours', `<div style="max-width:376px">${titleBlock('taken')}</div>`], ['no suggestion · AI off, offline, or it failed a check', `<div style="max-width:376px">${titleBlock('none')}</div>`]]),
], '<b>Every word of the suggestion was said.</b> A suggestion that adds a word you did not say is dropped before it is shown (spec §7.5, rule 2). There is one suggestion per voice note and no “try again”.');

const lowText = 'So the real question is who pays when a city stops asking for parking. If the developer builds too few spaces, the cars don’t <span class="vn-low">vanish</span>, they end up on the street outside, and the <span class="vn-low">neighbours carry</span> that cost.';
const noteBox = (icon, text, btn) => `<div class="vn-note">${ic(icon)}<span>${text}</span>${btn ? `<button class="btn">${btn}</button>` : ''}</div>`;
fig('card-states', 'The card, other states', 'Words the speech engine was unsure of are grey with a fine dotted line, in the card only; nothing like it enters the note, and it cannot be mistaken for one of Delu’s five underlines, which are coloured and heavier. An edited voice note has a solid edge and keeps what was heard one tap away.', [
  board('card-states', 'light', 3, [
    ['unsure words · tap one to fix it', cardPop('sure', { text: lowText, extra: noteBox('i-mic', 'The dotted words are the speech engine’s guesses. Tap one to fix it.') })],
    ['edited by you · show what I said', cardPop('sure', { text: T.aShort.replace('So the real question is', 'The real question is'), edit: true, extra: `<div class="vn-said">edited · <u>Show what I said</u></div>` })],
    ['suggested on this device · AI off or offline', cardPop('sure', { text: T.aShort, local: true })],
    ['another language', cardPop('unsure', { meta: '0:09 · on this mac' }).replace(T.c, 'Also die eigentliche Frage ist, wer zahlt, wenn die Stadt keine Parkplätze mehr verlangt.').replace('<div class="vn-acts">', noteBox('i-delu', 'This sounded like another language. It’s saved as heard; Delu reads English only, so it won’t read this one.') + '<div class="vn-acts">')],
    ['the note changed while the card was open', cardPop('sure', { text: T.aShort, off: true, extra: noteBox('i-next', 'This note changed. Pick the spot again.', 'Pick the spot') })],
    ['web · the tab was hidden', cardPop('sure', { text: T.s1, meta: '0:19 · in this browser', extra: noteBox('i-pause', 'Stopped when the tab was hidden. What was heard is here.') })],
  ]),
  D('desktop-card-empty', 'light', { sb: { tree: [], bare: true, unfiled: 0, files: '0 files', active: 'none' }, top: { crumb: '<b>Field Notes</b>', reader: false }, body: `<div class="vn-empty"><span class="vn-padtile">${ic('i-doc')}</span><h4>Nothing here yet</h4><p>Write a note, or speak one. It lands in this folder as a plain Markdown file.</p></div>`, over: cardPop('empty', { by: 'no notes to compare it with yet' }), st: { path: '~/Notes', saved: '0 files', reader: 'Delu is idle', words: '0 words' } }),
  Ph('phone-card-empty', 'light', { bar: mbar('Field Notes', `<span class="ib">${ic('i-gear')}</span>`, false), body: '<div class="doc"></div>', dock: false, over: cardSheet('empty', { by: 'no notes to compare it with yet' }) }),
]);

fig('picker', 'Somewhere else: the picker', 'The other suggestions with their reasons, a search over every note with the quick switcher’s matching, then New note and Inbox. A row’s menu holds “Never suggest for voice”.', [
  D('desktop-picker', 'light', { over: cardPop('sure') + pickerPop({ style: 'top:124px;right:14px' }) }),
  D('desktop-picker-search', 'light', { over: cardPop('sure') + pickerPop({ search: true, style: 'top:124px;right:14px' }) + rowMenu('top:252px;right:26px') }),
  Ph('phone-picker', 'light', { doc: { from: 'mid' }, over: `<div class="sheet vn-sheet" style="top:10px" role="dialog" aria-label="Choose a note"><div class="grab"></div><div class="vn-pick">${pickerBody()}</div></div>` }),
]);

fig('placement', 'The spot, shown in the note', 'Show in note opens the note at the spot with the voice note drawn as a ghost block between the real ones. It is an overlay: not in the file, not in the editor. ↑ and ↓ step through the valid spots, the other two suggested spots are marked, and the block can be dragged. A spot inside a list, table or callout is not valid: the drop line snaps to just after it.', [
  D('desktop-placement', 'light', { essay: { voice: 'ghost', alts: true, caret: false }, over: placeBar() }),
  D('desktop-placement-drag', 'light', { essay: { voice: 'lift', caret: false }, over: placeBar() }),
  Ph('phone-placement', 'light', { dock: false, doc: { from: 'mid', voice: 'ghost' }, over: placeBar({ touch: true }) }),
  Ph('phone-placement-drag', 'light', { dock: false, doc: { from: 'mid', voice: 'lift' }, over: placeBar({ touch: true }) + touchRing('left:-6px;top:258px') }),
  Tb('tablet-placement', 'light', { doc: { voice: 'ghost' }, over: placeBar({ touch: true }) }),
]);

fig('split', 'Two or three things in one voice note', 'A split is proposed where a long pause meets a change of subject, never applied. Each part has its own target and spot and can be changed alone. Put them there files every part in one step, and one Undo takes them all back. “Join these two” undoes one split; Keep together undoes them all.', [
  D('desktop-split', 'light', { over: cardPop('split') }),
  D('desktop-split-3', 'light', { over: cardPop('split', { n: 3 }) }),
  Ph('phone-split', 'light', { doc: { from: 'mid' }, over: cardSheet('split') }),
  Tb('tablet-split', 'light', { over: cardDock('split') }),
]);

fig('filed', 'Filed, with undo', 'The paragraph is now ordinary text: no outline, no mark, nothing in the gutter. One toast reports your own action and offers Undo for 8 seconds. In it Delu gives one small hop, eyes glad: got it. Then it is still.', [
  D('desktop-filed', 'light', { essay: { voice: 'filed', caret: false }, top: { reader: '<b>Delu</b> · reading what you added' }, over: toast('filed', { style: sp }), st: { words: '330 words', reader: 'Delu is reading the new paragraph' } }),
  Ph('phone-filed', 'light', { doc: { from: 'mid', voice: 'filed' }, over: toast('filed', { touch: true, short: true }) }),
  Ph('phone-filed-dark', 'dark', { doc: { from: 'mid', voice: 'filed' }, over: toast('filed', { touch: true, short: true }) }),
  Tb('tablet-filed', 'light', { doc: { voice: 'filed' }, over: toast('filed', { touch: true }) }),
  board('toasts', 'light', 2, [['added to a note', toast('filed')], ['a new note, with the title you took', toast('created')], ['a split filing · one undo for both', toast('split')], ['inbox', toast('inbox')], ['deleted from the card', toast('deleted')], ['later, or the card was dismissed', toast('later')], ['take it back out, refused: edited since', toast('refused')], ['tooltip on the mic', tip('position:relative;display:inline-flex')],
    ['two devices filed the same voice note before syncing · a banner on that note', bannerTwice, 2]]),
]);

fig('unfiled', 'Unfiled', 'Every voice note is saved the moment its text exists, and waits here until it is placed. Its first line in serif, then when, how long and where it was turned into text, in mono. One that survived a crash says so. One waiting for the network has no text yet. The count in the sidebar is the only reminder: no badge, no nag.', [
  D('desktop-unfiled', 'light', { sb: { active: 'unfiled', unfiled: 4 }, top: { crumb: '<b>Unfiled</b>', reader: false }, body: unfiledPage(), st: { path: '.delu/voice', saved: '4 voice notes', reader: 'Delu does not read unfiled voice notes', words: 'kept until you file or delete them' } }),
  F('phone-unfiled', 'phone', dev('phone-unfiled', 'phone', 'light', mbar('Field Notes', `<span class="ib vn-mic">${ic('i-mic')}</span>`) + `<div class="vn-stage"><div class="lib" style="background:var(--paper)"><div class="vn-uh"><h3>Unfiled</h3><p>Voice notes you haven’t placed yet. Tap one to file it.</p></div>${UNFILED.map(u => urow(u, { touch: true, acts: false })).join('')}</div></div>`)),
  F('phone-unfiled-dark', 'phone', dev('phone-unfiled-dark', 'phone', 'dark', mbar('Field Notes', `<span class="ib vn-mic">${ic('i-mic')}</span>`) + `<div class="vn-stage"><div class="lib" style="background:var(--paper)"><div class="vn-uh"><h3>Unfiled</h3><p>Voice notes you haven’t placed yet. Tap one to file it.</p></div>${UNFILED.map(u => urow(u, { touch: true, acts: false })).join('')}</div></div>`)),
  Tb('tablet-unfiled', 'light', { top: { title: 'Unfiled', reader: false }, body: `<div class="doc" style="padding:0">${unfiledPage({ touch: true })}</div>`, st: { path: '.delu/voice', reader: 'Delu does not read unfiled voice notes', words: '4 unfiled' } }),
]);

fig('provenance', 'Spoken: the block menu', 'Nothing in the file or the gutter says a paragraph was spoken. The block’s own menu does: when and where it was turned into text, Show what I said, and Take it back out while the voice note is kept.', [
  D('desktop-provenance', 'light', { essay: { voice: 'hover', caret: false }, over: provMenu('left:44px;top:566px') + saidPop('left:320px;right:auto;top:566px') }),
  Ph('phone-provenance', 'light', { doc: { from: 'mid', voice: 'filed' }, over: scrim + `<div class="sheet is-safe" role="menu"><div class="grab"></div>${provMenu('', { where: 'on this phone', touch: true })}</div>` }),
]);

fig('read', 'Delu reads what you said', 'Filing triggers one read of the new paragraph, the same reader with the same cards, closed and silent. It never comments on how speech is worded. Here it noticed a self-correction that left two numbers standing and asks which one you mean.', [
  D('desktop-read', 'light', { essay: { voice: 'read', caret: false }, top: { reader: '<b>Delu</b> · read to ¶6 · 5 notes · 1 open point' }, st: { words: '330 words' } }),
  D('desktop-read-dark', 'dark', { essay: { voice: 'read', caret: false }, top: { reader: '<b>Delu</b> · read to ¶6 · 5 notes · 1 open point' }, st: { words: '330 words' } }),
  Ph('phone-read', 'light', { n: 5, doc: { from: 'mid', voice: 'read' }, over: readSheet }),
  Tb('tablet-read', 'light', { top: { reader: '5 notes · 1 open point' }, doc: { voice: 'read', card: readIcard }, st: { words: '330 words' } }),
]);

fig('errors', 'When it can’t listen', 'Said at the mic, in one sentence, with one way forward. No “Oops”, no red, no retry loop. “Didn’t hear anything” is the only one with Delu, and Delu is worried: the logo’s shut eyes over a soft wave (design/motion.md §5, “Worried”).', [
  board('errors', 'light', 3, Object.keys(ERR).map(k => [({ nomic: 'no microphone', denied: 'permission denied · macOS', deniedAndroid: 'permission denied · Android', deniedWeb: 'permission denied · web', inuse: 'mic in use', key: 'speech key failed', busy: 'service busy · one retry, at a stated time', nothing: 'silence', full: 'device full', pack: 'language pack downloading' })[k], errPop(k)])),
  D('desktop-error-denied', 'light', { top: { mic: 'blocked' }, over: errPop('denied') }),
  Ph('phone-error-denied', 'light', { mic: 'blocked', over: errSheet('deniedAndroid') }),
  Ph('phone-error-nothing', 'light', { over: errSheet('nothing') }),
]);

const setBody = (o = {}) => `<div class="vn-set">${setHead}<div>${setSpeech(o)}${setTalk(o)}</div><div>${setFiling()}${setKeep()}</div></div>`;
fig('settings', 'Settings, Voice', 'Each switch that sends something says what it sends, in the row. Recordings are off; turning them on saves an m4a beside the notes. Quick capture to Inbox is the one way to file without the card, and it is a choice made here.', [
  F('desktop-settings-voice', 'desktop', win('desktop-settings-voice', 'light', { nav: setNav(), top: { crumb: `Settings ${ic('i-chev-r')} <b>Voice</b>`, reader: false }, body: setBody(), st: { path: 'settings', saved: 'saved', reader: 'on-device speech · no network', words: 'voice' } })),
  F('phone-settings-voice', 'phone', dev('phone-settings-voice', 'phone', 'light', mbar('Settings', '') + `<div class="vn-stage"><div class="vn-set">${setHead}${setSpeech({ where: 'On this phone' })}${setTalk({ touch: true })}</div></div>`)),
  F('phone-settings-voice-filing', 'phone', dev('phone-settings-voice-filing', 'phone', 'light', mbar('Settings', '') + `<div class="vn-stage"><div class="vn-set" style="padding-top:12px">${setFiling()}${setKeep()}</div></div>`)),
  Tb('tablet-settings-voice', 'light', { top: { title: 'Settings › Voice', reader: false }, body: `<div class="doc" style="padding:0">${setBody({ where: 'On this tablet', touch: true })}</div>`, st: { path: 'settings', reader: 'on-device speech · no network', words: 'voice' } }),
]);

const floatPanel = (saved) => saved
  ? `<div class="vn-float" style="right:24px;top:24px"><div class="vn-h" style="padding-bottom:12px">${pad('gotit', 28)}<b>Saved to Unfiled</b><button class="btn" style="height:26px;margin-left:auto">Open Delu</button></div></div>`
  : `<div class="vn-float" style="right:24px;top:24px"><div class="vn-h">${pad('listen', 28)}<b>Listening</b><span class="t">0:12</span><span class="m">on this mac</span></div><div class="vn-b"><div class="vn-row2">${meter(0.5)}</div><p class="vn-live">${LIVE.short}</p><div class="vn-acts"><button class="btn btn--primary">${ic('i-stop')} Stop ${kbd('⌃⌥Space')}</button><span class="sp"></span><button class="btn btn--ghost">Cancel ${kbd('esc')}</button></div></div></div>`;
const otherApps = `<div class="vn-otherapp" style="left:24px;top:24px;width:520px;height:300px"><div class="bar"><span class="wc"><i></i><i></i><i></i></span>another app</div><div class="ln" style="width:60%"></div><div class="ln" style="width:78%"></div><div class="ln" style="width:44%"></div><div class="ln" style="width:70%"></div></div>`;
fig('outside', 'Outside the app (v1.1)', 'Android: the ongoing notification while listening with the screen off, the Quick Settings tile at rest and listening, and a one-button widget that carries the Unfiled count. Over the lock screen the capture screen shows the mic, the time and the live words, and nothing from the library. macOS: the global hotkey opens a small panel over other apps; it saves to Unfiled and gets out of the way.', [
  F('phone-outside-app', 'phone', dev('phone-outside-app', 'phone', 'light', `<div class="vn-os"><div class="lab">quick settings</div><div class="vn-tiles"><div class="vn-tile">${ic('i-mic')}<span>Speak to Delu<small>tap to start</small></span></div><div class="vn-tile is-on">${ic('i-stop')}<span>Listening<small>1:12 · tap to stop</small></span></div></div>
    <div class="lab">notification</div><div class="vn-notif"><svg width="28" height="28" aria-hidden="true"><use href="#i-logo-s"/></svg><span><b>Delu is listening · 1:12</b><br><small>On this phone. Nothing is recorded.</small></span><div class="na"><span>Stop</span></div></div>
    <div class="lab">home screen widget</div><div class="vn-widget"><span style="display:flex;align-items:center;gap:8px;font-weight:650"><svg width="20" height="20" aria-hidden="true"><use href="#i-logo-s"/></svg>Delu</span><span class="big">${ic('i-mic')}</span><span style="font:400 11.5px var(--font-mono);color:var(--ink-3)">unfiled · 3</span></div></div>`)),
  F('phone-lock-capture', 'phone', dev('phone-lock-capture', 'phone', 'light', `<div class="vn-lockscr">${ic('i-lock')}<div class="clock" style="margin-top:14px">9:41</div><div style="margin-top:44px">${pad('listen', 56)}</div><div style="margin-top:14px;font-weight:650;font-size:17px">Listening <span class="mono" style="font-weight:500;font-size:14px;color:var(--ink-2)">0:12</span></div><div style="margin-top:10px">${meter(0.5)}</div>
    <p class="vn-live">${LIVE.short}</p><div class="vn-big" style="align-self:stretch;margin-top:26px"><span></span><span class="mid"><span class="stop">${ic('i-stop')}</span>Stop</span><span></span></div><div class="vn-cap">locked · saved to unfiled · your notes stay hidden until you unlock</div></div>`)),
  board('global-panel', 'light', 2, [['macOS · ⌃⌥Space from any app', `<div class="vn-desktop" style="height:356px">${otherApps}${floatPanel(false)}</div>`], ['after Stop · then it leaves by itself', `<div class="vn-desktop" style="height:356px">${otherApps}${floatPanel(true)}</div>`]]),
]);


// ================= the live prototype: one phone and one window that run the whole flow =================
const unfiledPhone = mbar('Field Notes', `<span class="ib vn-mic" data-go="listening">${ic('i-mic')}</span>`) + `<div class="vn-stage"><div class="lib" style="background:var(--paper)"><div class="vn-uh"><h3>Unfiled</h3><p>Voice notes you haven’t placed yet. Tap one to file it.</p></div>${UNFILED.map(u => urow(u, { touch: true, acts: false }).replace('class="vn-u"', 'class="vn-u" data-go="sure"')).join('')}</div></div>`;
const mid = { from: 'mid' };
const PLAY = {
  phone: {
    rest: phoneInner({ doc: mid }),
    listening: phoneInner({ mic: 'live', doc: mid, over: listenSheet('live', { t: '0:00' }) }),
    paused: phoneInner({ mic: 'live', doc: mid, over: listenSheet('paused') }),
    finishing: phoneInner({ mic: 'live', doc: mid, over: listenSheet('finishing') }),
    'card-sure': phoneInner({ doc: mid, over: cardSheet('sure') }),
    'card-likely': phoneInner({ doc: mid, over: cardSheet('likely') }),
    'card-unsure': phoneInner({ doc: mid, over: cardSheet('unsure') }),
    'card-new': phoneInner({ doc: mid, over: cardSheet('new') }),
    'card-new-taken': phoneInner({ doc: mid, over: cardSheet('new', { title: 'taken' }) }),
    'card-split': phoneInner({ doc: mid, over: cardSheet('split') }),
    picker: phoneInner({ doc: mid, over: `<div class="sheet vn-sheet" style="top:10px" role="dialog" aria-label="Choose a note" data-surface><div class="grab"></div><div class="vn-pick">${pickerBody()}</div></div>` }),
    placing: phoneInner({ dock: false, doc: { from: 'mid', voice: 'ghost' }, over: placeBar({ touch: true }) }),
    filed: phoneInner({ doc: { from: 'mid', voice: 'tucked' }, over: toast('filed', { touch: true, short: true }) }),
    'filed-new': phoneInner({ doc: mid, over: toast('created', { touch: true, short: true }) }),
    'filed-split': phoneInner({ doc: { from: 'mid', voice: 'tucked' }, over: toast('split').replace('class="toast"', 'class="toast" data-toast').replace(' ' + kbd('⌘Z'), '') }),
    later: phoneInner({ doc: mid, over: toast('later') }),
    read: phoneInner({ n: 5, doc: { from: 'mid', voice: 'read' }, over: readSheet.replace('class="sheet is-safe k-question"', 'class="sheet is-safe k-question" data-surface') }),
    unfiled: unfiledPhone,
  },
  desk: {
    rest: winInner({}),
    listening: winInner({ top: { mic: 'live', t: '0:00' }, over: listenPop('live', { t: '0:00' }) }),
    paused: winInner({ top: { mic: 'live' }, over: listenPop('paused') }),
    finishing: winInner({ top: { mic: 'live', t: '0:58' }, over: listenPop('finishing') }),
    'card-sure': winInner({ over: cardPop('sure') }),
    'card-likely': winInner({ over: cardPop('likely') }),
    'card-unsure': winInner({ over: cardPop('unsure') }),
    'card-new': winInner({ over: cardPop('new') }),
    'card-new-taken': winInner({ over: cardPop('new', { title: 'taken' }) }),
    'card-split': winInner({ over: cardPop('split') }),
    picker: winInner({ over: cardPop('sure').replace(' data-surface', '') + pickerPop({ style: 'top:124px;right:14px' }).replace('class="vn-pick"', 'class="vn-pick" data-surface') }),
    placing: winInner({ essay: { voice: 'ghost', alts: true, caret: false }, over: placeBar() }),
    filed: winInner({ essay: { voice: 'tucked', caret: false }, top: { reader: '<b>Delu</b> · reading what you added' }, over: toast('filed', { style: sp }), st: { words: '330 words', reader: 'Delu is reading the new paragraph' } }),
    'filed-new': winInner({ over: toast('created', { style: sp }) }),
    'filed-split': winInner({ essay: { voice: 'tucked', caret: false }, over: toast('split', { style: sp }).replace('class="toast"', 'class="toast" data-toast') }),
    later: winInner({ over: toast('later', { style: sp }) }),
    read: winInner({ essay: { voice: 'read', caret: false }, top: { reader: '<b>Delu</b> · read to ¶6 · 5 notes · 1 open point' }, st: { words: '330 words' } }),
    unfiled: winInner({ sb: { active: 'unfiled', unfiled: 4 }, top: { crumb: '<b>Unfiled</b>', reader: false }, body: unfiledPage(), st: { path: '.delu/voice', saved: '4 voice notes', reader: 'Delu does not read unfiled voice notes', words: 'kept until you file or delete them' } }),
  },
};
// The steps repeat the same sidebar and the same paragraphs. Each repeated part is stored once ("sl-N") and put back when a step is shown,
// which keeps this file under the 1 MB limit of cargo xtask guard size. A part is a whole element, so every template still parses by itself.
const balanced = s => ['div', 'p', 'span', 'nav', 'ul', 'li', 'aside', 'section', 'header', 'button'].every(t => (s.match(new RegExp('<' + t + '[ >]', 'g')) || []).length === (s.match(new RegExp('</' + t + '>', 'g')) || []).length);
const playAll = Object.values(PLAY).flatMap(st => Object.values(st));
const SHARED = [...new Set([sidebar(), ...playAll.flatMap(h => h.split(/\n\s*/))])]
  .filter(s => s.length >= 300 && balanced(s) && playAll.filter(h => h.includes(s)).length >= 3)
  .sort((a, b) => b.length - a.length);
const slotted = h => SHARED.reduce((acc, s, i) => acc.split(s).join(`<!--s:${i}-->`), h);
const playTemplates = SHARED.map((s, i) => `<template id="sl-${i}">${s}</template>`).join('\n') + '\n' +
  Object.entries(PLAY).map(([d, st]) => Object.entries(st).map(([k, h]) => `<template id="tp-${d}-${k}">${slotted(h)}</template>`).join('\n')).join('\n');
const playFig = `
<figure class="shot playfig play" id="fig-play">
  <figcaption><h2>Try it</h2><p>A working sketch of the whole flow on the phone and in the window. Press Speak, let it hear a few words, press Stop, then file what you said. Pick how sure the suggestion is, and reduce motion to see that nothing depends on it.<span class="alt"><b>It is a sketch:</b> the words are canned, nothing uses your microphone, and both screens show the same step.</span></p></figcaption>
  <div class="playbar"><span class="lbl">The suggestion is</span><div class="seg" role="tablist"><div data-pb="sure" class="is-on">Sure</div><div data-pb="likely">Likely</div><div data-pb="unsure">Unsure</div><div data-pb="new">New topic</div><div data-pb="split">Two things</div></div>
    <button class="btn" data-go="listening">${ic('i-mic')} Speak</button><button class="btn" data-go="unfiled">Unfiled</button><button class="btn btn--ghost" data-go="rest">Start over</button>
    <label><input type="checkbox" id="play-still"> Reduce motion</label></div>
  <div class="stage"><div class="trio"><div class="fwrap"><div class="framecap">phone · live</div>${dev('play-phone', 'phone', 'light', PLAY.phone.rest)}</div><div class="fwrap" style="zoom:.72"><div class="framecap" style="font-size:15px">desktop · live, at 72 %</div><div class="win" id="play-desk" data-theme="light">${PLAY.desk.rest}</div></div></div></div>
  <p class="playnote" id="playnote">Press Speak. Nothing is heard before that.</p>
  ${playTemplates}
</figure>`;
const playScript = `
(function(){
  var fig=document.querySelector('.playfig');if(!fig||document.body.classList.contains('shot-mode'))return;
  var hosts={phone:document.querySelector('#play-phone .app'),desk:document.getElementById('play-desk')};
  var band='sure',state='rest',tick=null,later=null,n=0,taken=false;
  var WORDS=${JSON.stringify(T.a.split(' '))},FIRST=${JSON.stringify(FIRST)};
  var LV=[0.3,0.6,0.5,0.8,0.4,0.7,0.25,0.6,0.9,0.5,0.35,0.7];
  var NOTES={rest:'Press Speak. Nothing is heard before that.',listening:'M1, M2: the surface drops from the mic (--dur-short). Delu perks up once and holds. The strokes follow the voice; words appear as they are heard.',paused:'Paused keeps every word.',finishing:'M3: the last words settle. No spinner.',card:'M4: the card arrives once (--dur-medium, --shift-m). Nothing is filed until you press.',picker:'Somewhere else: suggestions, search, New note, Inbox.',placing:'The ghost block is an overlay. The file has not changed.',filed:'M5: the paragraph is ordinary text at once; the toast pops in and Delu hops once (--hop, --spring-hop).',later:'Saved to Unfiled. Open it from the sidebar or the library.',read:'Delu read the new paragraph by itself, the same reader with the same cards.',unfiled:'Everything you said and have not placed yet.'};
  var note=document.getElementById('playnote');
  function all(s){return [].slice.call(fig.querySelectorAll(s));}
  function halt(){clearInterval(tick);clearTimeout(later);tick=later=null;}
  var SAME={listening:1,paused:1,finishing:1};
  function show(name,quiet){halt();var prev=state,hadSheet=!!hosts.phone.querySelector('.sheet[data-surface]'),cont=SAME[prev]&&SAME[name];state=name;
    for(var d in hosts){var t=document.getElementById('tp-'+d+'-'+name);if(t)hosts[d].innerHTML=t.innerHTML.replace(/<!--s:([0-9]+)-->/g,function(m,k){return document.getElementById('sl-'+k).innerHTML;});}
    if(!quiet&&!cont){
      // a popover drops from the mic; a card rises into place; a sheet rises from the bottom edge, or swaps its content if it is already up
      all('.trio [data-surface]').forEach(function(e){var sheet=e.classList.contains('sheet');
        e.classList.add(sheet?(hadSheet?'a-swap':'a-sheet'):(name==='listening'||name==='picker'?'a-drop':'a-rise'));});
      all('.trio [data-toast]').forEach(function(e){e.classList.add(e.style.transform?'a-toast-c':'a-toast');});
      if(name==='listening')all('.trio [data-pad="listen"]').forEach(function(e){e.classList.add('a-perk');});}
    if(name==='filed-new'&&!taken)all('[data-toast] .tx i').forEach(function(e){e.textContent=e.closest('.dev')?'I think minimum lot…':FIRST;});
    note.textContent=NOTES[name.split('-')[0]]||'';}
  function clock(s){return Math.floor(s/60)+':'+('0'+s%60).slice(-2);}
  function listen(){show('listening');n=0;paint();tick=setInterval(function(){n++;paint();},200);}
  function paint(){var k=Math.min(WORDS.length,n+1),talking=k<WORDS.length,still=fig.classList.contains('is-still');
    all('[data-live]>span').forEach(function(e){e.innerHTML=WORDS.slice(0,k-1).join(' ')+(talking?' <span class="part">'+WORDS[k-1]+'</span>':' '+WORDS[k-1]);});
    all('[data-time],.trio .vn-mic .t').forEach(function(e){e.textContent=clock(Math.floor(n/5));});
    if(!still)all('[data-meter]').forEach(function(m){var i=m.children,on=talking?Math.round(LV[n%LV.length]*i.length):0;for(var j=0;j<i.length;j++)i[j].className=j<on?'on':'';});}
  function seg(){all('[data-pb]').forEach(function(e){e.className=e.getAttribute('data-pb')===band?'is-on':'';});}
  function go(to){
    if(to==='listening'){taken=false;return listen();}
    if(to==='stop'){show('finishing');later=setTimeout(function(){show('card-'+band);},900);return;}
    if(to==='filed')return show(band==='new'?'filed-new':band==='split'?'filed-split':'filed');
    if(to==='undo'||to==='later')return show('later');
    if(to==='sure')return show('card-'+band+(band==='new'&&taken?'-taken':''));
    show(to);}
  function act(a,t){var root=t.closest('[data-surface]');
    if(a==='use'){taken=true;return show('card-new-taken',true);}
    if(a==='unuse'){taken=false;return show('card-new',true);}
    if(a==='opt'||a==='pick'){[].slice.call(root.querySelectorAll('.vn-opt,.vn-target')).forEach(function(e){e.classList.remove('is-sel');});t.classList.add('is-sel');
      var b=root.querySelector('.btn--primary');if(b)b.disabled=false;}}
  fig.addEventListener('click',function(e){
    var t=e.target.closest('[data-pb],[data-act],[data-go],.vn-pr');if(!t)return;
    if(t.hasAttribute('data-pb')){band=t.getAttribute('data-pb');taken=false;seg();if(state.indexOf('card-')===0)show('card-'+band);return;}
    if(t.hasAttribute('data-act'))return act(t.getAttribute('data-act'),t);
    if(t.classList.contains('vn-pr'))return go('sure');
    go(t.getAttribute('data-go'));});
  document.getElementById('play-still').addEventListener('change',function(e){fig.classList.toggle('is-still',e.target.checked);});
  if(window.matchMedia&&window.matchMedia('(prefers-reduced-motion: reduce)').matches){fig.classList.add('is-still');document.getElementById('play-still').checked=true;}
  // ?play=step,step opens the sketch alone at a step: a state (listening, stop, sure, filed, read, unfiled…), band:new, or act:use
  var steps=(new URLSearchParams(location.search).get('play')||'').split(',').filter(Boolean);
  if(steps.length){document.body.classList.add('play-solo');steps.forEach(function(s){var p=s.split(':');
    if(p[0]==='band'){band=p[1];seg();}else if(p[0]==='act'){var t=fig.querySelector('.trio [data-act="'+p[1]+'"]');if(t)act(p[1],t);}else go(p[0]);});}
})();
`;

// ================= the page =================
const CAST = [['dream', 'At rest', 'the logo in one colour: eyes shut, a small round mouth'], ['listen', 'Listening', 'perked up: eyes wide, corner standing, mouth shut small'], ['hear', 'Quiet', 'still listening, nothing to hear: the mouth lets go'], ['look', 'Finishing, and the card', 'eyes down on your words, lips together'], ['hmm', 'Unsure', 'sheepish: eyes down and away, mouth pursed aside'], ['gotit', 'Got it', 'glad eyes, an open “o”, and one hop'], ['worry', 'Worried', 'it could not hear or file: the logo’s shut eyes over a soft wave']];
const figHtml = f => `
<figure class="shot" id="fig-${f.id}">
  <figcaption><h2>${f.title}</h2><p>${f.desc}${f.alt ? `<span class="alt">${f.alt}</span>` : ''}</p></figcaption>
  <div class="stage"><div class="trio">${f.items.join('\n')}</div></div>
</figure>`;
const page = () => `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Delu Pad — voice capture mockup</title>
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Bricolage+Grotesque:opsz,wght@12..96,400..800&family=Newsreader:ital,opsz,wght@0,6..72,300..600;1,6..72,300..600&family=Geist+Mono:wght@400;500&display=swap" rel="stylesheet">
<style>
/* Companion to mockup.html and mockup-mobile.html: voice capture (docs/spec/specs/voice-capture.md §16).
 * Tokens, atoms, desktop and device classes are copied from mockup-mobile.html unchanged; everything after "voice capture" is new.
 * Rules: DESIGN.md §11b and design/motion.md. Generated by design/mockup-voice.build.mjs. */
${baseCss}
${css}
${cssMore}
${cssTouch}
</style>
</head>
<body>
<svg width="0" height="0" style="position:absolute" aria-hidden="true"><defs>${baseSymbols}${icons}
</defs></svg>
<main class="board">
  <header class="board-head">
    <div>
      <h1 class="wordmark"><mark>delu</mark> pad</h1>
      <p class="lede">Voice capture. Say a thought from anywhere; it lands in the right note as you said it. Delu suggests where, and for a new note a title made of your words. You press the button that files it, every time.</p>
      <div class="board-tools"><button class="btn" id="flip">Flip every frame to dark</button><span style="color:var(--ink-3);font-size:13px">Design mockup, December 2026. ${frames.length} frames, spec §16.</span></div>
    </div>
    <ul class="voices" aria-label="Who is speaking">
      <li><span class="v-serif">Serif is you.</span><span>What you said, live and in the note, word for word. A title once it is in the field.</span></li>
      <li><span class="v-sans">Sans is the app.</span><span>Chrome, note titles, and the title Delu suggests until you take it.</span></li>
      <li><span class="v-mono">Mono is the file.</span><span>Where your voice was turned into text, how long it ran, paths and counts.</span></li>
    </ul>
  </header>
  <div class="cast" aria-label="Delu, in every voice state">${CAST.map(([s, t, d]) => `<div>${pad(s, 44)}<span><b>${t}</b>${d}</span></div>`).join('')}
    <div style="grid-template-columns:minmax(0,420px)"><span>Delu listens. Its face shows in the listening header, the card header and the filed toast. Every pose is one of the poses of design/motion.md §5, held: there is no new drawing. It moves twice in a voice note: it perks up when listening starts, and it hops when you file. At the Reduced level the poses change with no movement.</span></div></div>
  <div class="sizes">
    <div><b>Desktop</b><code>1440 × 1100, wide class</code><br>Popover under the top-bar mic, over the margin column.</div>
    <div><b>Phone</b><code>390 × 844, compact</code><br>Mic in the dock and the library header. Bottom sheets.</div>
    <div><b>Tablet portrait</b><code>820 × 1180, medium</code><br>Popover for listening, a 620 card docked at the bottom.</div>
    <div><b>Boards</b><code>1192 wide</code><br>Every state of one part, side by side.</div>
  </div>
${playFig}
${figs.map(figHtml).join('\n')}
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
${playScript}
</script>
</body>
</html>
`;
fs.writeFileSync(REPO + '/design/mockup-voice.html', page());
console.log(frames.length + ' frames: ' + frames.map(f => f.id).join(' '));

// ================= render the frames to PNG (design/voice/<frame id>.png) =================
{
  const arg = process.argv.find(a => a === '--shots' || a.startsWith('--shots='));
  if (arg) {
    const only = arg.includes('=') ? arg.split('=')[1].split(',') : null;
    const findChrome = () => {
      if (process.env.CHROME_HEADLESS_SHELL) return process.env.CHROME_HEADLESS_SHELL;
      const base = path.join(os.homedir(), '.cache/puppeteer/chrome-headless-shell');
      if (fs.existsSync(base)) for (const v of fs.readdirSync(base).sort().reverse()) for (const d of fs.readdirSync(path.join(base, v))) { const p = path.join(base, v, d, 'chrome-headless-shell'); if (fs.existsSync(p)) return p; }
      return 'chrome-headless-shell';
    };
    // window = frame + bezel + 48; desktop and phone at 2x, tablet at 1.5x. Boards are shot tall and trimmed to their own height.
    const SIZE = { desktop: [1488, 1148, 2], phone: [458, 912, 2], tablet: [896, 1256, 1.5], crop: [1240, 3400, 1.5] };
    const chrome = findChrome(), out = REPO + '/design/voice';
    fs.mkdirSync(out, { recursive: true });
    let magick = true;
    for (const f of frames) {
      if (only && !only.includes(f.id)) continue;
      const [w, h, k] = SIZE[f.kind], png = `${out}/${f.id}.png`;
      execFileSync(chrome, ['--headless', '--hide-scrollbars', `--force-device-scale-factor=${k}`, `--window-size=${w},${h}`, '--virtual-time-budget=6000', `--screenshot=${png}`, `file://${REPO}/design/mockup-voice.html?shot=${f.id}`], { stdio: 'ignore' });
      if (magick) try {
        if (f.kind === 'crop') { const bg = execFileSync('magick', [png, '-format', '%[pixel:p{0,0}]', 'info:']).toString().trim();
          execFileSync('magick', [png, '-trim', '+repage', '-bordercolor', bg, '-border', String(24 * k), png], { stdio: 'ignore' }); }
        // 256-colour palette, to keep the folder small
        execFileSync('magick', [png, '+dither', '-colors', '256', '-define', 'png:compression-level=9', 'PNG8:' + png], { stdio: 'ignore' });
      } catch { magick = false; console.warn('magick not found: PNGs left as full colour, boards untrimmed'); }
      console.log('shot: ' + f.id);
    }
  }
}
