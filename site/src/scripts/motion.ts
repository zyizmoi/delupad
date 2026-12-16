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
// Ends the SpeedSlot scene safely if a resize swaps its drawing; set once its fonts are in.
let speedFinish: () => void = () => {};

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

      // 6b. Will it keep up? Four thoughts, one page (SpeedSlot.astro). The drawing is final
      // geometry: each cloud is a single silhouette with its text and trail, and the sheet
      // rests with four real Newsreader lines and a caret. Under motion the sheet and lines
      // start hidden; the words take their flight from the same measured text after fonts
      // load, then a page-building timeline plays once when the picture is well in view:
      // the thoughts breathe and drift; the page arrives from below the section edge with
      // a tilt and a stretch, touches the lowest thought (never covering it) and shoves the
      // chain up with a squash; then each thought's words peel out, dive down the blank
      // right gutter of the page, turn onto the one writing line and land left to right.
      // The page grows one line on the same beat, carrying every landed line up; emptied
      // clouds break into lobes. Page entry to last word is about 1.85 s, bubbles alone
      // about 0.9 s. Reduced motion, no script, a jump past the picture, a resize that
      // swaps the drawing or a fast scroll past it ends on the finished page. Two word
      // copies, one clipped above the page's top edge and one inside the paper, change the
      // ink exactly as a word crosses it; the route down the gutter never crosses a line
      // already written (the page springs up fast, ahead of the next word's slide).
      const slot = document.querySelector<HTMLElement>("[data-speed-slot]");
      type SpeedScene = {
        tl: gsap.core.Timeline; svg: SVGSVGElement; idles: gsap.core.Tween[];
        settle: () => void; dispose: () => void;
      };
      let speedScene: SpeedScene | null = null;
      if (slot) {
        const svgs = all<SVGSVGElement>(".cloud-svg", slot);
        const svgNS = "http://www.w3.org/2000/svg";
        const rand = (n: number) => {
          const x = Math.sin(n * 12.9898 + 78.233) * 43758.5453;
          return x - Math.floor(x);
        };
        const num = (v: string | undefined, fallback = 0) => Number(v ?? fallback);

        const built = (svg: SVGSVGElement): SpeedScene | null => {
          if (slot.classList.contains("is-done")) return null;
          const pageTop = num(svg.dataset.pageTop);
          const pageLow = num(svg.dataset.pageLow);
          const land = num(svg.dataset.land);
          const hidden = num(svg.dataset.hidden);
          const step = num(svg.dataset.step);
          const homeX = num(svg.dataset.homeX);
          const pageFs = num(svg.dataset.pageFs);
          if (!pageFs || !step) return null;
          const sheet = svg.querySelector<SVGGElement>(".sheet");
          const ear = svg.querySelector<SVGPathElement>(".sheet-ear");
          const caret = svg.querySelector<SVGRectElement>(".caret");
          const lightRect = svg.querySelector<SVGRectElement>(".clip-light");
          const darkRect = svg.querySelector<SVGRectElement>(".clip-dark");
          const flyLight = svg.querySelector<SVGGElement>(".fly-light");
          const flyDark = svg.querySelector<SVGGElement>(".fly-dark");
          if (!sheet || !lightRect || !darkRect || !flyLight || !flyDark) return null;

          const clouds = all<SVGGElement>(".thought-cloud", svg);
          const lines = all<SVGTextElement>(".home-line", svg);
          const idles: gsap.core.Tween[] = [];
          const cloudIdles: gsap.core.Tween[][] = clouds.map(() => []);
          const triggers: ScrollTrigger[] = [];

          // A word's origin on the page: the real glyph start, so kerning and spacing are
          // the browser's, never a table's. Measured after fonts.ready, before the flip.
          const pageWords = lines.map((line) => {
            const out: { text: string; x: number }[] = [];
            let off = 0;
            for (const word of (line.textContent ?? "").split(" ")) {
              const p = line.getStartPositionOfChar(off);
              out.push({ text: word, x: p.x });
              off += word.length + 1;
            }
            return out;
          });
          const maxLine = lines.length ? Math.max(...lines.map((line) => line.getBBox().width)) : 0;
          // The dive corridor: left of the dog ear, right of the longest printed line. In
          // the air a word is turned upright and scaled down a little, so its ink occupies
          // one font height across; the narrow gap still clears both edges.
          const corridor = homeX + maxLine + pageFs * 0.42;
          const lastLine = lines[3];
          if (caret && lastLine) caret.setAttribute("x", String(homeX + lastLine.getBBox().width + pageFs * 0.36));

          // The sheet is drawn at rest; move it below the section, hide it, and put the
          // lines on their transforms (4 - i) steps from their resting place.
          const lowOffset = pageLow - pageTop;
          gsap.set(sheet, { y: hidden - pageTop, autoAlpha: 0, transformOrigin: "50% 0%" });
          lines.forEach((line, i) => gsap.set(line, { y: (4 - i) * step, opacity: 0 }));
          if (caret) gsap.set(caret, { opacity: 0 });
          all<SVGGElement>(".lobes", svg).forEach((g) => gsap.set(g, { opacity: 0 }));

          // The clip edge follows the paper's actual animated top, so a word changes ink
          // exactly at the edge, even while the page springs.
          const syncClip = () => {
            const top = pageTop + Number(gsap.getProperty(sheet, "y"));
            darkRect.setAttribute("y", String(top));
            lightRect.setAttribute("y", String(top - 4400));
          };
          syncClip();

          // Idle: every thought is alive from its first on-screen frame, each with its own
          // tempo and tilt; the text lags the body a little. Only transforms, killed on the
          // shove, so a launch origin is deterministic.
          const startIdles = () => {
            if (idles.length || slot.classList.contains("is-done")) return;
            clouds.forEach((cloud, ti) => {
              const pos = cloud.querySelector<SVGGElement>(".cloud-pos");
              const body = cloud.querySelector<SVGGElement>(".cloud-body");
              const text = cloud.querySelector<SVGGElement>(".cloud-text");
              const trail = all<SVGCircleElement>(".trail-bubble", cloud);
              const dir = ti % 2 ? -1 : 1;
              const drift = (target: Element, vars: gsap.TweenVars, seed: number) => {
                const tween = gsap.to(target, {
                  ...vars, duration: (vars.duration as number) + ti * 0.29,
                  yoyo: true, repeat: -1, ease: "sine.inOut",
                });
                tween.progress(rand(seed + ti * 3.7) * 0.85);
                idles.push(tween);
                cloudIdles[ti]?.push(tween);
              };
              if (pos) drift(pos, { x: dir * 5, y: -3.2, rotation: dir * 0.95, duration: 2.7 }, ti + 1);
              if (body) drift(body, { scale: 1.03, duration: 2.1, transformOrigin: "50% 55%" }, ti + 11);
              if (text) drift(text, { x: 2, y: -1.2, duration: 2.4 }, ti + 21);
              if (trail.length) drift(trail, { x: -2.6, y: 1.8, duration: 2.9 }, ti + 31);
            });
          };

          const ENTRY = 0.92;
          const HIT = 1.18;
          const S0 = 1.39;
          const GAP = 0.345;
          const FLIGHT = 0.28;
          const WORD_GAP = 0.025;

          const finish = () => {
            if (slot.classList.contains("is-done")) return;
            slot.classList.add("is-done");
            idles.forEach((tween) => tween.kill());
            tl.progress(1);
            triggers.forEach((trigger) => trigger.kill());
          };
          const tl = gsap.timeline({ paused: true, onComplete: finish });

          // The page comes in hot: a hard rise from below the section edge with a tilt and
          // a stretch, two units short of contact, then a settle exactly at the lowest
          // silhouette (which is already leaping away). The ear lags on its fold.
          tl.set(sheet, { autoAlpha: 1 }, ENTRY);
          tl.fromTo(sheet,
            { y: hidden - pageTop + 8, rotation: 1.5, scaleX: 0.985, scaleY: 1.045 },
            { y: lowOffset - 2, rotation: -0.3, scaleX: 0.998, scaleY: 1.004, duration: 0.26, ease: "expo.in", onUpdate: syncClip },
            ENTRY);
          tl.to(sheet, { y: lowOffset, rotation: 0, scaleX: 1, scaleY: 1, duration: 0.12, ease: "power3.out", onUpdate: syncClip }, ENTRY + 0.26);
          if (ear) {
            tl.fromTo(ear, { rotation: -7 }, { rotation: 3.5, duration: 0.24, ease: "power2.out", transformOrigin: "100% 100%" }, ENTRY);
            tl.to(ear, { rotation: 0, duration: 0.2, ease: "power2.out" }, ENTRY + 0.2);
          }

          // The contact runs up the chain, lowest first; each cloud squashes short and is
          // thrown up by its own amount. The page touches the lowest silhouette and stops,
          // so it never covers a thought that has not been caught.
          clouds.forEach((cloud, k) => {
            const hit = cloud.querySelector<SVGGElement>(".cloud-hit");
            const pos = cloud.querySelector<SVGGElement>(".cloud-pos");
            const body = cloud.querySelector<SVGGElement>(".cloud-body");
            const text = cloud.querySelector<SVGGElement>(".cloud-text");
            const push = num(cloud.dataset.push);
            const t0 = HIT + k * 0.035;
            // Kill only this cloud's idle loops: a blanket killTweensOf would also kill the
            // future fade of its text, which is already scheduled on this timeline.
            tl.call(() => cloudIdles[k]?.forEach((tween) => tween.kill()), undefined, t0);
            if (pos) tl.to(pos, { x: 0, rotation: 0, duration: 0.12, ease: "power2.out" }, t0);
            if (body) tl.to(body, { scale: 1, duration: 0.12, ease: "power2.out" }, t0);
            if (text) tl.to(text, { x: 0, y: 0, duration: 0.12, ease: "power2.out" }, t0);
            if (hit) {
              tl.to(hit, { y: -push, duration: 0.12, ease: "back.out(1.6)" }, t0);
              tl.to(hit, { scaleY: 0.82, scaleX: 1.05, duration: 0.05, ease: "power2.out", transformOrigin: "50% 100%" }, t0);
              tl.to(hit, { scaleY: 1, scaleX: 1, duration: 0.11, ease: "power2.out" }, t0 + 0.05);
            }
          });

          // Each thought's words: lift from their own place in the cloud, swing out to the
          // page's blank right gutter, dive down it, then turn and slide onto the line. The
          // gutter is wider than the longest line, so no inked word ever crosses a line.
          clouds.forEach((cloud, ti) => {
            const bubbles = all<SVGTextElement>(".cloud-line", cloud);
            const bubbleWords: { text: string; x: number; y: number }[] = [];
            bubbles.forEach((line) => {
              let off = 0;
              for (const word of (line.textContent ?? "").split(" ")) {
                const p = line.getStartPositionOfChar(off);
                bubbleWords.push({ text: word, x: p.x, y: p.y });
                off += word.length + 1;
              }
            });
            const push = num(cloud.dataset.push);
            const cloudFs = num(cloud.dataset.fs, pageFs);
            const words = pageWords[ti] ?? [];
            const start = S0 + ti * GAP;
            const pageAtStart = pageLow - Math.max(0, ti - 1) * step;
            const stageY = pageAtStart - pageFs * 1.6;
            const pairsNow: SVGTextElement[] = [];
            words.forEach((word, wi) => {
              const origin = bubbleWords[wi];
              const sx = origin ? origin.x : homeX;
              const sy = (origin ? origin.y : stageY + pageFs) - push;
              const light = document.createElementNS(svgNS, "text");
              const dark = document.createElementNS(svgNS, "text");
              for (const el of [light, dark]) {
                el.setAttribute("x", "0");
                el.setAttribute("y", "0");
                el.setAttribute("style", `font-size:${pageFs}px`);
                el.setAttribute("class", el === light ? "fly-word fly-word--light" : "fly-word fly-word--dark");
                el.textContent = word.text;
              }
              flyLight.appendChild(light);
              flyDark.appendChild(dark);
              const pairs = [light, dark];
              pairsNow.push(...pairs);
              const jitter = rand(ti * 17 + wi * 3.7);
              const cxTarget = corridor + (jitter - 0.5) * 4;
              const cyStage = stageY - rand(wi * 2.3 + ti * 5.1) * 26;
              const at = start + wi * WORD_GAP;
              gsap.set(pairs, {
                x: sx, y: sy, scale: cloudFs / pageFs, rotation: 0, opacity: 0,
                transformOrigin: "0% 100%",
              });
              const flight = gsap.timeline();
              flight.to(pairs, { opacity: 1, duration: 0.02, ease: "none" }, 0);
              flight.to(pairs, { x: cxTarget, y: cyStage, rotation: 78 + jitter * 24, scale: 0.72, duration: 0.06, ease: "power2.in" }, 0);
              flight.to(pairs, { x: cxTarget, y: land + 2, rotation: 92, scaleX: 0.85, scaleY: 0.72, duration: 0.08, ease: "power3.in" }, 0.06);
              flight.to(pairs, { x: word.x, y: land, rotation: 0, scale: 1, duration: FLIGHT - 0.14, ease: "power4.out" }, 0.14);
              tl.add(flight, at);
            });
            // On the last word's arrival the whole line is revealed at the writing line,
            // exactly under the flying copies, which retire in the same frame; then the
            // page and every written line spring up one step. The page leads (expo.out),
            // so the line is already out of the next word's path when its slide begins.
            const landAt = start + (words.length - 1) * WORD_GAP + FLIGHT;
            const line = lines[ti];
            if (line) {
              tl.set(line, { opacity: 1 }, landAt);
              tl.set(pairsNow, { opacity: 0 }, landAt);
            }
            tl.to(sheet, { y: lowOffset - (ti + 1) * step, duration: 0.22, ease: "back.out(1.2)", onUpdate: syncClip }, landAt);
            if (line) tl.to(lines.slice(0, ti + 1), { y: `-=${step}`, duration: 0.22, ease: "back.out(1.2)" }, landAt);

            // The emptied thought: its ink and silhouette go, its lobes drift off.
            const text = cloud.querySelector<SVGGElement>(".cloud-text");
            const shape = cloud.querySelector<SVGPathElement>(".cloud-shape");
            const trail = cloud.querySelector<SVGGElement>(".trail");
            const lobes = cloud.querySelector<SVGGElement>(".lobes");
            const lobeCircles = all<SVGCircleElement>(".lobe", cloud);
            if (text) tl.to(text, { opacity: 0, duration: 0.05, ease: "power1.out" }, start);
            if (shape) tl.to(shape, { opacity: 0, duration: 0.08, ease: "power1.out" }, start + 0.03);
            if (trail) tl.to(trail, { opacity: 0, duration: 0.08, ease: "power1.out" }, start + 0.03);
            if (lobes) {
              tl.set(lobeCircles, { opacity: 1 }, start + 0.02);
              tl.set(lobes, { opacity: 1 }, start + 0.02);
              tl.to(lobeCircles, {
                x: (_i, target) => num((target as SVGCircleElement).dataset.ox) * 1.45,
                y: (_i, target) => num((target as SVGCircleElement).dataset.oy) * 1.45,
                scale: 0.38, duration: 0.32, ease: "power2.out", transformOrigin: "50% 50%",
              }, start + 0.02);
              tl.to(lobes, { opacity: 0, duration: 0.24, ease: "power1.in" }, start + 0.06);
            }
          });

          // The caret arrives after the last line has settled, and the scene ends still.
          if (caret) tl.to(caret, { opacity: 1, duration: 0.16, ease: "power1.out" }, S0 + 3 * GAP + 0.62);
          tl.to({}, { duration: 0.02 }, S0 + 3 * GAP + 0.8);

          const dispose = () => {
            idles.forEach((tween) => tween.kill());
            triggers.forEach((trigger) => trigger.kill());
            tl.kill();
          };
          const scene: SpeedScene = { tl, svg, idles, settle: finish, dispose };

          // Jumped past it (an anchor): the finished page, at once.
          if (slot.getBoundingClientRect().bottom < 0) {
            finish();
            return scene;
          }
          // Idle loops only while the picture is on screen; the scene plays once the picture
          // is well in view rather than at the section's first pixel.
          triggers.push(ScrollTrigger.create({ trigger: slot, start: "top 96%", once: true, onEnter: startIdles }));
          triggers.push(ScrollTrigger.create({
            trigger: slot, start: "top 36%", once: true,
            onEnter: () => { startIdles(); tl.play(0); },
          }));
          // A fast scroll (or the End key) leaves the finished page, never a half scene.
          triggers.push(ScrollTrigger.create({ trigger: "#speed", start: "bottom top", once: true, onEnter: finish }));
          return scene;
        };

        // Measuring needs the real Newsreader advances. Wait for them, but never past the
        // inline guard's 4 s hand-back, which would otherwise find the page hidden.
        const ready = Promise.race([
          document.fonts.ready.then(() => undefined),
          new Promise<void>((resolve) => { setTimeout(resolve, 3200); }),
        ]);
        void ready.then(() => {
          if (!root.classList.contains("motion")) return;
          const visible = svgs.find((svg) => svg.clientWidth > 0);
          if (!visible) {
            slot.classList.add("is-done");
            return;
          }
          speedScene = built(visible);
          if (!speedScene) {
            slot.classList.add("is-done");
            return;
          }
          speedFinish = () => {
            if (!speedScene) return;
            // The same drawing scales with the window and can keep playing; a swap between
            // the wide and phone compositions cannot, so it ends on the finished page.
            if (svgs.find((svg) => svg.clientWidth > 0) === speedScene.svg) return;
            speedScene.settle();
          };
        });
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

      // A breakpoint change reverts this branch. A started SpeedSlot scene ends on its
      // page (the drawing may have swapped under it); an unstarted one is rebuilt by the
      // new branch. The SpeedSlot scene is built after fonts load, so it is not owned by
      // this context and must be killed here.
      return () => {
        if (speedScene && speedScene.tl.progress() > 0) speedScene.settle();
        speedScene?.dispose();
        speedScene = null;
        speedFinish = () => {};
      };
    },
  );

  document.fonts?.ready.then(() => ScrollTrigger.refresh());
}
