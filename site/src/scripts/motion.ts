// Scroll motion for the Delupad page. Everything here is an extra: with no script, or with
// reduced motion, the page is already complete and still (see the inline script in Base.astro,
// which only adds the .motion class the starting states below hang off).
//
// GSAP 3.13 made every plugin free (https://gsap.com/blog/3-13), DrawSVG and SplitText
// included, but this page imports only what it uses: gsap core and ScrollTrigger. The drawn
// lines use pathLength="1" plus stroke-dashoffset, and the underlines are word spans from the
// server, so the heavier plugins would buy nothing here (DESIGN.md records the sizes).
//
// Playful, never pushy: transform, opacity and stroke only; nothing loops at rest; a scene
// plays once (the pinned Graph is the one scrubbed exception, and its buttons seek within the
// pin, so a visitor's own choice always wins over the scroll). Small things may overshoot
// (notes dropping in, a tick, the pad); panels and text never do. Reduced motion: this file
// adds no scenes at all, only the Graph buttons' plain switching.
import { gsap } from "gsap";
import { ScrollTrigger } from "gsap/ScrollTrigger";

gsap.registerPlugin(ScrollTrigger);

declare global {
  interface Window { __motionGuard?: number }
}

const root = document.documentElement;
const all = <T extends Element>(sel: string, scope: ParentNode = document) => Array.from(scope.querySelectorAll<T>(sel));
const EASE = "expo.out"; // the page's --ease-out
const motionOn = root.classList.contains("motion");

// The nav gains its rule once the page has moved.
const nav = document.querySelector<HTMLElement>("[data-nav]");
if (nav) {
  ScrollTrigger.create({ start: 12, end: "max", onToggle: (self) => nav.classList.toggle("is-stuck", self.isActive) });
}

// --- The pad's face, shared by the hero and its two later reactions (peek, then sleep). ---
// Eyes shut is the logo at rest. A peek opens them (the shut arcs flip), glances toward the
// question, and closes again in about a second, rate-limited like the app's own moments.
const faceOf = (scope: ParentNode) => ({
  eyes: scope.querySelector<SVGElement>(".logo__eyes"),
  mouth: scope.querySelector<SVGElement>(".logo__mouth"),
});
let lastPeek = 0;
let peeking = false;
const peekPad = (scope: ParentNode) => {
  const { eyes, mouth } = faceOf(scope);
  if (!eyes || peeking) return;
  const now = performance.now();
  if (now - lastPeek < 2500) return;
  const host = (eyes.closest("[data-pad-peek],[data-pad-sleep],.foot,.hero__pad") ?? scope) as HTMLElement;
  const r = host.getBoundingClientRect();
  if (r.bottom < 0 || r.top > innerHeight) return; // never perform off screen
  peeking = true;
  lastPeek = now;
  const tl = gsap.timeline({ onComplete: () => { peeking = false; gsap.set([eyes, mouth], { clearProps: "transform" }); } });
  tl.to(eyes, { scaleY: -1, duration: 0.28, ease: "power2.out" }, 0);
  if (mouth) tl.to(mouth, { scale: 0.72, duration: 0.28, ease: "power2.out" }, 0);
  tl.to(eyes, { x: 2.5, duration: 0.18, ease: "power1.inOut", yoyo: true, repeat: 1 }, 0.32);
  tl.to({}, { duration: 0.3 });
  tl.to(mouth ?? eyes, { scale: 1, duration: 0.3, ease: "power2.inOut" }, ">");
  tl.to(eyes, { scaleY: 1, x: 0, duration: 0.3, ease: "power2.inOut" }, "<");
};

// --- The Graph's two views. Wiring runs with or without motion (reduced motion gets plain
// switching); the pinned scene further down only takes over the buttons while it exists. ---
const graphFig = document.querySelector<HTMLElement>("[data-gx]");
let graphPin: ScrollTrigger | null = null;
let graphTouched = false;
const setGraphMode = (mode: "all" | "ten") => {
  if (!graphFig) return;
  graphFig.dataset.mode = mode;
  all<HTMLButtonElement>("[data-gx-btn]", graphFig).forEach((b) => {
    b.setAttribute("aria-pressed", String(b.dataset.gxBtn === mode));
  });
};
if (graphFig) {
  all<HTMLButtonElement>("[data-gx-btn]", graphFig).forEach((b) => {
    b.addEventListener("click", () => {
      graphTouched = true;
      const mode = b.dataset.gxBtn === "ten" ? "ten" : "all";
      if (graphPin) {
        // Seek within the pin: the scroll position is the timeline, so the choice and the
        // scene stay in step, and the next scroll takes over from exactly there.
        const p = mode === "ten" ? 0.66 : 0.05;
        window.scrollTo({ top: Math.round(graphPin.start + p * (graphPin.end - graphPin.start)), behavior: "auto" });
      } else {
        setGraphMode(mode);
      }
    });
  });
}

if (motionOn) {
  window.clearTimeout(window.__motionGuard);
  const mm = gsap.matchMedia();

  // The pad peeks at each new question (asks.ts says when), if it is on screen.
  document.addEventListener("delu:question", () => {
    const pad = document.querySelector("[data-pad-peek]");
    if (pad) peekPad(pad);
  });

  mm.add(
    {
      wide: "(min-width: 60em) and (min-height: 52em)",
      other: "(max-width: 59.99em), (max-height: 51.99em)",
    },
    (context) => {
      const wide = Boolean(context.conditions?.wide);

      // 1. Hero: text rises (it was never hidden), the mark draws, the sleeping pad tips in,
      // its corner folds down, and the z's arrive one by one. Once, on load.
      const heroBits = all<HTMLElement>("[data-hero]");
      if (heroBits.length) {
        const intro = gsap.timeline({ defaults: { ease: EASE } });
        intro
          .to(heroBits, { opacity: 1, y: 0, duration: 0.9, stagger: 0.09 }, 0)
          .to(".hero .mark", { "--d": 1, duration: 0.7 }, 0.35)
          .from(".hero__symbol", { rotate: -24, scale: 0.8, opacity: 0, duration: 0.9 }, 0.15)
          .from(".hero__symbol .logo__fold", { scaleY: 0, duration: 0.55, ease: "back.out(1.4)" }, 0.55)
          .to(".hero .zed", { opacity: 1, y: -6, duration: 0.6, stagger: 0.18 }, 0.9);
      }

      // 2. Meet Delu: the draft and the question card arrive; the underlines draw word by word
      // under the draft, once. Which question shows, and how the card follows its underline and
      // the thread lands, is the player's own work (asks.ts), the same with or without motion.
      const scene = document.querySelector<HTMLElement>("[data-scene]");
      const enter = all<HTMLElement>("[data-enter]", scene ?? document);
      if (scene && enter.length) {
        const card = enter.filter((el) => el.matches("[data-asks]"));
        const rest = enter.filter((el) => !el.matches("[data-asks]"));
        if (rest.length) {
          gsap.to(rest, { opacity: 1, y: 0, duration: 0.8, ease: EASE, stagger: 0.08, scrollTrigger: { trigger: scene, start: "top 80%", once: true } });
        }
        let readySent = false;
        const ready = () => {
          if (readySent) return;
          readySent = true;
          document.documentElement.dataset.asksReady = "";
          document.dispatchEvent(new Event("delu:asks-ready"));
        };
        if (card.length) {
          gsap.to(card, {
            opacity: 1, y: 0, duration: 0.8, ease: EASE, delay: 0.08,
            scrollTrigger: { trigger: card[0], start: "top 85%", once: true },
            onComplete: ready,
          });
        } else ready();
      }
      const draft = document.querySelector<HTMLElement>("[data-scene] .draft");
      if (draft) {
        gsap.to(all(".u .w", draft), {
          "--d": 1, duration: 0.2, stagger: 0.035, ease: "none",
          scrollTrigger: { trigger: draft, start: "top 78%", once: true },
        });
      }

      // 3. Does it write for me? The buttons Delupad does not have are struck out one by one.
      gsap.to("[data-strike]", {
        "--d": 1, duration: 0.4, stagger: 0.16, ease: EASE,
        scrollTrigger: { trigger: ".chips--gone", start: "top 72%", once: true },
      });

      // 4. The Graph, drawn. Notes drop in and settle with a small uneven bounce, links draw
      // themselves, the tension lines pull taut with their chips and end notes, then (wide
      // screens, inside the one pinned scene) only the tensions are left.
      if (graphFig) {
        graphFig.classList.add("in");
        // GSAP owns the stroke offsets from here; the stylesheet's own dash transition (the
        // no-motion-script draw) must not lag behind it.
        gsap.set(all(".gx__t1, .gx__t2, .gx__no", graphFig), { transition: "none" });
        const drawLinks = (tl: gsap.core.Timeline, svg: Element, at: number) => {
          const solid = all<SVGPathElement>(".gx__ln--l", svg);
          const tagged = all<SVGPathElement>(".gx__ln--tag", svg);
          tl.fromTo(solid, { strokeDasharray: 1, strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: 0.55, ease: "power2.out", stagger: 0.06 }, at);
          tl.from(tagged, { opacity: 0, duration: 0.4, stagger: 0.08 }, at + 0.25);
          return at + 0.25 + tagged.length * 0.08 + 0.4;
        };
        const dropNotes = (tl: gsap.core.Timeline, svg: Element, at: number) => {
          const bits = all(".gx__dot, .gx__name", svg);
          tl.from(bits, {
            opacity: 0, y: -16, duration: 0.5, ease: "back.out(1.8)",
            stagger: { each: 0.055 }, clearProps: "transform,opacity",
          }, at);
          tl.from(all(".gx__tile", svg), { opacity: 0, scale: 0, duration: 0.4, ease: "back.out(2.2)", stagger: 0.1, transformOrigin: "50% 50%", clearProps: "transform,opacity" }, at + 0.3);
          return at + 0.85;
        };
        const pullTensions = (tl: gsap.core.Timeline, svg: Element, at: number) => {
          const lines = all(".gx__t1, .gx__t2", svg);
          const chips = all(".gx__no", svg);
          const ends = all(".gx__dot.is-end", svg);
          tl.fromTo(lines, { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: 0.75, ease: "power2.inOut", stagger: 0.1 }, at);
          tl.from(chips, { opacity: 0, scale: 0, duration: 0.4, ease: "back.out(2.2)", transformOrigin: "50% 50%", stagger: 0.12, clearProps: "transform,opacity" }, at + 0.5);
          // Taut: the two end notes of each tension answer with one small pulse.
          tl.to(ends, { scale: 1.22, duration: 0.16, ease: "power2.out", yoyo: true, repeat: 1, transformOrigin: "50% 50%", stagger: 0.06, clearProps: "transform" }, at + 0.95);
          return at + 1.3;
        };

        if (wide) {
          const svg = graphFig.querySelector(".gx__svg--wide")!;
          // First the notes drop in and the links draw, as the section arrives (once, in
          // scroll time before the pin). Only then does the pin take the figure: inside it,
          // the tensions pull taut and everything else fades. So the pinned scene never
          // opens blank, from either direction, and after an anchor jump past it the
          // drawing above is simply there.
          const arrival = gsap.timeline({ paused: true });
          const afterDrop = dropNotes(arrival, svg, 0);
          drawLinks(arrival, svg, afterDrop);
          arrival.eventCallback("onComplete", () => graphFig.classList.add("in"));
          ScrollTrigger.create({
            trigger: graphFig, start: "top 85%", once: true,
            onEnter: () => arrival.play(0),
          });
          if (graphFig.getBoundingClientRect().bottom < 0) { arrival.progress(1); graphFig.classList.add("in"); }

          const tl = gsap.timeline({ defaults: { ease: "none" } });
          const afterTension = pullTensions(tl, svg, 0.1);
          tl.to({}, { duration: 0.3 });
          tl.to(svg.querySelector(".gx__rest"), { opacity: 0, duration: 0.55, ease: "none", clearProps: "opacity" }, afterTension + 0.3);
          tl.to({}, { duration: 0.45 });
          const st = ScrollTrigger.create({
            trigger: graphFig, start: "top top+=72", end: "+=950", pin: true, scrub: 0.4, anticipatePin: 1,
            animation: tl,
            onUpdate: (self) => {
              graphPin = self;
              setGraphMode(self.progress > 0.55 ? "ten" : "all");
            },
            onToggle: (self) => { if (self.isActive) graphPin = self; },
          });
          graphPin = st;
        } else {

        // Phones and short windows: the same beats, played once on arrival. No pin.
        graphPin = null;
        const svg = graphFig.querySelector(".gx__svg--tall") ?? graphFig;
        const tl = gsap.timeline({ paused: true }).timeScale(1.35);
        const afterDrop = dropNotes(tl, svg, 0);
        const afterLinks = drawLinks(tl, svg, afterDrop);
        pullTensions(tl, svg, afterLinks);
        tl.eventCallback("onComplete", () => {
          window.setTimeout(() => { if (!graphTouched) setGraphMode("ten"); }, 1500);
        });
        ScrollTrigger.create({
          trigger: graphFig, start: "top 88%", once: true,
          onEnter: () => tl.play(0),
          onEnterBack: () => tl.play(0),
        });
        // Jumped past it (an anchor): the finished drawing, at once.
        if (graphFig.getBoundingClientRect().bottom < 0) tl.progress(1);
        }
      }

      // 5. The small app: the bench arrives as one piece; its map notes drop in. The responses
      // to choosing, ticking, linking and asking are the bench's own (bench.ts + CSS transitions).
      const benchEl = document.querySelector<HTMLElement>("[data-bench]");
      if (benchEl) {
        gsap.from(benchEl, {
          opacity: 0, y: 24, duration: 0.7, ease: EASE, clearProps: "transform,opacity",
          scrollTrigger: { trigger: benchEl, start: "top 85%", once: true },
        });
        const mapEl = benchEl.querySelector<HTMLElement>(".bench__map");
        if (mapEl) {
          gsap.from(all(".node", mapEl), {
            opacity: 0, y: -12, duration: 0.5, ease: "back.out(1.7)", stagger: 0.05, clearProps: "transform,opacity",
            scrollTrigger: { trigger: mapEl, start: "top 82%", once: true },
          });
        }
      }

      // 6. Files: the notes tuck into the folder row by row, and the pad by the closing line
      // goes back to sleep, its z's arriving once.
      const tree = document.querySelector<HTMLElement>("[data-b-tree]");
      if (tree) {
        gsap.from(all("li", tree), {
          opacity: 0, y: 8, duration: 0.45, ease: EASE, stagger: 0.06, clearProps: "transform,opacity",
          scrollTrigger: { trigger: tree, start: "top 85%", once: true },
        });
      }
      gsap.to("[data-pad-sleep] .zed", {
        opacity: 1, y: -4, duration: 0.5, stagger: 0.2, ease: EASE,
        scrollTrigger: { trigger: "[data-pad-sleep]", start: "top 92%", once: true },
      });

      // 7. Everything else rises once, and each highlighter mark is drawn once. After a jump
      // (an anchor link, the End key) whatever is already behind the reader appears at once,
      // so nothing above is ever blank.
      ScrollTrigger.batch(all<HTMLElement>("[data-rise]"), {
        start: "top 88%",
        once: true,
        onEnter: (batch) => {
          const passed = batch.filter((el) => el.getBoundingClientRect().bottom < 0);
          const seenEls = batch.filter((el) => !passed.includes(el));
          gsap.set(passed, { opacity: 1, y: 0, overwrite: true });
          gsap.to(seenEls, { opacity: 1, y: 0, duration: 0.8, ease: EASE, stagger: 0.06, overwrite: true });
        },
      });
      all<HTMLElement>(".mark").filter((m) => !m.closest(".hero")).forEach((mark) => {
        gsap.to(mark, { "--d": 1, duration: 0.7, ease: EASE, scrollTrigger: { trigger: mark, start: "top 84%", once: true } });
      });

      // 8. Footer: one last small surprise. The pad in the footer logo peeks once as the
      // closing line arrives (its hover hop is CSS).
      const footHome = document.querySelector<HTMLElement>(".foot__home");
      if (footHome) {
        ScrollTrigger.create({
          trigger: ".foot", start: "top 75%", once: true,
          onEnter: () => peekPad(footHome),
        });
      }
    },
  );

  document.fonts?.ready.then(() => ScrollTrigger.refresh());
}
