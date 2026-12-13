// Builds design/mockup-navigation.html: back and forward, and leaving full-page views (docs/spec/specs/navigation.md §11).
// Run: node design/mockup-navigation.build.mjs
// Add --shots to also render every frame to design/navigation/<frame id>.png (needs chrome-headless-shell; set
// CHROME_HEADLESS_SHELL to its path if it is not on PATH; a Puppeteer cache is found by itself), or --shots=id,id for some.
// It copies the <style> and icon <defs> of mockup-ideas.html (which carry those of mockup.html and mockup-mobile.html), and lifts
// whole frames from the three mockups, so the screens around the new controls cannot drift. Rules: DESIGN.md §10b, design/motion.md §4 (Navigation).
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';
const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = f => fs.readFileSync(REPO + '/design/' + f, 'utf8');
const MOCK = read('mockup.html'), MOBILE = read('mockup-mobile.html'), IDEAS = read('mockup-ideas.html');
// the other mockups carry a short copy of the pair and the exit row for their settings frames; this file is the full one, so that copy is dropped here
const baseCss = IDEAS.slice(IDEAS.indexOf('<style>') + 7, IDEAS.indexOf('</style>')).replace(/^\s*\/\* Companion to mockup\.html[\s\S]*?\*\/\s*/, '').replace(/\/\* -{10} navigation:[\s\S]*?end navigation -{10} \*\/\n?/, '');
const baseSymbols = IDEAS.slice(IDEAS.indexOf('<defs>') + 6, IDEAS.indexOf('</defs>')).replace(/<symbol id="n-(back|fwd)"[\s\S]*?<\/symbol>\n?/g, '');

// ---------- helpers ----------
const ic = (id, cls = '') => `<svg class="i ${cls}" aria-hidden="true"><use href="#${id}"/></svg>`;
const kbd = k => `<span class="kbd">${k}</span>`;
const kg = (k, cls = '') => `<span class="kg k-${k} ${cls}"><svg class="i" aria-hidden="true"><use href="#k-${k}"/></svg></span>`;
const frames = [];   // every renderable frame: { id, kind }
const figs = [];     // figures on the board: { id, title, desc, alt, items: [html] }
const fwrap = (id, html, note = '') => `<div class="fwrap" data-frame="${id}"><div class="framecap">${id}${note ? ' · ' + note : ''}</div>${html}</div>`;
const fig = (id, title, desc, items, alt) => figs.push({ id, title, desc, alt, items });
const F = (id, kind, html, note) => { frames.push({ id, kind }); return fwrap(id, html, note); };
// lifting: one balanced <div> out of another mockup, found by a needle inside its opening tag
const at = (src, needle, from = 0) => { const i = src.indexOf(needle, from); if (i < 0) throw new Error('not found: ' + needle); return i; };
const block = (src, start) => { let d = 0; const re = /<div\b|<\/div>/g; re.lastIndex = start; for (let m; (m = re.exec(src));) { d += m[0] === '</div>' ? -1 : 1; if (d === 0) return src.slice(start, m.index + 6); } throw new Error('unbalanced'); };
const lift = (src, id) => block(src, src.lastIndexOf('<div', at(src, `id="${id}"`)));
const swap = (s, a, b) => { if (!s.includes(a)) throw new Error('swap: not found: ' + a.slice(0, 80)); return s.replace(a, () => b); };
const retag = (html, id, theme) => { const e = html.indexOf('>'); return html.slice(0, e).replace(/ id="[^"]*"/, '').replace(/ data-theme="[^"]*"/, '') + ` id="${id}" data-theme="${theme}"` + html.slice(e); };

// ---------- icons. Back and Forward are Lucide arrow-left/right (ISC, pinned lucide-static 0.544.0, drawn at 0.83 scale;
// apps/delu-pad/assets/icons/arrow-left.svg, arrow-right.svg); the bin is Lucide trash-2 (icons/bin.svg) and restore is
// Lucide rotate-ccw (icons/restore.svg), same pin and scale. NAV_GLYPH=chevron draws the pair as chevrons instead: the option
// the design turned down, kept so the two can be compared (DESIGN.md §10b, "A chevron has a name"). ----------
const icons = `
<symbol id="n-back" viewBox="0 0 24 24"><g transform="translate(12 12) scale(0.83) translate(-12 -12)"><path d="m12 19-7-7 7-7"/><path d="M19 12H5"/></g></symbol>
<symbol id="n-fwd" viewBox="0 0 24 24"><g transform="translate(12 12) scale(0.83) translate(-12 -12)"><path d="M5 12h14"/><path d="m12 5 7 7-7 7"/></g></symbol>
<symbol id="n-chev-l" viewBox="0 0 24 24"><g transform="translate(12 12) scale(0.83) translate(-12 -12)"><path d="m15 18-6-6 6-6"/></g></symbol>
<symbol id="n-chev-r" viewBox="0 0 24 24"><g transform="translate(12 12) scale(0.83) translate(-12 -12)"><path d="m9 18 6-6-6-6"/></g></symbol>
<symbol id="i-trash" viewBox="0 0 24 24"><g transform="translate(12 12) scale(0.83) translate(-12 -12)"><path d="M10 11v6"/><path d="M14 11v6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M3 6h18"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></g></symbol>
<symbol id="i-restore" viewBox="0 0 24 24"><g transform="translate(12 12) scale(0.83) translate(-12 -12)"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></g></symbol>`;
const GLYPH = process.env.NAV_GLYPH === 'chevron' ? ['n-chev-l', 'n-chev-r'] : ['n-back', 'n-fwd'];

// ---------- CSS added on top of the copied mockup CSS ----------
const css = `
/* ================= navigation (docs/spec/specs/navigation.md §11, DESIGN.md §10b) ================= */
/* No new colours and no new components: an icon button, a row, a key cap, a menu, a tooltip, a toast. */
:root,[data-theme="light"],[data-theme="dark"]{
  /* motion tokens of design/motion.md §2 that the base sheet does not carry yet */
  --dur-exit:120ms; --dur-medium:240ms; --nudge:1px; --shift-s:4px; --shift-l:16px;
}
.fwrap .win,.fwrap .nvb{margin:0}
.alt{display:block;margin-top:6px;color:var(--ink-3);font-size:13.5px}
.alt b{font-weight:650;color:var(--ink-2)}

/* --- Back and Forward: two ghost icon buttons, always there, greyed when there is nowhere to go --- */
.nv{display:flex;align-items:center;gap:2px;flex:none;position:relative;margin-right:2px}
.nv-b{position:relative;width:28px;height:28px;padding:0;border:0;border-radius:var(--r-sm);background:transparent;color:var(--ink-2);display:grid;place-items:center;flex:none;transition:background-color var(--dur-micro) var(--ease-out),color var(--dur-micro) var(--ease-out),transform var(--dur-micro) var(--ease-out)}
.nv-b>svg.i{width:18px;height:18px}
.nv-b:hover,.nv-b.is-hover,.nv-b.is-open{background:var(--paper-3);color:var(--ink)}
.nv-b:active,.nv-b.is-press{background:var(--paper-3);color:var(--ink);transform:translateY(var(--nudge))}
.nv-b.is-focus,.nv-b:focus-visible{outline:2px solid var(--focus);outline-offset:2px}
.nv-b[disabled],.nv-b[disabled]:hover,.nv-b[disabled]:active{color:var(--ink-4);background:transparent;transform:none;cursor:default}
.tb.nv-tb{padding-left:16px}
.nv-tb .crumb{min-width:0;white-space:nowrap;margin-right:6px}
.nv-tb .crumb b{min-width:0;overflow:hidden;text-overflow:ellipsis}
.nv-tb .tb-right{flex:none}
.nv-tb .reader-state{white-space:nowrap}
/* touch: the same two, as 48 px targets beside the sidebar button */
.ib.nv-ib{border:0;background:transparent;padding:0;position:relative}
.ib.nv-ib[disabled]{color:var(--ink-4)}
.ib.nv-ib.is-open,.ib.nv-ib.is-press{background:var(--paper-3);background-clip:content-box;padding:2px;color:var(--ink)}
.ib.nv-ib.is-press{transform:translateY(var(--nudge))}
.mbar .ttl{padding-right:8px}
.dev .tb .crumb{margin-right:6px}
/* pointer at medium width: 44 px targets in the 56 px bar */
.nv--44 .nv-b{width:44px;height:44px;border-radius:var(--r-md)}
.nv--44 .nv-b>svg.i{width:20px;height:20px}

/* --- tooltip: names where the step goes, and the key --- */
.nv-tip{position:absolute;top:calc(100% + 6px);left:0;z-index:calc(var(--z-pop) + 1);display:none;align-items:center;gap:8px;max-width:380px;background:var(--ink);color:var(--paper);font-size:12px;font-weight:500;line-height:1.4;padding:5px 6px 5px 9px;border-radius:var(--r-sm);white-space:nowrap;text-align:left;pointer-events:none}
.nv-tip .tx{overflow:hidden;text-overflow:ellipsis;min-width:0}
.nv-tip b{font-weight:650}
.nv-tip .kbd{background:transparent;border-color:var(--ink-3);color:var(--paper-3);flex:none}
.has-tip>.nv-tip{display:flex}

/* --- the history list: right-click, or press and hold --- */
.nv-menu{position:absolute;top:calc(100% + 8px);left:0;z-index:calc(var(--z-pop) + 2);width:320px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-md);box-shadow:var(--shadow-pop);padding:6px;font-size:13.5px;font-weight:400;color:var(--ink);text-align:left;cursor:default}
.nv-menu.is-fwd{left:30px}
.nv-menu .mh{padding:6px 8px 4px;font-size:12px;font-weight:600;color:var(--ink-3)}
.nv-menu .mr{display:grid;grid-template-columns:16px minmax(0,1fr) auto;gap:10px;align-items:center;height:32px;padding:0 8px;border-radius:var(--r-sm)}
.nv-menu .mr>svg.i{color:var(--ink-3)}
.nv-menu .mr .t{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.nv-menu .mr .f{color:var(--ink-3);font-size:12.5px;white-space:nowrap}
.nv-menu .mr.is-sel,.nv-menu .mr:hover{background:var(--paper-3)}
.dev .nv-menu{width:372px;font-size:15px;top:calc(100% - 2px)}
.dev .nv-menu.is-fwd{left:48px}
.dev .nv-menu .mh{font-size:12.5px;padding:8px 10px 4px}
.dev .nv-menu .mr{height:44px;grid-template-columns:18px minmax(0,1fr) auto;gap:12px;padding:0 10px}
.dev .nv-menu .mr>svg.i{width:18px;height:18px}
.dev .nv-menu .mr .f{font-size:13.5px}

/* --- the settings exit: the first row of the column that replaced the library --- */
.nv-exit{display:flex;align-items:center;gap:6px;height:28px;padding:0 6px 0 4px;border-radius:var(--r-sm);color:var(--ink);font-weight:600;white-space:nowrap;position:relative;cursor:default;transition:background-color var(--dur-micro) var(--ease-out)}
.nv-exit>svg.i{color:var(--ink-3);flex:none}
.nv-exit .t{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis}
.nv-exit .kbd{flex:none}
.nv-exit:hover,.nv-exit.is-hover{background:color-mix(in oklch,var(--paper-3) 60%,transparent)}
.nv-exit.is-press{background:var(--paper-3);transform:translateY(var(--nudge))}
.nv-exit.is-focus,.nv-exit:focus-visible{outline:2px solid var(--focus);outline-offset:2px}
.nv-exit .nv-tip{top:calc(100% + 6px);left:4px}
.set-nav .sb-label.nv-lab{padding:14px 8px 6px}
.dev .nv-exit{height:44px;margin-top:8px;font-size:14.5px;gap:8px;padding:0 10px 0 6px;border-radius:var(--r-md)}
.dev .nv-exit>svg.i{width:18px;height:18px}
.dev .set-nav .sb-label.nv-lab{padding:14px 10px 6px}
.dev .drawer.set-nav{background:var(--paper-2);display:flex;flex-direction:column;padding:0 8px}

/* --- the phone: one chevron, named after where it goes --- */

/* --- windows at other widths --- */
.win.nv-nosb{grid-template-columns:minmax(0,1fr)}
.win.nv-nosb .tb.nv-tb{padding-left:16px}
.win.nv-nosb .tb .wc{margin-right:6px}
.win.nv-nosb .doc{padding-left:158px}
.nv-tog{width:28px;height:28px;display:grid;place-items:center;color:var(--ink-3);border-radius:var(--r-sm);flex:none}
.win.nv-exp{width:1180px;height:820px;grid-template-columns:280px minmax(0,1fr)}
.win.nv-exp .doc{--c-gap:28px;--c-margin:40px;padding-left:44px}
.win.nv-exp .gl,.win.nv-med .gl{position:absolute;top:6px;left:0;right:auto;display:grid;gap:6px}
.win.nv-med{width:820px;height:820px;display:flex;flex-direction:column}
.win.nv-med .tb{height:56px;flex:none;padding:0 12px 0 16px;gap:6px}
.win.nv-med .tb .wc{margin-right:10px}
.win.nv-med .nv-tog{width:44px;height:44px;border-radius:var(--r-md)}
.win.nv-med .doc{flex:1;min-height:0;--c-handle:56px;--c-text:620px;--c-gap:28px;--c-margin:40px;padding:26px 0 0 38px}
.win.nv-med .st{height:28px;flex:none}

/* --- Trash: a list page that keeps the library sidebar --- */
.nv-page{padding:26px 40px 0;overflow:hidden;min-height:0}
.nv-page h3{font-size:28px;font-weight:750;letter-spacing:-0.025em;line-height:1.1}
.nv-page .intro{color:var(--ink-2);font-size:14.5px;margin-top:6px;max-width:64ch}
.nv-list{margin-top:24px;max-width:880px}
.nv-list .lh,.nv-list .lr{display:grid;grid-template-columns:minmax(0,1fr) 190px 110px 150px;gap:16px;align-items:center}
.nv-list .lh{font-size:12.5px;font-weight:650;color:var(--ink-3);padding:0 8px 8px}
.nv-list .lr{min-height:40px;padding:0 8px;border-top:1px solid var(--rule);font-size:13.5px}
.nv-list .lr .t{display:flex;align-items:center;gap:10px;min-width:0}
.nv-list .lr .t span{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.nv-list .lr svg.i{color:var(--ink-3)}
.nv-list .lr .f{display:flex;align-items:center;gap:8px;color:var(--ink-3);font-size:13px;white-space:nowrap}
.nv-list .lr .d{font:400 11px var(--font-mono);color:var(--ink-3)}
.nv-list .lr .a{display:flex;gap:6px;justify-content:flex-end;visibility:hidden}
.nv-list .lr.is-hover{background:color-mix(in oklch,var(--paper-3) 60%,transparent)}
.nv-list .lr.is-hover .a{visibility:visible}
.nv-list .lr .a .btn{height:26px;padding:0 8px;font-size:12px}
.dev .nv-page{flex:1;padding:22px 36px 0}
.dev .nv-list .lh,.dev .nv-list .lr{grid-template-columns:minmax(0,1fr) 170px 90px}
.dev .nv-list .lr{min-height:48px;font-size:15px}
.dev .nv-list .lr .f{font-size:13.5px}
.dev .nv-list .lr .d{font-size:11.5px}
.dev .nv-list .lr .a{display:none}
.nv-rows{display:grid;margin-top:14px}
.nv-rows .r{display:flex;align-items:center;gap:12px;min-height:48px;border-top:1px solid var(--rule);font-size:15.5px;color:var(--ink)}
.nv-rows .r:first-child{border-top:0}
.nv-rows .r>svg.i{width:18px;height:18px;color:var(--ink-3);flex:none}
.nv-rows .r .x{min-width:0;flex:1}
.nv-rows .r .x b{display:block;font-weight:400;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.nv-rows .r .x small{display:block;font:400 11.5px var(--font-mono);color:var(--ink-3);margin-top:1px}
.nv-rows .r.two{min-height:60px}
.nv-rows .r .go{color:var(--ink-3);flex:none}

/* --- toast (DESIGN.md §7): the one the web build shows for a link to a note that is not here --- */
.toast{position:absolute;bottom:20px;z-index:var(--z-pop);display:flex;align-items:center;gap:10px;height:44px;padding:0 14px 0 12px;background:var(--raised);border:1px solid var(--rule-2);border-radius:var(--r-md);box-shadow:var(--shadow-pop);font-size:13px;color:var(--ink);white-space:nowrap}
.toast svg.i{color:var(--ink-3);flex:none}
.nv-stage{position:relative;min-height:0;overflow:hidden;display:grid}
.nv-stage>.doc,.nv-stage>.nv-page{min-height:0}

/* --- boards: every state of one part, side by side --- */
.nvb{width:1192px;border-radius:12px;border:1px solid var(--rule-2);background:var(--paper);color:var(--ink);overflow:hidden;position:relative;font-size:var(--t-ui);line-height:1.4;flex:none}
.nvb .cells{display:grid;gap:1px;background:var(--rule)}
.nvb .cell{background:var(--paper);padding:14px 16px 18px;position:relative;min-width:0}
.nvb .cell>.cap{font:500 11px var(--font-mono);color:var(--ink-3);margin-bottom:12px}
.nvb .cell>.cap b{font-weight:500;color:var(--ink-2)}
.nvb .cell>.say{font-size:12.5px;color:var(--ink-3);margin-top:var(--say-gap,12px);max-width:44ch}
.nv-strip{display:flex;align-items:center;gap:10px;height:44px;padding:0 14px 0 16px;border:1px solid var(--rule);border-radius:var(--r-md);background:var(--paper);position:relative}
.nv-strip .crumb{min-width:0;white-space:nowrap}
.nv-strip .crumb b{min-width:0;overflow:hidden;text-overflow:ellipsis}
.nv-strip.is-touch{height:56px;padding:0 10px 0 4px;gap:6px;font-size:14.5px}
.nv-strip.is-med{height:56px;padding:0 12px 0 8px;gap:6px}
.nv-col{width:216px;background:var(--paper-2);border:1px solid var(--rule);border-radius:var(--r-md);padding:8px 8px 10px;position:relative}
.nv-col .sb-label{padding:14px 8px 6px}
.nv-col .sb-list{padding:0}
.nv-col.is-touch{width:100%}
.nv-pbar{width:390px;max-width:100%;border:1px solid var(--rule);border-radius:var(--r-md);background:var(--paper);overflow:hidden}
.nv-pbar .mbar{font-size:15.5px}
.nvb .nv-menu,.nvb .nv-tip.is-static{position:relative;top:auto;left:auto}
.nvb .nv-menu{box-shadow:var(--shadow-note)}
.nvb .pal{position:relative;top:auto;left:auto;transform:none;width:auto;box-shadow:var(--shadow-note)}
.nv-url{display:flex;align-items:center;gap:10px;height:36px;padding:0 12px;border:1px solid var(--rule-2);border-radius:var(--r-pill);background:var(--raised);font:400 12px var(--font-mono);color:var(--ink-2);white-space:nowrap;overflow:hidden}
.nv-url b{font-weight:500;color:var(--ink)}
.nv-tab{display:inline-flex;align-items:center;gap:8px;height:32px;padding:0 12px;border:1px solid var(--rule-2);border-bottom:0;border-radius:var(--r-md) var(--r-md) 0 0;background:var(--raised);font-size:12.5px;font-weight:500;margin-left:12px}
.nv-tab .logo{width:16px;height:16px;display:block}
.nv-keys{display:grid;grid-template-columns:auto minmax(0,1fr);gap:8px 14px;align-items:center;font-size:13px;color:var(--ink-2)}
.nv-keys .k{display:flex;gap:4px}
body.shot-mode .playfig,body.shot-mode .alt,body.shot-mode .sizes{display:none}
`;

// ---------- the pair, its tooltip and its list ----------
const NOTE = 'Stop making cities build parking', SHOUP = 'Shoup — The High Cost of Free Parking', FLAT = 'Flat hunt — shortlist';
const tipOf = (dir, title, key) => `<span class="nv-tip" role="tooltip"><span class="tx">${title ? `${dir} to <b>${title}</b>` : dir}</span>${key ? kbd(key) : ''}</span>`;
// b and f: falsy = nowhere to go (disabled); true = enabled; { cls, tip } = enabled, in a drawn state
const nb = (dir, v, touch) => { const o = v === true ? {} : (v || { off: true }), name = dir === 'back' ? 'Back' : 'Forward';
  return `<button class="${touch ? 'ib nv-ib' : 'nv-b'}${o.cls ? ' ' + o.cls : ''}${o.tip ? ' has-tip' : ''}" data-nav="${dir}" aria-label="${name}"${o.off ? ' disabled' : ''}>${ic(GLYPH[dir === 'back' ? 0 : 1])}${o.tip || ''}</button>`; };
const nav = (b, f, o = {}) => `<span class="nv${o.cls ? ' ' + o.cls : ''}" role="group" aria-label="History">${nb('back', b)}${nb('fwd', f)}${o.menu || ''}</span>`;
const tnav = (b, f, o = {}) => `<span class="nv" style="gap:0;margin:0" role="group" aria-label="History">${nb('back', b, true)}${nb('fwd', f, true)}${o.menu || ''}</span>`;
const KIND = { note: 'i-doc', folder: 'i-folder', graph: 'i-graph', trash: 'i-trash', settings: 'i-gear', today: 'i-today', inbox: 'i-inbox' };
const hmenu = (dir, rows, o = {}) => `<div class="nv-menu${dir === 'Forward' ? ' is-fwd' : ''}" role="menu" aria-label="${dir}"><div class="mh">${dir}</div>${rows.map(([k, t, f], i) => `<div class="mr${i === (o.sel ?? 0) ? ' is-sel' : ''}" role="menuitem">${ic(KIND[k])}<span class="t">${t}</span>${f ? `<span class="f">${f}</span>` : ''}</div>`).join('')}</div>`;
// the eight places behind the Shoup note, nearest first (spec N4): notes, a folder, the Graph, Settings, and one title too long for the row
const BACK8 = [['note', NOTE, 'Essays'], ['graph', 'Graph'], ['note', FLAT, 'Life admin'], ['folder', 'Essays'], ['settings', 'Settings'],
  ['note', 'Jacobs — Death and Life of Great American Cities', 'Reading notes'], ['inbox', 'Inbox'], ['note', 'Why I quit tracking habits', 'Essays']];
const FWD3 = [['note', SHOUP, 'Reading notes'], ['trash', 'Trash'], ['note', 'Newsletter ideas, winter', 'Inbox']];

// ---------- desktop scaffold ----------
const TREE = [['d', 'Essays', 7], ['2', NOTE, 'essay'], ['2', 'In defence of boring software'], ['2', 'Why I quit tracking habits'], ['d', 'Reading notes', 38], ['2', SHOUP, 'shoup'], ['2', 'Jacobs — Death and Life of Great American Cities'], ['r', 'Life admin', 12], ['r', 'Journal', 214]];
const LINKED = { essay: [[SHOUP], ['Newsletter ideas, winter'], ['Show all connections', 12]], shoup: [[NOTE], ['Show all connections', 6]] };
const sidebar = (o = {}) => { const act = o.active ?? 'essay', on = k => act === k ? ' is-active' : '';
  const top = [['i-today', 'Today', '', 'today'], ['i-inbox', 'Inbox', '<span class="n">3</span>', 'inbox'], ['i-pin', 'Pinned', '', 'pinned'], ['i-graph', 'Graph', '<span class="n" style="font-size:10px">⇧⌘G</span>', 'graph']];
  const linked = LINKED[act];
  return `<nav class="sb" aria-label="Notes">
  <div class="sb-top"><span class="wc"><i></i><i></i><i></i></span>${ic('i-sidebar')}</div>
  <div class="vault"><span class="logo"><svg class="mk" aria-hidden="true"><use href="#i-logo-s"/></svg></span>Field Notes${ic('i-chev-d')}</div>
  <div class="sb-search">${ic('i-search')}<span>Search or jump to…</span>${kbd('⌘K')}</div>
  <ul class="sb-list">${top.map(([i, t, n, k]) => `<li class="sb-item${on(k)}" data-go="${k}">${ic(i)}<span class="t">${t}</span>${n}</li>`).join('')}</ul>
  <div class="sb-label">Notes</div>
  <ul class="sb-list">${TREE.map(([k, t, x]) => k === '2' ? `<li class="sb-item lv2${on(x)}"${x ? ` data-go="${x}"` : ''}><span class="t">${t}</span></li>` : `<li class="sb-item${on('f:' + t)}" data-go="f:${t}">${ic(k === 'd' ? 'i-chev-d' : 'i-chev-r')}<span class="t">${t}</span><span class="n">${x}</span></li>`).join('')}</ul>
  ${linked ? `<div class="sb-label">Linked here</div><ul class="sb-list">${linked.map(([t, n]) => `<li class="sb-item">${ic(n ? 'i-graph' : 'i-link')}<span class="t">${t}</span>${n ? `<span class="n">${n}</span>` : ''}</li>`).join('')}</ul>` : ''}
  <div class="sb-foot"><span>~/Notes · 412 files</span><button class="btn btn--ghost btn--icon" aria-label="Settings">${ic('i-gear')}</button></div>
</nav>`; };
// the essay, exactly as mockup.html draws it: the main pane of the desktop-main frame
const DM = block(MOCK, at(MOCK, '<div class="win', at(MOCK, 'id="desktop-main"')));
const ESSAY = block(DM, at(DM, '<div class="main">'));
const PR = [...ESSAY.matchAll(/<p class="prose">([\s\S]*?)<\/p>/g)].map(m => m[1].replace(' is-active', ''));
const drow = (cls, ct, mc = '', hd = '') => `<div class="row ${cls}">${hd ? `<div class="hd">${hd}</div>` : ''}<div class="ct">${ct}</div>${mc ? `<div class="mc">${mc}</div>` : ''}</div>`;
const MORE = drow('row--h2', '<h4 class="h2" style="margin:0">What would change my mind</h4>') + drow('row--p', '<p class="prose">A city that dropped its minimums and watched the kerb fill up for good, not for a season. I have not found one yet, which may only mean I have not looked very hard.</p>');
const toast = (text, style = '') => `<div class="toast" role="status" style="${style}">${ic('i-unlink')}<span>${text}</span></div>`;
const TOAST_AT = 'left:408px;transform:translateX(-50%)';   // bottom centre of the text column
// o: { back, fwd, navOpts, lead (html before the pair), scroll (px), caret: 'p2', over (html inside the page, e.g. a toast) }
const essayMain = (o = {}) => { let m = swap(ESSAY, '<header class="tb">', `<header class="tb nv-tb">${o.lead || ''}${nav(o.back, o.fwd, o.navOpts)}`);
  if (o.caret === 'p2') { m = swap(m, '</a><span class="caret"></span>', '</a>'); m = swap(m, 'Free Parking</a>.</p>', 'Free Parking</a><span class="caret"></span>.</p>'); }
  if (o.scroll) m = swap(m, '<div class="doc">\n  <div class="row row--title">', `<div class="doc">\n  <div class="row row--title" style="margin-top:-${o.scroll}px">`);
  if (o.scroll || o.over) m = swap(m, '</div></div>\n    <footer class="st">', `</div>${o.scroll ? MORE : ''}${o.over || ''}</div>\n    <footer class="st">`);
  return m; };
const topbar = (o = {}) => `<header class="tb nv-tb">${o.lead || ''}${nav(o.back, o.fwd, o.navOpts)}<div class="crumb">${o.crumb}</div>${o.mid || ''}<div class="tb-right">${o.right || ''}</div></header>`;
const noteRight = (state, chip) => `<span class="reader-state">${ic('i-delu')}<span>${state}</span></span>${chip ? `<span class="cchip">${ic('i-graph')}${chip}</span>` : ''}
  <button class="btn btn--ghost">After each paragraph ${ic('i-chev-d')}</button><button class="btn btn--hl">Check me ${kbd('⌘↵')}</button><button class="btn btn--ghost btn--icon" aria-label="More">${ic('i-more')}</button>`;
const statusbar = (pathText, end) => `<footer class="st"><span class="path">${pathText}</span>${end}</footer>`;
const NOTE_ST = words => `<span class="saved">saved</span><span class="end"><span><span class="dot"></span>Delu reads again when you finish a paragraph</span><span>${words} words</span><span class="saved">Markdown</span></span>`;
const main = (o = {}) => `<div class="main">${topbar(o)}<div class="nv-stage">${o.body}${o.over || ''}</div>${o.st}</div>`;
const win = (id, theme, inner, cls = '', style = '') => `<div class="win ${cls}" id="${id}" data-theme="${theme}"${style ? ` style="${style}"` : ''}>${inner}</div>`;

// ---------- the note the link goes to. The writer's own reading notes, so serif; one closed note from Delu, in sans ----------
const mnote = (k, label, body, y) => `<aside class="mn k-${k}"${y != null ? ` style="--y:${y}px"` : ''}><div class="mn-head">${kg(k)}<span class="mn-kind">${label}</span></div><p class="mn-body">${body}</p></aside>`;
const SH = {
  props: (short) => `<div class="props"><span class="chip">reading</span><span class="chip">#cities</span><span>${short ? '3 days ago' : 'edited 3 days ago'}</span></div>`,
  p1: 'Shoup’s whole book in one breath: parking is never free, it is only unpriced. Somebody pays for the land and the concrete, and when the driver doesn’t, everyone else does.',
  h1: 'What I want from it',
  p2: `The cost-per-space numbers in chapter six, for <a class="wl" href="#" data-go="note:essay">${NOTE}</a>. He puts a structured space at more than the car that sits in it, which is the line I keep half remembering.`,
  h2: 'Where he loses me',
  p3: 'He treats the kerb as one market. On my street it is two: residents who park all week and visitors who circle for ten minutes. <span class="an k-counter">A single price can’t be right for both.</span>',
  note: 'He answers this in chapter twelve, with prices that change by block and by hour. Is your objection to pricing, or to one flat price?',
  todo: `<ul class="todo"><li class="is-done"><span class="box">${ic('i-check')}</span><span class="prose">Copy out the chapter six table</span></li><li><span class="box"></span><span class="prose">Check the 2011 edition for newer figures</span></li></ul>`,
};
const shoupDoc = () => `<div class="doc">${drow('row--title', `<h3 class="title">${SHOUP}</h3>`)}${drow('row--props', SH.props())}
  ${drow('row--p" style="margin-top:0', `<p class="prose">${SH.p1}</p>`)}${drow('row--h2', `<h4 class="h2" style="margin:0">${SH.h1}</h4>`)}
  ${drow('row--p', `<p class="prose">${SH.p2}</p>`)}${drow('row--h2', `<h4 class="h2" style="margin:0">${SH.h2}</h4>`)}
  ${drow('row--p', `<p class="prose">${SH.p3}</p>`, mnote('counter', 'Counterpoint', SH.note))}${drow('row--todo', SH.todo)}</div>`;
const shoupMain = (o = {}) => main({ ...o, crumb: `Reading notes ${ic('i-chev-r')} <b>${SHOUP}</b>`, right: noteRight('<b>Delu</b> · read to ¶3 · 1 note', '6 connections'), body: shoupDoc(),
  st: statusbar('~/Notes/Reading notes/shoup-the-high-cost-of-free-parking.md', NOTE_ST(118)) });

// ---------- settings: the exit is the first row of the column that replaced the library ----------
const SETBODY = block(MOCK, at(MOCK, '<div class="set-body">'));
const PAGES = ['General', 'Editor', 'Appearance', 'Delu', 'Vault and files', 'Shortcuts', 'About'];
const pageList = (act = 'Delu') => `<ul class="sb-list" style="padding:0">${PAGES.map(p => `<li class="sb-item${p === act ? ' is-active' : ''}">${p === 'Delu' ? ic('i-delu') : ''}<span class="t">${p}</span></li>`).join('')}</ul>`;
// name: where Back goes. o: { cls: is-hover | is-focus | is-press, tip, key: false on touch with no keyboard }
const exitRow = (name, o = {}) => `<div class="nv-exit${o.cls ? ' ' + o.cls : ''}${o.tip ? ' has-tip' : ''}" role="button" tabindex="0" data-nav="back" aria-label="Back to ${name}">${ic('i-chev-l')}<span class="t">${name}</span>${o.key === false ? '' : kbd('esc')}${o.tip ? `<span class="nv-tip" role="tooltip"><span class="tx">Back to <b>${name}</b></span>${kbd('esc')}</span>` : ''}</div>`;
const setNav = (name, o = {}) => `<nav class="sb set-nav" aria-label="Settings sections"><div class="sb-top" style="padding-left:8px"><span class="wc"><i></i><i></i><i></i></span></div>${exitRow(name, o)}<div class="sb-label nv-lab">Settings</div>${pageList()}</nav>`;
const setMain = (o = {}) => `<div class="set-main">${topbar({ ...o, crumb: `Settings ${ic('i-chev-r')} <b>Delu</b>` })}<div style="max-width:964px;min-width:0">${SETBODY}</div></div>`;
const setWin = (id, theme, name, o = {}) => win(id, theme, setNav(name, o.exit) + setMain(o), '', 'grid-template-columns:216px minmax(0,1fr)');

// ---------- Trash: a list page, with the library sidebar ----------
const TRASHED = [['Kerb pricing, a sketch', 'Essays', '27 days'], ['Minimum lot sizes, first try', 'Inbox', '21 days'], ['Flat hunt — viewing notes', 'Life admin', '14 days'], ['Old newsletter outline', 'Inbox', '9 days'], ['Untitled', 'Journal', '2 days']];
const trashPage = (o = {}) => `<div class="nv-page"><h3>Trash</h3><p class="intro">Notes you delete wait here for 30 days. Restore one and it goes back where it was.</p>
  <div class="nv-list" role="table"><div class="lh"><span>Note</span><span>Was in</span><span>Goes in</span>${o.touch ? '' : '<span></span>'}</div>
  ${TRASHED.map(([t, f, d], i) => `<div class="lr${i === o.hover ? ' is-hover' : ''}"><span class="t">${ic('i-doc')}<span>${t}</span></span><span class="f">${ic('i-folder')}${f}</span><span class="d">${d}</span>${o.touch ? '' : `<span class="a"><button class="btn">Restore</button><button class="btn btn--icon" style="width:26px" aria-label="More">${ic('i-more')}</button></span>`}</div>`).join('')}</div></div>`;
const TRASH_RIGHT = `<button class="btn btn--ghost">Delete after 30 days ${ic('i-chev-d')}</button><button class="btn">Empty trash</button>`;
const trashMain = (o = {}) => main({ ...o, crumb: '<b>Trash</b>', right: TRASH_RIGHT, body: trashPage({ hover: 1 }), st: statusbar('5 notes in Trash', '<span class="end"><span>kept for 30 days, then removed for good</span></span>') });

// ---------- the Graph, lifted from mockup-ideas.html: the pair goes before its title ----------
const graphWin = (id, theme, b, f, o) => { const g = lift(IDEAS, 'desktop-graph-focus');
  return retag(swap(g, '<header class="tb"><div class="crumb"><b>Graph</b></div>', `<header class="tb nv-tb">${nav(b, f, o)}<div class="crumb"><b>Graph</b></div>`), id, theme); };

// ---------- tablet and phone, lifted from mockup-mobile.html and mockup-ideas.html ----------
const SB_IB = '<span class="ib"><svg class="i " aria-hidden="true"><use href="#i-sidebar"/></svg></span>';
const CHEV_IB = '<span class="ib"><svg class="i " aria-hidden="true"><use href="#i-chev-l"/></svg></span>';
const PH_HEAD = CHEV_IB + '<span class="ttl">';
const withNav = (html, b, f, o) => swap(html, '<header class="tb">' + SB_IB, '<header class="tb">' + SB_IB + tnav(b, f, o));
const reapp = (frame, inner) => { const i = at(frame, '<div class="app">'); return frame.slice(0, i) + '<div class="app">' + inner + '</div>' + frame.slice(i + block(frame, i).length); };
const tabletP = (id, theme, inner) => retag(reapp(lift(MOBILE, 'tablet-portrait-settings'), inner), id, theme);
const phone = (id, theme, inner) => retag(reapp(lift(MOBILE, 'phone-settings'), inner), id, theme);
// portrait shows the title alone; landscape keeps the folder before it (spec §6.1)
// portrait also folds the reader's state to its counter, as the phone does, so the title keeps its room beside the pair
const TP_STATE = '<span class="reader-state"><svg class="i " aria-hidden="true"><use href="#i-delu"/></svg><span>4 notes · 1 open point</span></span>';
const tpNote = (id, theme, b, f, o) => retag(swap(swap(withNav(lift(MOBILE, 'tablet-portrait-writing'), b, f, o), '<span class="fold" style="display:contents">', '<span class="fold" style="display:none">'), TP_STATE, `<span class="cnt">${ic('i-delu')}4</span>`), id, theme);
const tlNote = (id, theme, b, f, o) => retag(withNav(lift(MOBILE, 'tablet-landscape-writing'), b, f, o), id, theme);
const tpGraph = (id, theme, b, f) => retag(withNav(lift(IDEAS, 'tablet-portrait-graph'), b, f), id, theme);
// Settings on a tablet. Portrait: the sidebar button and the pair stay where they are in a note; the button opens the section list as the
// drawer, and its first row is the exit. Landscape: the section list is the column, as on desktop.
const tpSettings = (id, theme, o = {}) => { let h = lift(MOBILE, 'tablet-portrait-settings');   // mockup-mobile.html already draws it this way
  if (o.drawer) h = swap(h, '<div class="app">', `<div class="app"><div class="scrim"></div><nav class="sb set-nav drawer" aria-label="Settings sections">${exitRow(o.drawer, { key: false })}<div class="sb-label nv-lab">Settings</div>${pageList()}</nav>`);
  return retag(h, id, theme); };
const TL_ESC = '<div class="tb-right"><span class="reader-state"><span class="kbd">esc</span> back to writing</span><span class="ib"><svg class="i " aria-hidden="true"><use href="#i-x"/></svg></span></div>';
const tlSettings = (id, theme, name) => { let h = lift(MOBILE, 'tablet-landscape-settings');
  if (h.includes(TL_ESC)) { h = swap(h, '<div class="sb-label" style="padding:18px 10px 8px">Settings</div>', exitRow(name) + '<div class="sb-label nv-lab">Settings</div>'); h = swap(h, TL_ESC, ''); }
  h = h.replace(/<header class="tb"[^>]*>(?=<div class="crumb">Settings)/, () => '<header class="tb">' + tnav(true, false));
  h = h.replace(/<div class="nv-exit[\s\S]*?<\/div>(?=<div class="sb-label)/, () => exitRow(name));
  return retag(h, id, theme); };
const tpTrash = (id, theme) => tabletP(id, theme, `<header class="tb">${SB_IB}${tnav(true, false)}<div class="crumb"><b>Trash</b></div><div class="tb-right"><button class="btn">Empty trash</button><span class="ib">${ic('i-more')}</span></div></header>${trashPage({ touch: true })}`);
// the phone: one chevron, and the name of the place it goes to
const phNote = (id, theme, label) => retag(swap(lift(MOBILE, 'phone-writing'), PH_HEAD + 'Essays</span>', PH_HEAD + label + '</span>'), id, theme);
const prow = (cls, ct, mc = '') => `<div class="row ${cls}"><div class="hd"></div><div class="ct">${ct}</div><div class="mc">${mc}</div></div>`;
const phShoup = (id, theme, label) => { const f = lift(MOBILE, 'phone-writing'), i = at(f, '<div class="doc"'), old = block(f, i);
  const d = `<div class="doc">${prow('row--title', `<h3 class="title">${SHOUP}</h3>`)}${prow('row--props', SH.props(true))}${prow('row--p', `<p class="prose">${SH.p1}</p>`)}${prow('row--h2', `<h4 class="h2" style="margin:0">${SH.h1}</h4>`)}${prow('row--p', `<p class="prose">${SH.p2}</p>`)}${prow('row--h2', `<h4 class="h2" style="margin:0">${SH.h2}</h4>`)}${prow('row--p', `<p class="prose">${SH.p3}</p>`, `<div class="gl">${kg('counter')}</div>`)}</div>`;
  let h = f.slice(0, i) + d + f.slice(i + old.length);
  h = swap(h, PH_HEAD + 'Essays</span>', PH_HEAD + label + '</span>');
  return retag(h.replace(/(<span class="cnt">[\s\S]*?<\/svg>)4</, (m, a) => a + '1<'), id, theme); };
const phBar = (label, end = '') => `<header class="mbar">${PH_HEAD}${label}</span><span class="end">${end}</span></header>`;
const phSettings = (id, theme, label) => phone(id, theme, phBar(label) + `<div class="set"><h3>Settings</h3><div class="nv-rows">${PAGES.map(p => `<div class="r"><span class="x"><b>${p}</b></span>${ic('i-chev-r', 'go')}</div>`).join('')}</div></div>`);
const phSettingsPage = (id, theme) => retag(lift(MOBILE, 'phone-settings'), id, theme);
const phGraph = (id, theme, label) => retag(swap(lift(IDEAS, 'phone-graph'), PH_HEAD + 'Graph</span>', PH_HEAD + label + '</span>'), id, theme);
const phTrash = (id, theme, label) => phone(id, theme, phBar(label, `<span class="ib">${ic('i-more')}</span>`) + `<div class="set"><h3>Trash</h3><p class="intro">Notes you delete wait here for 30 days. Restore one and it goes back where it was.</p><div class="nv-rows" style="margin-top:18px">${TRASHED.map(([t, f, d]) => `<div class="r two">${ic('i-doc')}<span class="x"><b>${t}</b><small>${f} · goes in ${d}</small></span></div>`).join('')}</div></div>`);
const palRow = (icon, html, sub, r = '', sel = false) => `<div class="pal-row${sel ? ' is-sel' : ''}"><span class="ico">${ic(icon)}</span><span>${html}${sub ? `<span class="sub">${sub}</span>` : ''}</span><span class="r">${r}</span></div>`;
const GO_ROWS = keys => palRow(GLYPH[0], '<u>Go</u> back', NOTE, keys ? kbd('⌘[') : '', true) + palRow(GLYPH[1], '<u>Go</u> forward', SHOUP, keys ? kbd('⌘]') : '') + palRow('i-graph', '<u>Go</u> to the Graph', '', keys ? kbd('⇧⌘G') : '') + palRow('i-today', '<u>Go</u> to Today', '');
const phForward = (id, theme) => { let h = swap(lift(MOBILE, 'phone-palette'), '<span>che<span class="caret"></span></span>', '<span>go<span class="caret"></span></span>');
  const i = at(h, '<div class="pal-sec">Commands</div>'), j = at(h, '<div class="acc">');
  return retag(h.slice(0, i) + `<div class="pal-sec">Commands</div><div class="pal-list">${GO_ROWS(false)}</div><div class="pal-sec">Notes</div><div class="pal-list">${palRow('i-doc', '<u>Go</u>ing car-free, a year in', 'Journal', 'Aug')}</div></div>` + h.slice(j), id, theme); };

// ================= frames =================
const D = (id, inner, o = {}) => F(id, o.kind || 'desktop', win(id, 'light', inner, o.cls, o.style), o.note);
const ESSAY_CRUMB = `Essays ${ic('i-chev-r')} <b>${NOTE}</b>`;
const essayWin = (id, o = {}) => D(id, sidebar({ active: 'essay' }) + essayMain(o));
const shoupWin = (id, o = {}) => D(id, sidebar({ active: 'shoup' }) + shoupMain(o));
const TP = lift(MOBILE, 'tablet-portrait-writing'), TP_DOC = block(TP, at(TP, '<div class="doc"'));
const HERE = 168;   // how far the essay is scrolled in the two frames that show "the exact place"
const listPage = (title, sub, rows) => `<div class="nv-page"><h3>${title}</h3><p class="intro">${sub}</p><div class="nv-list" role="table"><div class="lh"><span>Note</span><span>In</span><span>Edited</span><span></span></div>
  ${rows.map(([t, f, d, go]) => `<div class="lr"${go ? ` data-go="${go}"` : ''}><span class="t">${ic('i-doc')}<span>${t}</span></span><span class="f">${ic('i-folder')}${f}</span><span class="d">${d}</span><span></span></div>`).join('')}</div></div>`;
const NOTES = [[NOTE, 'Essays', '2 min ago', 'essay'], [SHOUP, 'Reading notes', '3 days ago', 'shoup'], ['In defence of boring software', 'Essays', 'yesterday'], [FLAT, 'Life admin', '14 Mar'], ['Jacobs — Death and Life of Great American Cities', 'Reading notes', '2 Mar'], ['Why I quit tracking habits', 'Essays', '28 Nov'], ['Newsletter ideas, winter', 'Inbox', '21 Nov']];

// ---------- boards ----------
const PR_CRUMB = `Essays ${ic('i-chev-r')} <b>Parking reform</b>`;
const strip = (b, f, o = {}) => `<div class="nv-strip${o.cls ? ' ' + o.cls : ''}">${o.lead || ''}${o.touch ? tnav(b, f) : nav(b, f, o.nav)}<div class="crumb">${o.crumb || PR_CRUMB}</div></div>`;
const cell = (cap, html, say = '', style = '') => `<div class="cell"${style ? ` style="${style}"` : ''}><div class="cap">${cap}</div>${html}${say ? `<div class="say">${say}</div>` : ''}</div>`;
const B = (id, cols, cells) => F(id, 'crop', `<div class="nvb" id="${id}" data-theme="light"><div class="cells" style="grid-template-columns:repeat(${cols},minmax(0,1fr))">${cells.join('')}</div></div>`);
const TIPPED = '--say-gap:46px';
const arrowStates = () => B('arrow-states', 3, [
  cell('fresh window', strip(false, false), 'Nowhere to go yet. Both are still there, in the disabled ink, so nothing in the bar ever shifts.'),
  cell('back', strip(true, false), 'One move made. The ink is the ghost icon button’s, the same as More.'),
  cell('back and forward', strip(true, true), 'After one step back.'),
  cell('hover', strip({ cls: 'is-hover', tip: tipOf('Back', 'Parking reform', '⌘[') }, true, { crumb: `Reading notes ${ic('i-chev-r')} <b>Shoup — The High Cost…</b>` }), 'The tooltip names the place, then the key.', TIPPED),
  cell('hover, forward', strip(true, { cls: 'is-hover', tip: tipOf('Forward', FLAT, '⌘]') }), '', TIPPED),
  cell('hover, nowhere to go', strip({ off: true, tip: tipOf('Back', '', '⌘[') }, false), 'No fill. The tooltip still says what the button is.', TIPPED),
  cell('pressed', strip({ cls: 'is-press' }, true), 'One pixel down, like every button.'),
  cell('keyboard focus', strip({ cls: 'is-focus' }, true), 'The ring shows for the keyboard only.'),
  cell('history list open', strip({ cls: 'is-open' }, true), 'The fill holds while the list is open.'),
  cell('sidebar hidden', strip(true, true, { lead: `<span class="wc" style="margin-right:6px"><i></i><i></i><i></i></span><span class="nv-tog">${ic('i-sidebar')}</span>` }), 'After the window controls and the sidebar button.'),
  cell('medium window, pointer · 44', strip(true, false, { cls: 'is-med', lead: `<span class="nv-tog" style="width:44px;height:44px">${ic('i-sidebar')}</span>`, nav: { cls: 'nv--44' }, crumb: '<b>Parking reform</b>' }), 'The 56 bar. The title alone.'),
  cell('touch · 48', strip(true, false, { cls: 'is-touch', touch: true, lead: SB_IB, crumb: '<b>Parking reform</b>' }), 'No hover, no tooltip. Press and hold opens the list.'),
]);
const col = (name, o = {}, cls = '') => `<div class="nv-col${cls ? ' ' + cls : ''}">${exitRow(name, o)}<div class="sb-label nv-lab">Settings</div>${pageList()}</div>`;
const exitStates = () => B('exit-states', 4, [
  cell('at rest', col('Parking reform'), 'The first row of the column. It says where you go back to.'),
  cell('hover', col('Parking reform', { cls: 'is-hover', tip: true }), 'The row fill at 60 %, as every row. The tooltip adds the verb.'),
  cell('keyboard focus', col('Parking reform', { cls: 'is-focus' }), 'First in the tab order of the column.'),
  cell('pressed', col('Parking reform', { cls: 'is-press' })),
  cell('a long title', col(NOTE, { cls: 'is-hover', tip: true }), 'Cut with an ellipsis. The tooltip carries the whole title.'),
  cell('from the Graph', col('Graph'), 'A view is named as the sidebar names it.'),
  cell('nothing before', col('Notes'), 'A window that opened in Settings. Back goes to the default page.'),
  cell('touch, no keyboard', `<div class="dev" style="width:auto;height:auto;border:0;border-radius:0;background:none;padding:0;box-shadow:none;display:block">${col('Parking reform', { key: false }, 'is-touch')}</div>`, 'A 44 row. The key cap waits for a hardware key.'),
]);
const pbar = (label, end = `<span class="cnt">${ic('i-delu')}4</span><span class="ib">${ic('i-more')}</span>`) => `<div class="dev nv-pbar">${phBar(label, end)}</div>`;
const phoneStates = () => B('phone-back-states', 3, [
  cell('from a folder', pbar('Essays'), 'As today: the folder you opened the note from.'),
  cell('after following a link', pbar('Parking reform'), 'The note you came from.'),
  cell('a long title', pbar(NOTE), 'The name gives way first. The right side never moves.'),
  cell('nothing before', pbar('Notes'), 'A cold start that reopened this note.'),
  cell('a settings page', pbar('Settings', ''), 'One step up, to the list of pages.'),
  cell('from the Graph', pbar('Graph'), 'A view is a place like any other.'),
]);
const LOGO = '<svg class="logo" aria-hidden="true"><use href="#i-logo-s"/></svg>';
const addr = (hash) => `<div><span class="nv-tab">${LOGO}Delupad</span><div class="nv-url">${ic('i-lock')}<span>localhost:8080/<b>${hash}</b></span></div></div>`;
const webAddress = () => B('web-address', 3, [
  cell('a note', addr('#/n/7f3a9c2e'), 'The note’s hidden id. Never its title, never its path.'),
  cell('a folder', addr('#/f/2b81d0c4'), 'A folder’s key, the same way.'),
  cell('today', addr('#/today')),
  cell('the graph', addr('#/graph')),
  cell('a settings page', addr('#/settings/delu')),
  cell('trash', addr('#/trash'), 'The tab says “Delupad” on every page. Browser history is often synced; titles are private.'),
]);
const commands = () => B('commands', 2, [
  cell('command palette', `<div class="pal"><div class="pal-in">${ic('i-search')}<span>go<span class="caret"></span></span></div><div class="pal-sec">Commands</div><div class="pal-list">${GO_ROWS(true)}</div></div>`, 'Both commands name where they go. On a phone this is where Forward lives.'),
  cell('keys', `<div class="nv-keys">
    <span class="k">${kbd('⌘[')}</span><span>Back</span>
    <span class="k">${kbd('⌘]')}</span><span>Forward</span>
    <span class="k">${kbd('esc')}</span><span>Leave Settings, the Graph or Trash: one step back</span>
    <span class="k">${kbd('⌘W')}</span><span>In Settings, the Graph or Trash: close the view and go back. Again: close the window</span>
    <span class="k">${kbd('⇧⌘G')}</span><span>Open the Graph. In the Graph: go back</span>
    <span class="k">${kbd('right-click')}</span><span>On an arrow: the history list. Press and hold does the same</span>
    <span class="k">${kbd('mouse 4')} ${kbd('mouse 5')}</span><span>Back and Forward, and the three-finger swipe on a Mac</span></div>`, 'In a note ⌘W closes the window, as now.'),
]);

// ---------- figures ----------
fig('arrows', 'Back and Forward', 'Two ghost icon buttons at the left of the top bar, before the crumb. They are there in every view and at every width, greyed when there is nowhere to go, so the bar never reflows. A fresh window has both greyed.', [
  essayWin('desktop-fresh'),
  arrowStates(),
]);
fig('link', 'Follow a link, come back to the exact place', 'The owner’s first request. A click on a link is a move. Back returns to the note you left, at the same scroll, with the caret where it was. Forward is now lit.', [
  essayWin('desktop-link-follow', { back: true, scroll: HERE, caret: 'p2' }),
  shoupWin('desktop-note', { back: { cls: 'is-hover', tip: tipOf('Back', NOTE, '⌘[') } }),
  essayWin('desktop-link-back', { back: true, fwd: true, scroll: HERE, caret: 'p2' }),
]);
fig('history', 'The history list', 'Right-click an arrow, or press and hold for half a second. Up to twelve places, the nearest first: its kind, its title, and for a note its folder. One click goes straight there.', [
  shoupWin('desktop-history-menu', { back: { cls: 'is-open' }, navOpts: { menu: hmenu('Back', BACK8) } }),
  essayWin('desktop-history-forward', { back: true, fwd: { cls: 'is-open' }, navOpts: { menu: hmenu('Forward', FWD3) } }),
]);
fig('widths', 'Other window widths', 'With the sidebar hidden the pair follows the window controls and the sidebar button. From 1000 to 1323 the margin is a gutter and the bar loses nothing. Below 1000 the bar is 56 high, the targets are 44, and the folder leaves the crumb.', [
  D('desktop-sidebar-hidden', essayMain({ back: true, fwd: true, lead: `<span class="wc"><i></i><i></i><i></i></span><span class="nv-tog">${ic('i-sidebar')}</span>` }), { cls: 'nv-nosb' }),
  D('desktop-expanded', sidebar({ active: 'essay' }) + main({ back: true, fwd: true, crumb: ESSAY_CRUMB, right: noteRight('4 notes · 1 open point'), body: TP_DOC, st: statusbar('~/Notes/Essays/stop-making-cities-build-parking.md', NOTE_ST(266)) }), { cls: 'nv-exp', kind: 'wcrop' }),
  D('desktop-medium', `<header class="tb nv-tb"><span class="wc"><i></i><i></i><i></i></span><span class="nv-tog">${ic('i-sidebar')}</span>${nav(true, false, { cls: 'nv--44' })}<div class="crumb"><b>${NOTE}</b></div><div class="tb-right"><span class="reader-state">${ic('i-delu')}<span>4 notes</span></span><button class="btn btn--hl">Check me ${kbd('⌘↵')}</button><button class="btn btn--ghost btn--icon" aria-label="More">${ic('i-more')}</button></div></header>${TP_DOC}${statusbar('~/Notes/Essays/stop-making-cities-build-parking.md', '<span class="saved">saved</span><span class="end"><span>266 words</span></span>')}`, { cls: 'nv-med', kind: 'wcrop' }),
]);
fig('settings', 'Leaving Settings', 'The owner’s second request. The exit is the first row of the settings column, where the eye already is, and it says where it goes. “esc back to writing” leaves the top right. Esc still works, and so do the Back arrow and ⌘W: they are all the same step.', [
  F('desktop-settings', 'desktop', setWin('desktop-settings', 'light', NOTE, { back: true })),
  F('desktop-settings-notes', 'desktop', setWin('desktop-settings-notes', 'light', 'Notes', { back: true })),
  exitStates(),
]);
fig('settings-touch', 'Settings on a tablet and a phone', 'Landscape has the column, so it has the row. In portrait the sidebar button opens the section list as the drawer, with the same row first, and the arrows stay where they are in a note. On a phone the chevron names one step: a page goes to the list, the list goes to where you were.', [
  F('tablet-landscape-settings', 'tabletl', tlSettings('tablet-landscape-settings', 'light', FLAT)),
  F('tablet-portrait-settings', 'tablet', tpSettings('tablet-portrait-settings', 'light')),
  F('tablet-portrait-settings-sections', 'tablet', tpSettings('tablet-portrait-settings-sections', 'light', { drawer: FLAT })),
  F('phone-settings', 'phone', phSettings('phone-settings', 'light', FLAT)),
  F('phone-settings-page', 'phone', phSettingsPage('phone-settings-page', 'light')),
]);
fig('views', 'The Graph and Trash', 'Both keep the library sidebar, so neither needs an exit row: a click on a note leaves, and so do Back, Esc and ⌘W. The pair sits before the title. On a phone the chevron names the place.', [
  F('desktop-graph', 'desktop', graphWin('desktop-graph', 'light', true, false)),
  D('desktop-trash', sidebar({ active: 'trash' }) + trashMain({ back: true })),
  F('tablet-portrait-graph', 'tablet', tpGraph('tablet-portrait-graph', 'light', true, false)),
  F('tablet-portrait-trash', 'tablet', tpTrash('tablet-portrait-trash', 'light')),
  F('phone-graph', 'phone', phGraph('phone-graph', 'light', 'Essays')),
  F('phone-trash', 'phone', phTrash('phone-trash', 'light', 'Notes')),
]);
fig('tablet', 'A note on a tablet', 'The pair follows the sidebar button, as 48 targets. Portrait shows the title alone; landscape keeps the folder. Press and hold opens the list.', [
  F('tablet-portrait-note', 'tablet', tpNote('tablet-portrait-note', 'light', true, true)),
  F('tablet-portrait-history', 'tablet', tpNote('tablet-portrait-history', 'light', { cls: 'is-open' }, false, { menu: hmenu('Back', BACK8.slice(0, 6)) })),
  F('tablet-landscape-note', 'tabletl', tlNote('tablet-landscape-note', 'light', true, false)),
]);
fig('phone', 'A note on a phone', 'One chevron, and the name of the place it goes to. There is no Forward button: Forward is a command in the palette, and ⌘] on a keyboard.', [
  F('phone-note', 'phone', phNote('phone-note', 'light', 'Essays')),
  F('phone-note-link', 'phone', phShoup('phone-note-link', 'light', NOTE)),
  F('phone-note-root', 'phone', phNote('phone-note-root', 'light', 'Notes')),
  F('phone-forward', 'phone', phForward('phone-forward', 'light')),
  phoneStates(),
]);
fig('edges', 'Edges', 'A web link to a note that is not in this library opens the default page and says so, once. Focus mode hides the pair with the rest of the bar; the keys still work. The web address never carries a title.', [
  D('desktop-toast-missing', sidebar({ active: '-' }) + main({ crumb: '<b>Notes</b>', right: `<button class="btn">${ic('i-compose')}New note ${kbd('⌘N')}</button>`, body: listPage('Notes', '412 notes in ~/Notes.', NOTES), over: toast('That note isn’t in this library.', 'left:50%;transform:translateX(-50%)'), st: statusbar('~/Notes', '<span class="end"><span>412 files</span></span>') })),
  F('desktop-focus', 'desktop', retag(block(MOCK, at(MOCK, '<div class="win', at(MOCK, 'id="focus"'))), 'desktop-focus', 'light')),
  webAddress(),
  commands(),
]);
const DARK = ['desktop-note', 'desktop-history-menu', 'desktop-settings', 'desktop-graph', 'desktop-trash', 'arrow-states', 'exit-states', 'tablet-portrait-note', 'tablet-portrait-settings', 'phone-note', 'phone-graph'];

// ================= the live prototype: one window with a real history =================
const ESSAY_DOC = block(ESSAY, at(ESSAY, '<div class="doc">'));
const PLAY_T = {
  side: sidebar({ active: '-' }),
  setnav: `<nav class="sb set-nav" aria-label="Settings sections"><div class="sb-top" style="padding-left:8px"><span class="wc"><i></i><i></i><i></i></span></div>${exitRow('{NAME}')}<div class="sb-label nv-lab">Settings</div>${pageList()}</nav>`.replace('<span class="kbd">esc</span></div>', '<span class="kbd">esc</span><span class="nv-tip" role="tooltip"><span class="tx">Back to <b>{NAME}</b></span><span class="kbd">esc</span></span></div>'),
  essay: ESSAY_DOC.slice(0, -6) + MORE + MORE.replace('What would change my mind', 'What I have not checked') + '<div style="height:240px"></div></div>',
  shoup: shoupDoc(),
  right: noteRight('<b>Delu</b> · reading with you', ''),
  set: `<div style="max-width:964px;min-width:0">${SETBODY}</div>`,
  trash: trashPage({}),
  back: ic(GLYPH[0]), fwd: ic(GLYPH[1]), chev: ic('i-chev-r'), doc: ic('i-doc'), folder: ic('i-folder'),
  kind: Object.fromEntries(Object.entries(KIND).map(([k, v]) => [k, ic(v)])),
};
const playFig = `
<figure class="shot playfig" id="fig-play">
  <figcaption><h2>Try it</h2><p>A window with a real history. Click the link to Shoup in the second paragraph, scroll, click around the sidebar, open Settings with the gear. Then use the arrows, right-click one (or press and hold), or press ${kbd('⌘[')} ${kbd('⌘]')} ${kbd('esc')} with the window focused (${kbd('alt ←')} ${kbd('alt →')} where the browser keeps ⌘[ for itself). Back puts you at the scroll you left.</p></figcaption>
  <div class="stage"><div class="nv-play" id="nv-play">
    <div class="win" id="play" data-theme="light" tabindex="0" style="height:860px"></div>
    <div class="nv-read">
      <div><b>History</b><ol id="pl-trail"></ol></div>
      <div><b>On a phone the bar would say</b><div class="dev nv-pbar" style="margin-top:8px"><header class="mbar">${PH_HEAD}<span id="pl-phone">Notes</span></span><span class="end"><span class="ib">${ic('i-more')}</span></span></header></div></div>
      <div><b>On the web the address would be</b><div style="margin-top:8px"><span class="nv-tab">${LOGO}Delupad</span><div class="nv-url">${ic('i-lock')}<span>localhost:8080/<b id="pl-url">#/n/7f3a9c2e</b></span></div></div>
        <label style="display:flex;gap:8px;align-items:center;margin-top:16px;font-size:13px;color:var(--ink-2)"><input type="checkbox" id="pl-reduced"> Reduced motion</label>
        <button class="btn" id="pl-reset" style="margin-top:10px">Start again with a fresh window</button></div>
    </div>
  </div></div>
</figure>`;
const playCss = `
/* --- the live prototype --- */
.nv-play{width:1440px}
.nv-play .win{outline:0}
.nv-play .win:focus-visible{box-shadow:0 0 0 2px var(--focus)}
.nv-play .nv-stage>*{overflow-y:auto;height:100%;scrollbar-width:thin}
.nv-play .nv-stage.is-in>*{animation:nv-in var(--dur-short) var(--ease-out)}
.nv-play .nv-menu{animation:nv-menu var(--dur-short) var(--ease-out)}
@keyframes nv-in{from{opacity:0}}
@keyframes nv-menu{from{opacity:0;transform:translateY(calc(var(--shift-s) * -1))}}
.nv-play.is-reduced .nv-stage.is-in>*,.nv-play.is-reduced .nv-b,.nv-play.is-reduced .nv-exit{animation:none;transition:none}
.nv-play.is-reduced .nv-menu{animation-name:nv-in}
.nv-play.is-reduced .nv-b:active{transform:none}
.nv-play .nv-tip{display:flex;visibility:hidden;opacity:0;transition:opacity var(--dur-micro) var(--ease-out)}
.nv-play .nv-b:hover>.nv-tip,.nv-play .nv-exit:hover>.nv-tip{visibility:visible;opacity:1;transition-delay:.5s}
.nv-play .nv-b.is-open>.nv-tip{visibility:hidden}
.nv-play .nv-menu:hover .mr.is-sel:not(:hover){background:transparent}
.nv-play [data-go],.nv-play .nv-menu .mr,.nv-play .sb-foot .btn,.nv-play a.wl{cursor:pointer}
.nv-play .nv-list .lr[data-go]:hover{background:color-mix(in oklch,var(--paper-3) 60%,transparent)}
.nv-play .sb-item[data-go]:hover:not(.is-active){background:color-mix(in oklch,var(--paper-3) 60%,transparent)}
body.play-solo .board-head,body.play-solo .sizes,body.play-solo .shot:not(.playfig){display:none}
body.play-solo .board{padding:24px;max-width:none;margin:0}
body.play-solo .playfig{margin:0}
.nv-read{display:grid;grid-template-columns:minmax(0,1.1fr) 392px minmax(0,1fr);gap:var(--s6);margin-top:var(--s5);font-size:13.5px;color:var(--ink-2)}
.nv-read b{color:var(--ink);font-weight:650}
.nv-read ol{list-style:none;margin:8px 0 0;padding:0;display:grid;gap:2px;font-size:13px}
.nv-read ol li{display:flex;gap:8px;align-items:center;height:26px;padding:0 8px;border-radius:var(--r-sm);color:var(--ink-3);white-space:nowrap;overflow:hidden}
.nv-read ol li.is-here{background:var(--paper-3);color:var(--ink);font-weight:650}
.nv-read ol li.is-ahead{color:var(--ink-4)}
.nv-read ol li svg.i{flex:none}
`;
const playScript = `
(function(){
  var win=document.getElementById('play');if(!win)return;
  var T=${JSON.stringify(PLAY_T).replace(/<\//g, '<\\/')};
  var NOTES=${JSON.stringify(NOTES)};
  var P={essay:{k:'note',t:${JSON.stringify(NOTE)},f:'Essays',u:'#/n/7f3a9c2e',path:'~/Notes/Essays/stop-making-cities-build-parking.md'},
    shoup:{k:'note',t:${JSON.stringify(SHOUP)},f:'Reading notes',u:'#/n/c41d07b9',path:'~/Notes/Reading notes/shoup-the-high-cost-of-free-parking.md'},
    today:{k:'today',t:'Today',u:'#/today'},inbox:{k:'inbox',t:'Inbox',u:'#/inbox'},pinned:{k:'folder',t:'Pinned',u:'#/pinned'},
    'f:Essays':{k:'folder',t:'Essays',u:'#/f/2b81d0c4'},'f:Reading notes':{k:'folder',t:'Reading notes',u:'#/f/90aa13e7'},'f:Life admin':{k:'folder',t:'Life admin',u:'#/f/5d02c6f1'},'f:Journal':{k:'folder',t:'Journal',u:'#/f/e3b7a240'},
    graph:{k:'graph',t:'Graph',u:'#/graph'},trash:{k:'trash',t:'Trash',u:'#/trash'},settings:{k:'settings',t:'Settings',u:'#/settings/delu'}};
  var hist,at,held=false,timer=0;
  function esc(s){return String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;')}
  function cur(){return hist[at]}
  function pane(){return win.querySelector('.nv-stage>*')}
  function save(){var d=pane();if(d)cur().y=d.scrollTop}
  function name(i){return i>=0&&i<hist.length?P[hist[i].p].t:null}
  function go(p){if(!P[p]||p===cur().p)return;save();hist=hist.slice(0,at+1);hist.push({p:p,y:0});at++;draw(true)}
  function jump(i){if(i<0||i>=hist.length||i===at)return;save();at=i;draw(true)}
  function reset(){hist=[{p:'essay',y:0}];at=0;draw(false)}
  function btn(d,on){var word=d==='back'?'Back':'Forward',to=name(d==='back'?at-1:at+1);
    return '<button class="nv-b" data-nav="'+d+'" aria-label="'+word+'"'+(on?'':' disabled')+'>'+T[d]+'<span class="nv-tip" role="tooltip"><span class="tx">'+(to?word+' to <b>'+esc(to)+'</b>':word)+'</span><span class="kbd">'+(d==='back'?'⌘[':'⌘]')+'</span></span></button>'}
  function list(pl,key){var rows=NOTES.filter(function(n){return pl.k!=='folder'||key==='pinned'||n[1]===pl.t});if(key==='pinned')rows=rows.slice(0,2);if(key==='today'||key==='inbox')rows=rows.slice(key==='today'?0:5,key==='today'?3:7);
    return '<div class="nv-page"><h3>'+esc(pl.t)+'</h3><p class="intro">'+rows.length+(rows.length===1?' note.':' notes.')+' The first two open.</p><div class="nv-list"><div class="lh"><span>Note</span><span>In</span><span>Edited</span><span></span></div>'+rows.map(function(n){return '<div class="lr"'+(n[3]?' data-go="'+n[3]+'"':'')+'><span class="t">'+T.doc+'<span>'+esc(n[0])+'</span></span><span class="f">'+T.folder+esc(n[1])+'</span><span class="d">'+n[2]+'</span><span></span></div>'}).join('')+'</div></div>'}
  function draw(fade){var c=cur(),pl=P[c.p],set=pl.k==='settings',note=pl.k==='note';
    var nav='<span class="nv" role="group" aria-label="History">'+btn('back',at>0)+btn('fwd',at<hist.length-1)+'</span>';
    var crumb=set?'Settings '+T.chev+' <b>Delu</b>':note?esc(pl.f)+' '+T.chev+' <b>'+esc(pl.t)+'</b>':'<b>'+esc(pl.t)+'</b>';
    var body=note?T[c.p]:set?T.set:pl.k==='trash'?T.trash:pl.k==='graph'?'<div class="nv-page"><h3>Graph</h3><p class="intro">The Graph itself is drawn in mockup-ideas.html. Here it is a place to leave: try Esc, the Back arrow, or a note in the sidebar.</p></div>':list(pl,c.p);
    var bar='<header class="tb nv-tb">'+nav+'<div class="crumb">'+crumb+'</div><div class="tb-right">'+(note?T.right:'')+'</div></header><div class="nv-stage'+(fade?' is-in':'')+'">'+body+'</div>';
    win.style.gridTemplateColumns=set?'216px minmax(0,1fr)':'';
    win.innerHTML=set?T.setnav.split('{NAME}').join(esc(name(at-1)||'Notes'))+'<div class="set-main">'+bar+'</div>':T.side+'<div class="main">'+bar+'<footer class="st"><span class="path">'+esc(pl.path||('~/Notes'+(pl.k==='folder'?'/'+pl.t:'')))+'</span></footer></div>';
    var on=win.querySelector('.sb-item[data-go="'+c.p+'"]');if(on)on.classList.add('is-active');
    var d=pane();if(d)d.scrollTop=c.y;
    document.getElementById('pl-phone').textContent=name(at-1)||'Notes';
    document.getElementById('pl-url').textContent=pl.u;
    document.getElementById('pl-trail').innerHTML=hist.map(function(h,i){var q=P[h.p];return '<li class="'+(i===at?'is-here':i>at?'is-ahead':'')+'">'+T.kind[q.k]+'<span>'+esc(q.t)+'</span></li>'}).join('')}
  function closeMenu(){var m=win.querySelector('.nv-menu');if(m){m.remove();var b=win.querySelector('.nv-b.is-open');if(b)b.classList.remove('is-open');return true}return false}
  function openMenu(b){closeMenu();var back=b.getAttribute('data-nav')==='back',rows=[],i;
    if(back)for(i=at-1;i>=0&&rows.length<12;i--)rows.push(i);else for(i=at+1;i<hist.length&&rows.length<12;i++)rows.push(i);
    if(!rows.length)return;b.classList.add('is-open');
    b.parentNode.insertAdjacentHTML('beforeend','<div class="nv-menu'+(back?'':' is-fwd')+'" role="menu"><div class="mh">'+(back?'Back':'Forward')+'</div>'+rows.map(function(i,n){var q=P[hist[i].p];return '<div class="mr'+(n?'':' is-sel')+'" role="menuitem" data-i="'+i+'">'+T.kind[q.k]+'<span class="t">'+esc(q.t)+'</span>'+(q.f?'<span class="f">'+esc(q.f)+'</span>':'')+'</div>'}).join('')+'</div>')}
  win.addEventListener('click',function(e){var t=e.target,m=t.closest('.nv-menu .mr');
    if(m){held=false;jump(+m.getAttribute('data-i'));return}
    if(held){held=false;return}
    if(closeMenu()&&!t.closest('[data-nav],[data-go],a.wl'))return;
    var n=t.closest('[data-nav]');if(n){if(!n.disabled)jump(n.getAttribute('data-nav')==='back'?at-1:at+1);return}
    var a=t.closest('a.wl');if(a){e.preventDefault();var k=a.getAttribute('data-go');if(k)k=k.replace('note:','');else for(var p in P)if(P[p].t===a.textContent)k=p;if(k)go(k);return}
    var g=t.closest('[data-go]');if(g){go(g.getAttribute('data-go'));return}
    if(t.closest('.sb-foot .btn'))go('settings')});
  win.addEventListener('contextmenu',function(e){var b=e.target.closest('.nv-b');if(b){e.preventDefault();openMenu(b)}});
  win.addEventListener('pointerdown',function(e){var b=e.target.closest('.nv-b');if(!b||b.disabled||e.button)return;clearTimeout(timer);timer=setTimeout(function(){held=true;openMenu(b)},500)});
  ['pointerup','pointerleave'].forEach(function(ev){win.addEventListener(ev,function(){clearTimeout(timer)})});
  win.addEventListener('keydown',function(e){var mod=e.metaKey||e.ctrlKey;
    if(e.key==='Escape'){if(!closeMenu()&&/settings|graph|trash/.test(P[cur().p].k))jump(at-1)}
    else if((mod&&e.key==='[')||(e.altKey&&e.key==='ArrowLeft')){e.preventDefault();jump(at-1)}
    else if((mod&&e.key===']')||(e.altKey&&e.key==='ArrowRight')){e.preventDefault();jump(at+1)}});
  document.getElementById('pl-reduced').addEventListener('change',function(e){document.getElementById('nv-play').classList.toggle('is-reduced',e.target.checked)});
  document.getElementById('pl-reset').addEventListener('click',reset);
  reset();
  // ?play=y300,shoup,settings,back,menu drives it from the address, for a check without a pointer: a place key, back, fwd, menu, or y<pixels> to scroll
  var steps=(new URLSearchParams(location.search).get('play')||'').split(',').filter(Boolean);
  if(steps.length){document.body.classList.add('play-solo');steps.forEach(function(s){var d;if(s==='back')jump(at-1);else if(s==='fwd')jump(at+1);else if(s==='menu')openMenu(win.querySelector('.nv-b'));else if(/^y\\d+$/.test(s)){d=pane();if(d)d.scrollTop=+s.slice(1)}else go(s)});}
})();
`;

// ================= the page =================
const used = new Set(), have = new Set([...(baseSymbols + icons).matchAll(/<symbol id="([^"]+)"/g)].map(m => m[1]));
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
<title>Delupad — navigation mockup</title>
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Bricolage+Grotesque:opsz,wght@12..96,400..800&family=Newsreader:ital,opsz,wght@0,6..72,300..600;1,6..72,300..600&family=Geist+Mono:wght@400;500&display=swap" rel="stylesheet">
<style>
/* Companion to mockup.html, mockup-mobile.html and mockup-ideas.html: navigation (docs/spec/specs/navigation.md §11).
 * Tokens, atoms, desktop, device and graph classes are copied from mockup-ideas.html unchanged; everything after "navigation" is new.
 * Rules: DESIGN.md §10b and design/motion.md §4. Generated by design/mockup-navigation.build.mjs. */
${baseCss}
${css}
${playCss}
</style>
</head>
<body>
<svg width="0" height="0" style="position:absolute" aria-hidden="true"><defs>${baseSymbols}${icons}
</defs></svg>
<main class="board">
  <header class="board-head">
    <div>
      <h1 class="wordmark"><mark>delu</mark> pad</h1>
      <p class="lede">Navigation. Every window remembers where you have been. Two arrows go back and forward, and every way out of a page says where it goes.</p>
      <div class="board-tools"><button class="btn" id="flip">Flip every frame to dark</button><span style="color:var(--ink-3);font-size:13px">Design mockup, December 2026. ${frames.length} frames, spec §11.</span></div>
    </div>
    <ul class="voices" aria-label="The rules">
      <li><span class="v-sans">Arrows are history.</span><span>The bare pair steps through where you have been. It never names a level.</span></li>
      <li><span class="v-sans">A chevron has a name.</span><span>“‹ Parking reform”, “‹ Settings”, “Essays › Title”. A chevron always sits beside the word it leads to.</span></li>
      <li><span class="v-sans">Close is Back.</span><span>The exit row, Esc, ⌘W and the Back arrow are one step, to one place.</span></li>
    </ul>
  </header>
  <div class="sizes">
    <div><b>Desktop</b><code>1440 × 1100, wide class</code><br>The pair before the crumb. Settings has the exit row.</div>
    <div><b>Tablet</b><code>820 × 1180 and 1180 × 820</code><br>The pair after the sidebar button, 48 targets.</div>
    <div><b>Phone</b><code>390 × 844, compact</code><br>One chevron with the name of the place. No Forward button.</div>
    <div><b>Boards</b><code>1192 wide</code><br>Every state of one part, side by side.</div>
  </div>
${playFig}
${figs.map(figHtml).join('\n')}
</main>
<script>
(function(){
  var q=new URLSearchParams(location.search),shot=q.get('shot'),theme=q.get('theme');
  var frames=[].slice.call(document.querySelectorAll('.win,.dev,.nvb'));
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
const html = page();
for (const m of html.matchAll(/href="#([^"]+)"/g)) used.add(m[1]);
const missing = [...used].filter(x => !have.has(x) && !/^(\/|$)/.test(x));
if (missing.length) console.warn('icons with no symbol: ' + missing.join(' '));
fs.writeFileSync(REPO + '/design/mockup-navigation.html', html);
console.log(frames.length + ' frames (+' + DARK.length + ' dark): ' + frames.map(f => f.id).join(' '));

// ================= render the frames to PNG (design/navigation/<frame id>.png, and <frame id>-dark.png for the DARK list) =================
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
    // window = frame + bezel + 48; desktop and phone at 2x, tablets at 1.5x. Boards and the two smaller windows are shot large and trimmed to their own size.
    const SIZE = { desktop: [1488, 1148, 2], phone: [458, 912, 2], tablet: [896, 1256, 1.5], tabletl: [1256, 896, 1.5], crop: [1240, 3400, 1.5], wcrop: [1240, 900, 2] };
    const chrome = findChrome(), out = process.env.NAV_OUT || REPO + '/design/navigation';
    fs.mkdirSync(out, { recursive: true });
    let magick = true;
    const shoot = (f, theme) => {
      const name = f.id + (theme ? '-' + theme : '');
      if (only && !only.includes(name)) return;
      const [w, h, k] = SIZE[f.kind], png = `${out}/${name}.png`;
      execFileSync(chrome, ['--headless', '--hide-scrollbars', `--force-device-scale-factor=${k}`, `--window-size=${w},${h}`, '--virtual-time-budget=6000', `--screenshot=${png}`, `file://${REPO}/design/mockup-navigation.html?shot=${f.id}${theme ? '&theme=' + theme : ''}`], { stdio: 'ignore' });
      if (magick) try {
        if (f.kind === 'crop' || f.kind === 'wcrop') { const bg = execFileSync('magick', [png, '-format', '%[pixel:p{0,0}]', 'info:']).toString().trim();
          execFileSync('magick', [png, '-trim', '+repage', '-bordercolor', bg, '-border', String(24 * k), png], { stdio: 'ignore' }); }
        // 256-colour palette, to keep the folder small
        execFileSync('magick', [png, '+dither', '-colors', '256', '-define', 'png:compression-level=9', 'PNG8:' + png], { stdio: 'ignore' });
      } catch { magick = false; console.warn('magick not found: PNGs left as full colour, boards untrimmed'); }
      console.log('shot: ' + name);
    };
    for (const f of frames) { shoot(f); if (DARK.includes(f.id)) shoot(f, 'dark'); }
  }
}
