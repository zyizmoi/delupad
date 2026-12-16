// Scroll motion for the Delupad page. Everything here is an extra: with no script, or with
// reduced motion, the page is already complete and still (see the inline script in Base.astro,
// which only adds the .motion class the starting states below hang off).
//
// GSAP 3.13 made every plugin free (https://gsap.com/blog/3-13), DrawSVG and SplitText
// included, but this page imports only what it uses: gsap core: "once it comes into view" is IntersectionObserver
// (seen.ts), so nothing runs on a still page. The drawn
// lines use pathLength="1" plus stroke-dashoffset, and the underlines are word spans from the
// server, so the heavier plugins would buy nothing here (DESIGN.md records the sizes).
//
// Playful, never pushy: transform, opacity and stroke only; nothing loops at rest; a scene
// plays once (no scene is pinned or tied to the scroll position, and a visitor's own choice,
// the Graph's switch, is never changed by scrolling). Small things may overshoot
// (notes dropping in, a tick, the pad, the thoughts popping in); panels and page text never do. Reduced motion: this file
// adds no scenes at all, only the Graph buttons' plain switching.
import { gsap } from "gsap";
import { onGone, onNear, onSeen } from "./seen";
import { buildSpeed, type SpeedScene } from "./speed";

declare global {
  interface Window { __motionGuard?: number }
}

const root = document.documentElement;
const all = <T extends Element>(sel: string, scope: ParentNode = document) => Array.from(scope.querySelectorAll<T>(sel));
const EASE = "expo.out"; // the page's --ease-out
const motionOn = root.classList.contains("motion");
// Ends the SpeedSlot scene safely if a resize swaps its drawing; set once its fonts are in.
let speedFinish: () => void = () => {};

// The nav gains its rule once the page has moved.
const nav = document.querySelector<HTMLElement>("[data-nav]");
if (nav) {
  // A 12 px strip at the very top: the rule shows once it has scrolled away.
  const top = document.body.appendChild(document.createElement("div"));
  top.setAttribute("aria-hidden", "true");
  top.style.cssText = "position:absolute;top:0;left:0;width:1px;height:12px;pointer-events:none;visibility:hidden";
  new IntersectionObserver(([e]) => nav.classList.toggle("is-stuck", !e!.isIntersecting)).observe(top);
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
// switching); the arrival further down only draws it. ---
const graphFig = document.querySelector<HTMLElement>("[data-gx]");
const graphButtons = graphFig?.closest("section") ?? graphFig ?? undefined;
const setGraphMode = (mode: "all" | "ten") => {
  if (!graphFig) return;
  graphFig.dataset.mode = mode;
  all<HTMLButtonElement>("[data-gx-btn]", graphButtons).forEach((b) => {
    b.setAttribute("aria-pressed", String(b.dataset.gxBtn === mode));
  });
};
// Note names never drop below 15 px rendered: each drawing's label size follows its on-screen
// width (a hair over 15 px inside a 1200- or 360-unit viewBox), never under D's own 18/15.
const sizeGraphLabels = (): void => {
  if (!graphFig) return;
  // Every width first, then every write: one layout.
  const sized = all<SVGSVGElement>(".gx__svg", graphFig).map((svg) => ({ svg, w: svg.clientWidth }));
  sized.forEach(({ svg, w }) => {
    const wide = svg.classList.contains("gx__svg--wide");
    if (!w) return;
    const fs = Math.max(wide ? 18 : 12, (15.2 * (wide ? 1200 : 360)) / w);
    const val = `${fs.toFixed(1)}px`;
    if (svg.style.getPropertyValue("--fs") !== val) svg.style.setProperty("--fs", val);
  });
};
if (graphFig) {
  // The observer reports once at the start, after layout, and again at every change.
  new ResizeObserver(sizeGraphLabels).observe(graphFig);
  all<HTMLButtonElement>("[data-gx-btn]", graphButtons).forEach((b) => {
    b.addEventListener("click", () => setGraphMode(b.dataset.gxBtn === "ten" ? "ten" : "all"));
  });
}

// Importing GSAP starts its ticker; with nothing ever to move, stop it at once.
if (!motionOn) gsap.ticker.sleep();

if (motionOn) {
  const mm = gsap.matchMedia();

  // A width change can swap the SpeedSlot drawing. The scene cannot cross that swap, so
  // after the resize has settled it either keeps playing (same drawing) or ends.
  let speedResize = 0;
  addEventListener("resize", () => {
    clearTimeout(speedResize);
    speedResize = window.setTimeout(() => speedFinish(), 180);
  }, { passive: true });

  // The pad peeks at each new question (asks.ts says when), if it is on screen.
  document.addEventListener("delu:question", () => {
    const pad = document.querySelector("[data-pad-peek]");
    if (pad) peekPad(pad);
  });

  mm.add(
    {
      // Exact partition: `other` is the true negation of `wide`, so every window size
      // runs exactly one branch, fractional sizes included (77.49em/51.99em caps left a
      // hairline gap a zoomed window could hit; the old 59.99em cap left the whole
      // 60em to 77.5em tall band with no scene and starting states stuck hidden).
      wide: "(min-width: 60em)",
      other: "not all and (min-width: 60em)",
    },
    (context) => {
      const wide = Boolean(context.conditions?.wide);
      const stops: (() => void)[] = [];
      /** Plays a paused tween once its element is seen. */
      const playSeen = (el: Element, at: number, tween: gsap.core.Animation) => stops.push(onSeen([el], at, () => tween.play()));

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
          playSeen(scene, 0.8, gsap.to(rest, { paused: true, opacity: 1, y: 0, duration: 0.8, ease: EASE, stagger: 0.08 }));
        }
        let readySent = false;
        const ready = () => {
          if (readySent) return;
          readySent = true;
          document.documentElement.dataset.asksReady = "";
          document.dispatchEvent(new Event("delu:asks-ready"));
        };
        if (card.length) {
          const arrive = gsap.to(card, { paused: true, opacity: 1, y: 0, duration: 0.8, ease: EASE, delay: 0.08, onComplete: ready });
          // With its delay: play() would skip it.
          stops.push(onSeen([card[0]!], 0.85, () => arrive.restart(true)));
        } else ready();
      }
      const draft = document.querySelector<HTMLElement>("[data-scene] .draft");
      if (draft) {
        playSeen(draft, 0.78, gsap.to(all(".u .w", draft), { paused: true, "--d": 1, duration: 0.2, stagger: 0.035, ease: "none" }));
      }

      // 3. Does it write for me? The buttons Delupad does not have are struck out one by one.
      const gone = document.querySelector(".chips--gone");
      if (gone) playSeen(gone, 0.72, gsap.to("[data-strike]", { paused: true, "--d": 1, duration: 0.4, stagger: 0.16, ease: EASE }));

      // 4. The Graph, drawn. Notes drop in and settle with a small uneven bounce, links draw
      // themselves, then the tension lines pull taut with their chips and end notes.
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

        // Played once, when the drawing comes into view: notes, links, then the two tensions
        // with their marks. No pin and nothing tied to the scroll; it rests on Every link and
        // the switch is the reader's alone.
        const svg = graphFig.querySelector(wide ? ".gx__svg--wide" : ".gx__svg--tall") ?? graphFig;
        // Built when it comes near, so loading the page neither measures nor writes it.
        stops.push(onNear(graphFig, () => context.add(() => {
          const tl = gsap.timeline({ paused: true }).timeScale(1.35);
          const afterDrop = dropNotes(tl, svg, 0);
          const afterLinks = drawLinks(tl, svg, afterDrop);
          pullTensions(tl, svg, afterLinks);
          let played = false;
          stops.push(onSeen([svg], 0.8, () => {
            played = true;
            // Jumped past it (an anchor): the finished drawing, at once.
            if (svg.getBoundingClientRect().bottom < 0) tl.progress(1);
            else tl.play(0);
          }));
          // Off screen either way, a started arrival stops: the finished drawing is what is left.
          stops.push(onGone(graphFig.closest("section") ?? graphFig, () => { if (played) tl.progress(1); }));
        })));
      }

      // 5. The small app: the bench arrives as one piece; its map notes drop in. The responses
      // to choosing, ticking, linking and asking are the bench's own (bench.ts + CSS transitions).
      const benchEl = document.querySelector<HTMLElement>("[data-bench]");
      if (benchEl) {
        playSeen(benchEl, 0.85, gsap.from(benchEl, { paused: true, opacity: 0, y: 24, duration: 0.7, ease: EASE, clearProps: "transform,opacity" }));
        const mapEl = benchEl.querySelector<HTMLElement>(".bench__map");
        if (mapEl) {
          playSeen(mapEl, 0.82, gsap.from(all(".node", mapEl), { paused: true, opacity: 0, y: -12, duration: 0.5, ease: "back.out(1.7)", stagger: 0.05, clearProps: "transform,opacity" }));
        }
      }

      // 6. Files: the notes tuck into the folder row by row, and the pad by the closing line
      // goes back to sleep, its z's arriving once.
      const tree = document.querySelector<HTMLElement>("[data-b-tree]");
      if (tree) {
        playSeen(tree, 0.85, gsap.from(all("li", tree), { paused: true, opacity: 0, y: 8, duration: 0.45, ease: EASE, stagger: 0.06, clearProps: "transform,opacity" }));
      }
      const sleeper = document.querySelector("[data-pad-sleep]");
      if (sleeper) playSeen(sleeper, 0.92, gsap.to(all(".zed", sleeper), { paused: true, opacity: 1, y: -4, duration: 0.5, stagger: 0.2, ease: EASE }));

      // 6b. Will it keep up? Four thoughts, one page (SpeedSlot.astro, scene in speed.ts). The
      // drawing is final geometry; speed.ts builds the scene after the fonts are in, so the
      // words can fly from, and onto, the browser's own text. It plays once, well in view; a
      // jump past it, a fast scroll, reduced motion, no script or a resize that swaps the
      // drawing all leave the finished page.
      const slot = document.querySelector<HTMLElement>("[data-speed-slot]");
      let speedScene: SpeedScene | null = null;
      if (slot) {
        const svgs = all<SVGSVGElement>(".cloud-svg", slot);
        // Measuring needs the real Newsreader advances. Wait for them, but never past the
        // inline guard's 4 s hand-back, which would otherwise find the page hidden.
        const ready = Promise.race([
          document.fonts.ready.then(() => undefined),
          new Promise<void>((resolve) => { setTimeout(resolve, 3200); }),
        ]);
        let branch = true;
        // Built when it comes near: well before it is seen, and nothing at load.
        const build = () => {
          if (!branch || !root.classList.contains("motion") || slot.classList.contains("is-done")) return;
          const visible = svgs.find((svg) => svg.clientWidth > 0);
          speedScene = visible ? buildSpeed(slot, visible) : null;
          if (!speedScene) {
            slot.classList.add("is-done");
            return;
          }
          speedFinish = () => {
            if (!speedScene) return;
            // The same drawing scales with the window and keeps playing; a swap between the
            // wide and phone compositions cannot, so it ends on the finished page.
            if (svgs.find((svg) => svg.clientWidth > 0) === speedScene.svg) return;
            speedScene.settle();
          };
        };
        stops.push(() => { branch = false; }, onNear(slot, () => { void ready.then(build); }));
      }

      // 7. Everything else rises once, and each highlighter mark is drawn once. After a jump
      // (an anchor link, the End key) whatever is already behind the reader appears at once,
      // so nothing above is ever blank.
      stops.push(onSeen(all<HTMLElement>("[data-rise]"), 0.88, (batch) => {
          const passed = batch.filter((el) => el.getBoundingClientRect().bottom < 0);
          const seenEls = batch.filter((el) => !passed.includes(el));
          gsap.set(passed, { opacity: 1, y: 0, overwrite: true });
          gsap.to(seenEls, { opacity: 1, y: 0, duration: 0.8, ease: EASE, stagger: 0.06, overwrite: true });
      }));
      all<HTMLElement>(".mark").filter((m) => !m.closest(".hero")).forEach((mark) => {
        playSeen(mark, 0.84, gsap.to(mark, { paused: true, "--d": 1, duration: 0.7, ease: EASE }));
      });

      // 8. Footer: one last small surprise. The pad in the footer logo peeks once as the
      // closing line arrives (its hover hop is CSS).
      const footHome = document.querySelector<HTMLElement>(".foot__home");
      if (footHome) {
        const foot = document.querySelector(".foot");
        if (foot) stops.push(onSeen([foot], 0.75, () => peekPad(footHome)));
      }

      // Scenes are set up: the 4 second guard in Base.astro can stand down. If setup
      // throws before here, or no condition ever matches, it still fires and unhides.
      window.clearTimeout(window.__motionGuard);

      // A breakpoint change reverts this branch. A started SpeedSlot scene ends on its
      // page (the drawing may have swapped under it); an unstarted one is rebuilt by the
      // new branch. The SpeedSlot scene is built after fonts load, so it is not owned by
      // this context and must be killed here.
      return () => {
        stops.forEach((stop) => stop());
        if (speedScene && speedScene.started()) speedScene.settle();
        speedScene?.dispose();
        speedScene = null;
        speedFinish = () => {};
      };
    },
  );
}
