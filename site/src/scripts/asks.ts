// Meet Delu: one question at a time, as in the app, played like a short story. Each step: the
// card arrives level with its underline, there is time to read the question, your reply lands
// like a conversation, a beat, Delu answers, then time to read it.
//   read        100 ms a word of label, quote and question, at least 1 s, at most 1.8 s
//   your reply  right after the read, fading up over 240 ms
//   Delu        450 ms plus 80 ms a word of your reply after that, fading up over 240 ms
//   hold        180 ms a word of Delu's answer plus 0.8 s, then the next unseen kind
// A kind plays its sequence the first time it opens (tab, Next, underline or swipe); once it has
// finished it is seen for this visit (memory only) and opens finished. Pause, pointer and focus
// hold the advance. Off screen nothing moves. With reduced motion every kind opens finished and
// the bars are plain tabs. With no script the first kind shows, finished (global.css).
//
// Reduced-motion fault, fixed here and in global.css: the 1 ms reduced-motion transition used to
// leave the thread parts hidden while measure() ran, so the card surface was sized without them
// for about 0.3 s (the 300 ms re-measure) and its white background shrank away at each switch.
// In reduced motion the thread is always visible (!important in CSS) and the card carries no
// transitions, so the first measure is the right one and the surface never moves.

const asks = document.querySelector<HTMLElement>("[data-asks]");
const asksBar = asks?.querySelector<HTMLElement>("[data-asks-bar]");

if (asks && asksBar) {
  const panel = asks.querySelector<HTMLElement>("[data-asks-panel]")!;
  const tabs = Array.from(asks.querySelectorAll<HTMLButtonElement>("[role=tab]"));
  const cards = Array.from(asks.querySelectorAll<HTMLElement>("[data-note]"));
  const links = Array.from(document.querySelectorAll<HTMLAnchorElement>("a.u[data-u]"));
  const paras = Array.from(document.querySelectorAll<HTMLElement>("[data-para]"));
  const play = asks.querySelector<HTMLButtonElement>("[data-play]")!;
  const next = asks.querySelector<HTMLButtonElement>("[data-next]")!;
  const pos = asks.querySelector<HTMLElement>("[data-asks-pos]");
  const tablist = asks.querySelector<HTMLElement>("[role=tablist]")!;
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const beside = matchMedia("(min-width: 60em)");
  const wordCount = (el: Element | null | undefined) => (el?.textContent ?? "").trim().split(/\s+/).filter(Boolean).length;
  const clamp = (lo: number, v: number, hi: number) => Math.max(lo, Math.min(hi, v));

  const plan = cards.map((card) => {
    const read = clamp(1000, 100 * (wordCount(card.querySelector(".note__kind")) + wordCount(card.querySelector(".note__quote")) + wordCount(card.querySelector(".note__q"))), 1800);
    const you = card.querySelector(".thread__you p:last-child");
    const them = card.querySelector(".thread__them p:last-child");
    const youAt = read;
    const deluAt = youAt + 240 + 450 + 80 * wordCount(you);
    const end = deluAt + 240 + 180 * wordCount(them) + 800;
    return { youAt, deluAt, end, thread: card.querySelector<HTMLElement>("[data-thread]") };
  });

  asks.classList.add("is-stepper");
  asks.closest("[data-scene]")?.classList.add("has-player");
  if (still) asks.classList.add("is-still");
  asksBar.hidden = false;
  cards.forEach((card, i) => {
    card.setAttribute("role", "tabpanel");
    card.setAttribute("aria-labelledby", `t-${i}`);
    card.removeAttribute("aria-label");
  });

  let at = 0;
  let t = 0;
  let wanted = !still;
  const seen = new Set<number>();
  let dwell = 0;
  const held = { hover: false, focus: false, away: true, intro: !("asksReady" in document.documentElement.dataset) };
  const motionOn = () => document.documentElement.classList.contains("motion");
  document.addEventListener("delu:asks-ready", () => { held.intro = false; maybeStart(); kick(); }, { once: true });

  const notesBox = asks.querySelector<HTMLElement>("[data-notes]")!;
  let surfaceT = 0;
  // Two columns: the card's surface fits what is on it (--card-h on the card); the box always
  // holds the tallest kind, so nothing below moves. One column: the surfaces keep that height
  // too, so the tabs and Next stay under the finger. Only custom properties are set.
  // Sizes are all read first, then written: one layout. Each of these two only reads and hands
  // back its write.
  const sizeCard = () => {
    const card = cards[at];
    if (!card || !beside.matches) return () => {};
    const parts = Array.from(card.querySelectorAll<HTMLElement>(".note__kind, .note__quote, .note__q, .thread__you, .thread__them"))
      .filter((el) => still || getComputedStyle(el).visibility !== "hidden");
    const bottom = Math.max(...parts.map((el) => el.getBoundingClientRect().bottom));
    const pad = parseFloat(getComputedStyle(card).paddingBottom) || 0;
    const height = Math.round(bottom - card.getBoundingClientRect().top + pad);
    return () => card.style.setProperty("--card-h", `${height}px`);
  };
  // Wide screens: the card slides to sit level with its underline, clamped inside the column.
  const sizePlace = () => {
    if (!beside.matches) return () => { panel.style.removeProperty("--y"); };
    const link = links.find((l) => Number(l.dataset.u) === at);
    if (!link) return () => {};
    const head = asksBar.offsetHeight + 8;
    const room = asks.clientHeight - head - (cards[at]?.offsetHeight ?? 0);
    const y = link.getBoundingClientRect().top - asks.getBoundingClientRect().top - head;
    return () => panel.style.setProperty("--y", `${Math.round(Math.max(0, Math.min(room, y)))}px`);
  };
  const fit = () => [sizeCard(), sizePlace()].forEach((write) => write());
  // Loading, fonts and resizes ask together: one fit, after layout.
  let queued = false;
  let laid = false;
  const settle = () => {
    if (queued) return;
    queued = true;
    // Reduced motion asks for no frame at all.
    (still ? queueMicrotask : requestAnimationFrame)(() => { queued = false; laid = true; fit(); });
  };
  // The question or the thread changed. The thread's parts slide in, so measure once more after.
  const changed = () => {
    if (!laid) return settle();
    fit();
    window.clearTimeout(surfaceT);
    if (!still) surfaceT = window.setTimeout(() => sizeCard()(), 300);
  };

  const paint = () => {
    const step = plan[at]!;
    const phase = t >= step.deluAt ? 2 : t >= step.youAt ? 1 : 0;
    if (step.thread && Number(step.thread.dataset.phase ?? -1) !== phase) {
      const th = step.thread;
      th.dataset.phase = String(phase);
      th.classList.toggle("is-you", phase >= 1);
      th.classList.toggle("is-delu", phase >= 2);
      changed();
    }
    tabs.forEach((tab, n) => tab.style.setProperty("--p", seen.has(n) ? "1" : n === at ? String(Math.min(1, t / step.end)) : "0"));
  };

  const open = (i: number, how: { user?: boolean; focus?: "tab" | "card" } = {}) => {
    at = (i + cards.length) % cards.length;
    if (still || !wanted) seen.add(at);
    t = seen.has(at) ? plan[at]!.end : 0;
    tabs.forEach((tab, n) => {
      const on = n === at;
      tab.setAttribute("aria-selected", String(on));
      tab.tabIndex = on ? 0 : -1;
    });
    cards.forEach((c, n) => {
      const on = n === at;
      c.classList.toggle("is-active", on);
      c.inert = !on;
    });
    links.forEach((l) => l.classList.toggle("is-on", Number(l.dataset.u) === at));
    if (pos) pos.textContent = `${at + 1} of ${cards.length}`;
    // Phones: only the paragraph holding the open underline shows, so the card sits under it.
    const link = links.find((l) => Number(l.dataset.u) === at);
    paras.forEach((p) => p.classList.toggle("is-shown", !!link && p.contains(link)));
    plan.forEach((p, n) => {
      if (n !== at && p.thread) {
        p.thread.classList.remove("is-you", "is-delu");
        delete p.thread.dataset.phase;
      }
    });
    // The pad by the draft peeks at each new question (motion.ts owns the peek; no script, no peek).
    if (!still) document.dispatchEvent(new Event("delu:question"));
    paint();
    changed();
    if (how.focus === "tab") tabs[at]?.focus();
    if (how.focus === "card") cards[at]?.focus({ preventScroll: true });
    kick();
    if (how.user) {
      touched = true;
      dwell = performance.now() + 2500;
      const card = cards[at]!;
      card.classList.remove("is-pulse");
      void card.offsetWidth;
      card.classList.add("is-pulse");
      window.setTimeout(() => card.classList.remove("is-pulse"), 1400);
    }
  };
  const show = (i: number, how: { user?: boolean; focus?: "tab" | "card" } = {}) => open(i, how);

  const setWanted = (on: boolean) => {
    wanted = on;
    asks.classList.toggle("is-paused", !on);
    play.setAttribute("aria-label", on ? "Pause" : "Play");
    // The label says what a press does, and is read before the press is handled (clicks.ts).
    play.dataset.evLabel = on ? "pause" : "play";
    if (!on) { t = plan[at]!.end; seen.add(at); }
    touched = true;
    paint();
    kick();
  };

  let last = 0;
  let raf = 0;
  let started = false;
  let touched = false;
  const live = () => wanted && !held.away && !(held.intro && motionOn());
  const kick = () => { if (!raf && started && live()) { last = performance.now(); raf = requestAnimationFrame(tick); } };
  const maybeStart = () => {
    if (started || still || held.away || (held.intro && motionOn())) return;
    started = true;
    if (!touched) { seen.clear(); show(0); }
    kick();
  };
  const tick = (now: number) => {
    raf = 0;
    if (!live()) return;
    const dt = Math.min(100, now - last);
    last = now;
    const step = plan[at]!;
    let again = true;
    if (t < step.end) {
      t = Math.min(step.end, t + dt);
      if (t >= step.end) seen.add(at);
      paint();
    } else if (seen.size >= cards.length || held.hover || held.focus) {
      again = false;
    } else if (now > dwell) {
      const nextUnseen = [1, 2, 3, 4].map((d) => (at + d) % cards.length).find((n) => !seen.has(n));
      if (nextUnseen !== undefined) show(nextUnseen);
    }
    if (again) raf = requestAnimationFrame(tick);
  };

  tabs.forEach((tab, n) => tab.addEventListener("click", () => show(n, { user: true })));
  tablist.addEventListener("keydown", (e) => {
    const k = (e as KeyboardEvent).key;
    if (k === "ArrowRight" || k === "ArrowDown") { e.preventDefault(); skip("tab"); return; }
    const to = k === "ArrowLeft" || k === "ArrowUp" ? at - 1 : k === "Home" ? 0 : k === "End" ? cards.length - 1 : null;
    if (to === null) return;
    e.preventDefault();
    show(to, { user: true, focus: "tab" });
  });
  links.forEach((link) => link.addEventListener("click", (e) => {
    e.preventDefault();
    touched = true;
    show(Number(link.dataset.u), { user: true, focus: "card" });
    panel.scrollIntoView({ behavior: still ? "auto" : "smooth", block: "nearest" });
  }));
  const skip = (focus?: "tab") => {
    touched = true;
    t = plan[at]!.end;
    seen.add(at);
    show(at + 1, focus ? { focus } : {});
  };
  next.addEventListener("click", () => skip());

  if (still) {
    play.hidden = true;
  } else {
    play.addEventListener("click", () => setWanted(!wanted));
    notesBox.addEventListener("pointerenter", (e) => { if ((e as PointerEvent).pointerType === "mouse") held.hover = true; });
    notesBox.addEventListener("pointerleave", () => { held.hover = false; kick(); });
    const holds = (n: EventTarget | null) => n instanceof Node && (notesBox.contains(n) || tablist.contains(n));
    asks.addEventListener("focusin", (e) => { held.focus = holds(e.target); });
    asks.addEventListener("focusout", (e) => { if (!holds((e as FocusEvent).relatedTarget)) { held.focus = false; kick(); } });
    if ("IntersectionObserver" in window) {
      new IntersectionObserver((entries) => {
        for (const e of entries) {
          const r = e.boundingClientRect;
          const h = r.height;
          const vh = e.rootBounds?.height ?? innerHeight;
          held.away = !e.isIntersecting || Math.min(r.top + h, vh) - Math.max(r.top, 0) < Math.min(h, vh) * 0.5;
        }
        maybeStart();
        kick();
      }, { threshold: Array.from({ length: 41 }, (_, i) => i / 40) }).observe(panel);
    } else {
      held.away = false;
      maybeStart();
    }
    addEventListener("pageshow", (e) => {
      if (!(e as PageTransitionEvent).persisted) return;
      started = false;
      touched = false;
      seen.clear();
      show(0);
      maybeStart();
    });
  }

  // Phones: a swipe across the card steps between kinds.
  let sx = 0;
  let sy = 0;
  let sid = -1;
  notesBox.addEventListener("pointerdown", (e) => { if (e.pointerType === "mouse") return; sx = e.clientX; sy = e.clientY; sid = e.pointerId; });
  notesBox.addEventListener("pointerup", (e) => {
    if (e.pointerId !== sid) return;
    sid = -1;
    const dx = e.clientX - sx;
    const dy = e.clientY - sy;
    if (Math.abs(dx) > 40 && Math.abs(dx) > Math.abs(dy) * 1.5) show(at + (dx < 0 ? 1 : -1), { user: true });
  });

  show(0);
  let lastW = 0;
  new ResizeObserver(([e]) => {
    const w = Math.round(e!.contentRect.width);
    if (w !== lastW) { lastW = w; settle(); }
  }).observe(notesBox);
  addEventListener("resize", settle, { passive: true });
  document.fonts?.ready.then(settle);
  document.fonts?.addEventListener("loadingdone", settle);
  addEventListener("load", settle);
  settle();
}
