// The small Delupad in "What can I do without AI?": find a note (⌘K), open one, tick a
// to-do, write a line, link two notes with @, tag with #, drag a note on its map, and put
// one of three questions in the open note to see it found elsewhere. Everything updates
// the file view below ("Where do my notes live?"), which shows the same open note as
// plain Markdown with the visitor's own additions highlighted.
//
// The page renders the opening state (bench-data.ts); this script takes over from there.
// State changes are instant; the small responses play on top (a note settling in, a tick
// popping, a fresh line drawing, two questions sliding together). A visitor's own action
// always interrupts: nothing here is queued or delayed. With reduced motion the responses
// are still: the state simply changes.
import {
  ASK_AT_START, ASKED_AT_START, OPEN_AT_START, PAIRS, bodyHtml, esc, linksOf, linesHtml,
  nodesHtml, noteText, pairHtml, rawHtml, startNotes, treeHtml,
  type AskKey, type Asked, type BenchNote,
} from "../bench-data";

const bench = document.querySelector<HTMLElement>("[data-bench]");

if (bench) {
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const el = <T extends HTMLElement = HTMLElement>(k: string) => bench.querySelector<T>(`[data-b-${k}]`)!;
  const find = bench.querySelector<HTMLInputElement>("#b-find")!;
  const hits = bench.querySelector<HTMLElement>("#b-hits")!;
  const inp = bench.querySelector<HTMLInputElement>("#b-in")!;
  const pick = bench.querySelector<HTMLElement>("#b-pick")!;
  const say = (s: string) => { el("say").textContent = s; };

  const notes: Record<string, BenchNote> = startNotes();
  const names = Object.keys(notes);
  let open = OPEN_AT_START;
  let asked: Asked[] = [...ASKED_AT_START];
  let fresh = "";
  let touched = false;
  let hitOpts: string[] = [];
  let pickOpts: string[] = [];
  let hitSel = 0;
  let pickSel = 0;
  let dragged = false;

  const showRaw = () => {
    const raw = document.querySelector<HTMLElement>("[data-b-raw]");
    if (raw) raw.innerHTML = rawHtml(notes, open, inp.value);
    const tree = document.querySelector<HTMLElement>("[data-b-tree]");
    if (tree) tree.innerHTML = treeHtml(notes, open);
  };

  const fill = (name: string) => {
    el("title").textContent = name;
    el("tags").innerHTML = notes[name]!.tags.map((t) => `<span>#${esc(t)}</span>`).join("");
    el("body").innerHTML = bodyHtml(notes, name);
    const back = names.filter((x) => x !== name && linksOf(notes, x).includes(name));
    el("back").innerHTML = back.length
      ? `<b>Linked here</b>${back.map((x) => `<button type="button" data-go="${esc(x)}">${esc(x)}</button>`).join("")}`
      : "";
  };

  const drawNote = (animate = false) => {
    fill(open);
    const body = el("body");
    if (animate && !still) {
      body.classList.remove("is-new");
      void body.offsetWidth;
      body.classList.add("is-new");
    }
    showRaw();
    bench.querySelectorAll<HTMLButtonElement>("[data-ask]").forEach((c) => {
      const k = c.dataset.ask as AskKey;
      c.setAttribute("aria-pressed", String(asked.length > 0 && asked[asked.length - 1]!.k === k));
    });
  };

  const drawMap = () => {
    el("lines").innerHTML = linesHtml(notes, asked, fresh);
    el("nodes").innerHTML = nodesHtml(notes, asked, open);
  };

  // Notes differ in length. Beside the map the card keeps the height of the longest, so opening
  // another one moves nothing. In one column that height would be a hole above the map, so the
  // card is as tall as its note, and `keep` holds the map still under the finger.
  const card = bench.querySelector<HTMLElement>(".bench__note")!;
  const map = bench.querySelector<HTMLElement>(".bench__map")!;
  const columns = matchMedia("(min-width: 60em)");
  const reserve = () => {
    card.style.minHeight = "";
    if (!columns.matches) return;
    card.style.alignSelf = "start";
    const tall = Math.max(...names.map((name) => { fill(name); return card.getBoundingClientRect().height; }));
    card.style.alignSelf = "";
    card.style.minHeight = `${Math.ceil(tall)}px`;
    fill(open);
  };

  const keep = (anchor: HTMLElement, change: () => void) => {
    const root = document.documentElement;
    root.style.overflowAnchor = "none"; // or the browser's own anchoring moves it a second time
    const top = anchor.getBoundingClientRect().top;
    change();
    scrollBy({ top: anchor.getBoundingClientRect().top - top, behavior: "instant" });
    requestAnimationFrame(() => { root.style.overflowAnchor = ""; });
  };

  const draw = (animate = false) => { drawNote(animate); drawMap(); };
  const closeAll = () => {
    hits.hidden = true;
    pick.hidden = true;
    find.setAttribute("aria-expanded", "false");
    inp.setAttribute("aria-expanded", "false");
    find.removeAttribute("aria-activedescendant");
    inp.removeAttribute("aria-activedescendant");
  };

  const go = (name: string) => {
    open = name;
    fresh = "";
    inp.value = "";
    closeAll();
    draw(true);
    say(`Opened ${name}`);
  };

  const ask = (k: AskKey) => {
    touched = true;
    const p = PAIRS[k];
    if (open === p[2]) open = OPEN_AT_START;
    asked = asked.filter((q) => {
      if (q.k === k) notes[q.n]!.b = notes[q.n]!.b.filter((b) => b.t !== p[0]);
      return q.k !== k;
    });
    asked.push({ n: open, k });
    notes[open]!.b.push({ t: p[0], mine: true });
    fresh = [open, p[2]].sort().join("|");
    draw(true);
    el("pair").innerHTML = pairHtml(k, open);
    say(`Asked before. Found in ${p[2]}`);
  };

  // Finding a note: letters in, matching notes light up under the box.
  const highlight = (s: string, v: string) => {
    const i = s.toLowerCase().indexOf(v);
    if (i < 0) return esc(s);
    return `${esc(s.slice(0, i))}<mark>${esc(s.slice(i, i + v.length))}</mark>${esc(s.slice(i + v.length))}`;
  };
  const search = () => {
    const v = find.value.trim().toLowerCase();
    if (!v) { closeAll(); return; }
    const found = names.map((n) => {
      const inTitle = n.toLowerCase().includes(v);
      const snip = noteText(notes, n).find((x) => x.toLowerCase().includes(v));
      return inTitle || snip ? { n, inTitle, snip } : null;
    }).filter((x): x is NonNullable<typeof x> => x !== null)
      .sort((a, b) => Number(b.inTitle) - Number(a.inTitle)).slice(0, 5);
    hitOpts = found.map((x) => x.n);
    hitSel = 0;
    hits.innerHTML = found.length
      ? found.map((x, i) => `<li role="option" id="bh${i}" data-i="${i}"><b>${highlight(x.n, v)}</b>${x.snip ? `<span>${highlight(x.snip, v)}</span>` : ""}</li>`).join("")
      : "<li>No note has that word.</li>";
    hits.hidden = false;
    find.setAttribute("aria-expanded", "true");
    light(hits, find, hitSel);
  };

  // Writing in the open note: @ lists notes to link, # lists tags to add.
  interface Trig { k: "@" | "#"; f: string; head: string }
  const trig = (): Trig | null => {
    const m = /(^|\s)([@#])([^@#]*)$/.exec(inp.value);
    return m ? { k: m[2] as "@" | "#", f: (m[3] ?? "").trim().toLowerCase(), head: inp.value.slice(0, m.index + m[1]!.length).trim() } : null;
  };
  const list = () => {
    const t = trig();
    if (!t) { closeAll(); return; }
    const all = t.k === "@"
      ? names.filter((n) => n !== open)
      : ["home", "running", "winter"].filter((x) => !notes[open]!.tags.includes(x));
    pickOpts = all.filter((n) => n.toLowerCase().includes(t.f)).slice(0, 4);
    if (!pickOpts.length) { closeAll(); return; }
    pickSel = 0;
    const icon = t.k === "@"
      ? '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true"><path d="M4 2h5.500L12 4.500V14H4Z"/></svg>'
      : "<b>#</b>";
    pick.innerHTML = `<div class="pick__head"><span>${t.k === "@" ? "Link to a note" : "Add a tag"}</span></div>`
      + pickOpts.map((n, i) => `<div class="pick__row" role="option" id="bp${i}" data-i="${i}">${icon}<span>${esc(n)}</span></div>`).join("");
    pick.hidden = false;
    inp.setAttribute("aria-expanded", "true");
    light(pick, inp, pickSel);
  };
  const take = (i: number) => {
    const t = trig();
    const v = pickOpts[i];
    if (!t || !v) return;
    inp.value = "";
    if (t.k === "@") {
      notes[open]!.b.push({ t: t.head, l: v, mine: true });
      fresh = [open, v].sort().join("|");
      say(`Linked to ${v}`);
    } else {
      if (t.head) notes[open]!.b.push({ t: t.head, mine: true });
      notes[open]!.tags.push(v);
      notes[open]!.mineTag = v;
      say(`Tagged ${v}`);
    }
    closeAll();
    draw(true);
  };

  const light = (box: HTMLElement, input: HTMLInputElement, sel: number) => {
    box.querySelectorAll<HTMLElement>("[role=option]").forEach((r, i) => {
      r.setAttribute("aria-selected", String(i === sel));
      if (i === sel) input.setAttribute("aria-activedescendant", r.id);
    });
  };

  const wireKeys = (box: HTMLElement, input: HTMLInputElement, opts: () => string[], getSel: () => number, setSel: (n: number) => void, choose: (i: number) => void, plain?: () => void) => {
    input.addEventListener("keydown", (e) => {
      if (e.isComposing) return;
      const list = opts();
      if (!box.hidden && list.length && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
        e.preventDefault();
        setSel((getSel() + (e.key === "ArrowDown" ? 1 : list.length - 1)) % list.length);
        light(box, input, getSel());
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (!box.hidden && list.length) choose(getSel());
        else plain?.();
      } else if (e.key === "Escape") {
        closeAll();
      }
    });
    box.addEventListener("mousedown", (e) => e.preventDefault());
    box.addEventListener("click", (e) => {
      const r = (e.target as Element).closest<HTMLElement>("[data-i]");
      if (r) choose(Number(r.dataset.i));
    });
    input.addEventListener("blur", closeAll);
  };
  wireKeys(hits, find, () => hitOpts, () => hitSel, (n) => { hitSel = n; }, (i) => {
    const name = hitOpts[i];
    find.value = "";
    if (name) go(name);
  });
  wireKeys(pick, inp, () => pickOpts, () => pickSel, (n) => { pickSel = n; }, take, () => {
    const v = inp.value.trim();
    if (!v) return;
    notes[open]!.b.push({ t: v, mine: true });
    inp.value = "";
    drawNote(true);
  });

  find.addEventListener("input", search);
  find.addEventListener("focus", search);
  inp.addEventListener("input", () => { list(); showRaw(); });

  bench.addEventListener("pointerdown", () => { touched = true; });
  bench.addEventListener("focusin", () => { touched = true; });
  bench.addEventListener("click", (e) => {
    const target = e.target as Element;
    const askBtn = target.closest<HTMLElement>("[data-ask]");
    // The question goes into the note above, which may grow a line: the chip stays where it is.
    if (askBtn) { keep(askBtn, () => ask(askBtn.dataset.ask as AskKey)); return; }
    const goBtn = target.closest<HTMLElement>("[data-go]");
    if (!goBtn) return;
    if (dragged) { dragged = false; return; }
    const wasNode = goBtn.classList.contains("node");
    const from = open;
    const wasBack = !wasNode && Boolean(goBtn.closest("[data-b-back]"));
    if (wasNode) keep(map, () => go(goBtn.dataset.go!));
    else go(goBtn.dataset.go!);
    // Opening a note redraws the body and the Linked here row, destroying the button that
    // had focus. Put focus back on the same kind of control in the new note: the matching
    // cite or back-link when there is one, else the current note on the map.
    let restore: HTMLElement | null = null;
    if (wasNode) {
      restore = bench.querySelector<HTMLElement>(".node[aria-current='true']");
    } else {
      const pool = wasBack ? el("back") : el("body");
      restore = pool.querySelector<HTMLElement>(`[data-go="${CSS.escape(from)}"]`);
      restore ??= bench.querySelector<HTMLElement>(".node[aria-current='true']");
    }
    restore?.focus({ preventScroll: true });
  });
  bench.addEventListener("change", (e) => {
    const input = e.target as HTMLInputElement;
    if (!input.dataset.td) return;
    const block = notes[open]!.b[Number(input.dataset.td)];
    if (block) block.d = input.checked;
    showRaw();
  });
  addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      find.focus();
    }
  });

  // The map: pointing at a note nudges its neighbours, dragging a note with the mouse moves it
  // (and its lines). Keyboard and touch keep the button behaviour: choose a note to open it. A
  // finger that lands on a note is usually scrolling the page, so it never drags.
  const nudge = (node: HTMLElement) => {
    if (still) return;
    const x = notes[node.dataset.go ?? ""]?.x;
    const y = notes[node.dataset.go ?? ""]?.y;
    if (x === undefined || y === undefined) return;
    bench.querySelectorAll<HTMLElement>(".node").forEach((other) => {
      if (other === node) return;
      const o = notes[other.dataset.go ?? ""]!;
      const near = Math.hypot(o.x - x, o.y - y) < 34;
      const dot = other.querySelector("i");
      dot?.animate(
        [{ transform: "scale(1)" }, { transform: near ? "scale(1.35)" : "scale(1.12)" }, { transform: "scale(1)" }],
        { duration: 420, easing: "cubic-bezier(.16, 1, .3, 1)" },
      );
    });
  };
  let dragName: string | null = null;
  let dragMoved = false;
  let startX = 0;
  let startY = 0;
  bench.addEventListener("pointerover", (e) => {
    const node = (e.target as Element).closest<HTMLElement>(".node");
    if (node && !dragName) nudge(node);
  });
  bench.addEventListener("pointerdown", (e) => {
    const node = (e.target as Element).closest<HTMLElement>(".node");
    if (!node || e.pointerType !== "mouse" || e.button !== 0) return;
    dragName = node.dataset.go ?? null;
    dragMoved = false;
    startX = e.clientX;
    startY = e.clientY;
    node.setPointerCapture?.(e.pointerId);
  });
  bench.addEventListener("pointermove", (e) => {
    if (!dragName) return;
    if (!dragMoved && Math.hypot(e.clientX - startX, e.clientY - startY) < 5) return;
    dragMoved = true;
    const node = bench.querySelector<HTMLElement>(`.node[data-go="${CSS.escape(dragName)}"]`);
    if (!node) return;
    const r = map.getBoundingClientRect();
    const note = notes[dragName]!;
    // The name hangs under its dot: both stay inside the map.
    const name = node.querySelector("span")!.getBoundingClientRect();
    const side = name.width / 2 + 4;
    const under = name.bottom - (r.top + (note.y / 100) * r.height) + 4;
    const within = (at: number, from: number, to: number, size: number) => (Math.min(size - to, Math.max(from, at)) / size) * 100;
    note.x = within(e.clientX - r.left, side, side, r.width);
    note.y = within(e.clientY - r.top, 16, under, r.height);
    node.style.left = `${note.x}%`;
    node.style.top = `${note.y}%`;
    el("lines").innerHTML = linesHtml(notes, asked, fresh);
  });
  const endDrag = (e: PointerEvent) => {
    if (!dragName) return;
    // A plain click (no drag): leave the node alone. Redrawing the map here would replace
    // the node under the pointer and swallow the click that follows.
    const wasDrag = dragMoved;
    dragged = wasDrag;
    dragName = null;
    dragMoved = false;
    if (wasDrag) drawMap();
    const node = e.target as Element;
    if (node.hasPointerCapture?.(e.pointerId)) node.releasePointerCapture(e.pointerId);
  };
  bench.addEventListener("pointerup", endDrag);
  bench.addEventListener("pointercancel", endDrag);

  // The page already renders the found pair (so it is there with no script, at its final
  // height). When the section first comes into view untouched, the two questions slide
  // together. The same words are not written again: the pair is a live region, and a screen
  // reader would read it out a second time. Another open note does change the words.
  const pairBox = el("pair");
  const showPair = () => {
    const two = pairBox.querySelector<HTMLElement>(".twoq");
    if (open !== OPEN_AT_START || !two) { pairBox.innerHTML = pairHtml(ASK_AT_START, open); return; }
    two.classList.remove("is-new");
    void two.offsetWidth;
    two.classList.add("is-new");
  };
  if (still) {
    // Nothing moves: the pair is as the page rendered it.
  } else if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver((entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        io.disconnect();
        window.setTimeout(() => { if (!touched) showPair(); }, 900);
      }
    }, { threshold: 0.4 });
    const askedEl = bench.querySelector<HTMLElement>(".bench__asked");
    if (askedEl) io.observe(askedEl);
  }

  draw();
  // Once, when the fonts are in (before motion.ts, which waits for the same, measures the page),
  // and again only if the width changes.
  let width = 0;
  const resized = new ResizeObserver(([entry]) => {
    const now = Math.round(entry!.contentRect.width);
    if (now !== width) { width = now; reserve(); }
  });
  void document.fonts.ready.then(() => {
    width = Math.round(bench.getBoundingClientRect().width);
    reserve();
    resized.observe(bench);
  });
}
