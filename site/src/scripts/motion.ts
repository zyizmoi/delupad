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
const graphButtons = graphFig?.closest("section") ?? graphFig;
let graphPin: ScrollTrigger | null = null;
const setGraphMode = (mode: "all" | "ten") => {
  if (!graphFig) return;
  graphFig.dataset.mode = mode;
  all<HTMLButtonElement>("[data-gx-btn]", graphButtons).forEach((b) => {
    b.setAttribute("aria-pressed", String(b.dataset.gxBtn === mode));
  });
};
// Note names never drop below 15 px rendered: each drawing's label size follows its on-screen
// width (15 px target inside a 1200- or 360-unit viewBox), within D's own 18/15 px sizes above.
const sizeGraphLabels = (): void => {
  if (!graphFig) return;
  all<SVGSVGElement>(".gx__svg", graphFig).forEach((svg) => {
    const wide = svg.classList.contains("gx__svg--wide");
    const w = svg.clientWidth;
    if (!w) return;
    const fs = Math.min(24, Math.max(wide ? 18 : 15, (15 * (wide ? 1200 : 360)) / w));
    const val = `${fs.toFixed(1)}px`;
    if (svg.style.getPropertyValue("--fs") !== val) svg.style.setProperty("--fs", val);
  });
};
if (graphFig) {
  sizeGraphLabels();
  new ResizeObserver(sizeGraphLabels).observe(graphFig);
  addEventListener("resize", sizeGraphLabels, { passive: true });
  all<HTMLButtonElement>("[data-gx-btn]", graphButtons).forEach((b) => {
    b.addEventListener("click", () => {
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
  const mm = gsap.matchMedia();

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
      wide: "(min-width: 77.5em) and (min-height: 52em)",
      other: "not all and (min-width: 77.5em) and (min-height: 52em)",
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
          const section = graphFig.closest<HTMLElement>("section")!;
          // The notes drop in and the links draw scrubbed to the scroll, completing just
          // before the pin starts, so the first notes are already there when the section
          // arrives and the pinned scene never opens blank. (Scrubbed, an anchor jump past
          // the section lands with progress 1: the finished drawing, not a blank stage.)
          const arrival = gsap.timeline({
            defaults: { ease: "none" },
            scrollTrigger: { trigger: graphFig, start: "top bottom", end: "top 45%", scrub: 0.3, refreshPriority: 1 },
          });
          const afterDrop = dropNotes(arrival, svg, 0);
          drawLinks(arrival, svg, afterDrop);

          // Then the pin takes the whole section, heading and switch included, with the
          // section's own top padding as air under the sticky nav (the drawing is height-
          // capped while pinned, see .graph.is-pinned in global.css). Inside it, the
          // tensions pull taut and everything else fades to only the tensions.
          const tl = gsap.timeline({ defaults: { ease: "none" } });
          const afterTension = pullTensions(tl, svg, 0.1);
          tl.to({}, { duration: 0.3 });
          tl.to(svg.querySelector(".gx__rest"), { opacity: 0, duration: 0.55, ease: "none", clearProps: "opacity" }, afterTension + 0.3);
          tl.to({}, { duration: 0.45 });
          const st = ScrollTrigger.create({
            trigger: section, start: "top top", end: "+=950", pin: true, scrub: 0.4, anticipatePin: 1, refreshPriority: 2,
            animation: tl,
            onUpdate: (self) => {
              graphPin = self;
              setGraphMode(self.progress > 0.55 ? "ten" : "all");
            },
            onToggle: (self) => {
              // The class compacts the pinned section by transform only (see global.css):
              // no padding or spacing moves, so engaging the pin shifts no layout at all.
              section.classList.toggle("is-pinned", self.isActive);
              if (self.isActive) graphPin = self;
            },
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
        // Resting state, as in D: every link showing, tensions drawn. The switch is the
        // reader's to flip; nothing changes by itself once the drawing has landed.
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

      // 6b. Will it keep up? Four thought clouds (SpeedSlot.astro), each animated on its
      // own ScrollTrigger and timeline, in the order they stand on the page: arrival,
      // letters slipping out through the cloud's dissolving right edge (lobes detach as
      // whole round puffs), snapping onto their page line fast, the empty cloud fading
      // completely, the page rising one line. Each catch gets quicker. Caret last. With
      // reduced motion or no script the component rests on the finished page alone.
      const slot = document.querySelector<HTMLElement>("[data-speed-slot]");
      if (slot) {
        const ESCAPE = [1.05, 0.9, 0.78, 0.65];
        const allTimelines: gsap.core.Timeline[] = [];
        all<SVGSVGElement>(".cloud-svg", slot).forEach((svg) => {
          const q = <T extends Element>(sel: string) => all<T>(sel, svg);
          const sheet = svg.querySelector(".sheet");
          const caret = svg.querySelector(".caret");
          const step = (svg.classList.contains("cloud-svg--wide") ? 48 : 38) * 1.6;
          gsap.set(sheet, { y: step * 4 });
          gsap.set(q(".home-line"), { opacity: 0 });
          gsap.set(caret, { opacity: 0 });
          const landed: Element[] = [];
          let nextFree = 0;
          q<SVGGElement>(".thought").forEach((thought, i) => {
            const cloud = thought.querySelector(".cloud");
            const bubbles = thought.querySelector(".bubbles");
            const lettersG = thought.querySelector(".letters");
            const flies = all<SVGTextElement>(".fly-letter", thought);
            const escape = ESCAPE[i]!;
            const snapT = 0.9 + escape + 0.05;
            const offsetBefore = (4 - i) * step;
            const tl = gsap.timeline({ paused: true, defaults: { ease: "power1.out" } });
            tl.fromTo(cloud, { opacity: 0, scale: 0.85, transformOrigin: "50% 50%" }, { opacity: 1, scale: 1, duration: 0.5, ease: "power3.out" }, 0);
            tl.fromTo(lettersG, { opacity: 0 }, { opacity: 1, duration: 0.4 }, 0.08);
            all(".bubble", thought).forEach((bEl, bi) => {
              tl.fromTo(bEl, { opacity: 0, scale: 0.3, transformOrigin: "50% 50%" }, { opacity: 1, scale: 1, duration: 0.32, ease: "power3.out" }, 0.12 + bi * 0.13);
            });
            flies.forEach((f) => {
              const a = Math.min(1, Math.abs(Number(f.dataset.dx ?? 0)) / 90 + Math.abs(Number(f.dataset.dy ?? 0)) / 96);
              tl.to(f, { x: Number(f.dataset.dx), y: Number(f.dataset.dy), rotation: Number(f.dataset.rot), duration: escape, ease: "sine.inOut" }, 0.85 + (1 - a) * escape * 0.18);
            });
            // The right-hand lobes detach as whole round puffs and drift off; no straight
            // edge, no fill without its outline, at any moment.
            all<SVGCircleElement>(".cloud-puff", thought).forEach((pEl, pi) => {
              tl.to(pEl, { x: Number(pEl.dataset.dx ?? 0), y: Number(pEl.dataset.dy ?? 0), scale: 0.55, transformOrigin: "50% 50%", opacity: 0, duration: Math.max(0.6, escape), ease: "sine.in" }, 1.0 + pi * 0.06);
            });
            flies.forEach((f) => {
              const at = snapT + Number(f.dataset.order) * 0.04;
              tl.to(f, { x: Number(f.dataset.hdx), y: Number(f.dataset.hdy) + offsetBefore, rotation: 0, fontSize: svg.classList.contains("cloud-svg--wide") ? 48 : 38, duration: 0.17, ease: "power2.in" }, at);
              tl.set(f, { attr: { class: "fly-letter landed" } }, at + 0.12);
            });
            if (lettersG) landed.push(lettersG);
            tl.to([cloud, bubbles], { opacity: 0, duration: 0.45, ease: "power1.inOut" }, snapT + 0.22);
            // The page rises one line (sheet and every landed thought ride together),
            // to absolute end positions so overlapping timelines cannot drift apart.
            const risen = landed.slice();
            tl.to([sheet, ...risen], {
              y: (idx: number) => (idx === 0 ? (3 - i) * step : -(i - idx + 2) * step),
              duration: 0.45, ease: "power2.out", overwrite: "auto",
            }, snapT + 0.3);
            if (i === 3) tl.to(caret, { opacity: 1, duration: 0.3 }, snapT + 0.55);
            tl.to({}, { duration: 0.25 }, snapT + 0.85);
            allTimelines.push(tl);
            ScrollTrigger.create({
              trigger: slot, start: `top ${88 - i * 8}%`, once: true,
              onEnter: () => {
                if (!svg.clientWidth) return; // the other composition is display:none here
                // Catches run in order on their own triggers; if several fire together
                // (an anchor jump), each waits until the previous catch starts its rise.
                const now = gsap.globalTimeline.time();
                const wait = Math.max(0, nextFree - now);
                gsap.delayedCall(wait, () => { if (tl.progress() === 0) tl.play(0); });
                nextFree = now + wait + snapT + 0.3;
              },
            });
          });
        });
        // Jumped past it (an anchor): every timeline played through at once, finished.
        const speedRect = slot.getBoundingClientRect();
        if (speedRect.bottom < 0) allTimelines.forEach((t) => t.progress(1));
      }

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

      // Scenes are set up: the 4 second guard in Base.astro can stand down. If setup
      // throws before here, or no condition ever matches, it still fires and unhides.
      window.clearTimeout(window.__motionGuard);
    },
  );

  document.fonts?.ready.then(() => ScrollTrigger.refresh());
}
