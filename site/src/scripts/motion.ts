// Scroll motion for the Delupad page. Everything here is an extra: with no script, or with reduced
// motion, the page is already complete and still (see the inline script in Base.astro).
import { gsap } from "gsap";
import { ScrollTrigger } from "gsap/ScrollTrigger";

gsap.registerPlugin(ScrollTrigger);

declare global {
  interface Window { __motionGuard?: number }
}

const root = document.documentElement;
const all = <T extends Element>(sel: string, scope: ParentNode = document) => Array.from(scope.querySelectorAll<T>(sel));
const EASE = "expo.out"; // the page's --ease-out

// The nav gains its rule once the page has moved.
const nav = document.querySelector<HTMLElement>("[data-nav]");
if (nav) {
  ScrollTrigger.create({ start: 12, end: "max", onToggle: (self) => nav.classList.toggle("is-stuck", self.isActive) });
}

if (root.classList.contains("motion")) {
  window.clearTimeout(window.__motionGuard);
  const mm = gsap.matchMedia();

  // Pinned scenes need room: a wide window that is also tall enough to hold the whole draft.
  mm.add({ wide: "(min-width: 60em) and (min-height: 35em)", other: "(max-width: 59.99em), (max-height: 34.99em)" }, (context) => {
    const wide = Boolean(context.conditions?.wide);
    const cleanups: (() => void)[] = [];

    // 1. Hero: one entrance on load, then the picture settles as it arrives.
    const heroBits = all<HTMLElement>("[data-hero]");
    if (heroBits.length) {
      const intro = gsap.timeline({ defaults: { ease: EASE } });
      intro
        .to(heroBits, { opacity: 1, y: 0, duration: 0.9, stagger: 0.09 })
        .to(".hero .mark", { "--d": 1, duration: 0.7 }, 0.35)
        .from(".hero__symbol", { rotate: -24, scale: 0.8, opacity: 0, duration: 0.9 }, 0.15)
        .to(".zed", { opacity: 1, y: -6, duration: 0.6, stagger: 0.18 }, 0.9);
    }

    // 2. Meet Delu: the underlines are drawn once as the draft arrives. Which question shows is the page's own
    // small script (index.astro), so it works the same with or without motion.
    const scene = document.querySelector<HTMLElement>("[data-scene]");
    const enter = all<HTMLElement>("[data-enter]", scene ?? document);
    if (scene && enter.length) {
      // The draft and the question card come in like every other section; the player starts the moment the card lands.
      // The card has its own trigger: on phones it sits under the essay and would otherwise arrive off screen.
      // No clearProps: clearing the transform hands it back to the stylesheet's start state (1.5rem down), and both
      // cards dropped 24 px the moment the entrance ended. They keep the tween's final y: 0 instead.
      const card = enter.filter((el) => el.matches("[data-asks]"));
      const rest = enter.filter((el) => !el.matches("[data-asks]"));
      if (rest.length) gsap.to(rest, { opacity: 1, y: 0, duration: 0.8, ease: EASE, stagger: 0.08, scrollTrigger: { trigger: scene, start: "top 80%", once: true } });
      const ready = () => { document.documentElement.dataset.asksReady = ""; document.dispatchEvent(new Event("delu:asks-ready")); };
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

    // 2b. Phones: the two crops of the real app arrive one after the other.
    const collage = all<HTMLElement>("[data-collage]");
    if (collage.length && getComputedStyle(collage[0]!.parentElement!).display !== "none") {
      gsap.from(collage, { opacity: 0, y: 40, duration: 0.9, stagger: 0.35, ease: EASE, scrollTrigger: { trigger: collage[0], start: "top 85%", once: true } });
    }

    // 3. The pad: its corner turns down, then the buttons it does not have are struck out.
    const pad = document.querySelector<HTMLElement>("[data-pad]");
    if (pad) {
      gsap.from("[data-pad-fold]", { scale: 0, duration: 0.8, ease: EASE, scrollTrigger: { trigger: pad, start: "top 65%", once: true } });
      gsap.from(".pad__face", { opacity: 0, y: 32, duration: 0.9, ease: EASE, scrollTrigger: { trigger: ".pad__face", start: "top 92%", once: true } });
      gsap.to("[data-strike]", { "--d": 1, duration: 0.4, stagger: 0.16, ease: EASE, scrollTrigger: { trigger: ".chips--gone", start: "top 72%", once: true } });
    }

    // 4. Graph: every link, then only the tensions.
    const stage = document.querySelector<HTMLElement>("[data-graph]");
    const tensions = document.querySelector<HTMLElement>("[data-graph-tensions]");
    const everyCap = document.querySelector<HTMLElement>("[data-graph-all] .graph__cap");
    if (stage && tensions && wide) {
      stage.classList.add("is-stacked");
      cleanups.push(() => stage.classList.remove("is-stacked"));
      gsap.set(tensions, { autoAlpha: 0 });
      gsap
        .timeline({ defaults: { ease: "none" }, scrollTrigger: { trigger: stage, start: "top top", end: "+=1100", pin: true, scrub: 0.5, anticipatePin: 1 } })
        .to({}, { duration: 0.5 })
        .to(tensions, { autoAlpha: 1, duration: 0.6 })
        .to(everyCap, { autoAlpha: 0, duration: 0.3 }, "<")
        .to({}, { duration: 0.6 });
    } else if (stage) {
      gsap.from(all(".graph__shot", stage), { opacity: 0, y: 24, duration: 0.8, ease: EASE, stagger: 0.1, scrollTrigger: { trigger: stage, start: "top 85%", once: true } });
    }

    // 5. Speed: the command panel finds the note as the letters land.
    const panel = document.querySelector<HTMLElement>("[data-panel]");
    if (panel && !panel.classList.contains("is-played")) {
      const keys = all<HTMLElement>("[data-key]", panel);
      const rows = all<HTMLElement>("[data-row]", panel);
      const hits = rows.map((row) => all<HTMLElement>("[data-hit]", row));
      const typing = gsap.timeline({ scrollTrigger: { trigger: panel, start: "top 68%", once: true }, delay: 0.25 });
      keys.forEach((key, k) => {
        typing.set(key, { display: "inline" }, k * 0.11);
        typing.call(() => hits.forEach((row) => row[k]?.classList.add("is-on")), undefined, k * 0.11);
      });
      typing.set(rows, { opacity: 1 }, 0);
      typing.call(() => {
        panel.classList.add("is-played");
        gsap.set([...keys, ...rows], { clearProps: "display,opacity" });
      });
    }

    // 6. Everything else rises once, and each highlighter mark is drawn once.
    ScrollTrigger.batch(all<HTMLElement>("[data-rise]"), {
      start: "top 88%",
      once: true,
      onEnter: (batch) => {
        // After a jump (an anchor link, the End key) whatever is already behind the reader appears at once.
        const passed = batch.filter((el) => el.getBoundingClientRect().bottom < 0);
        const seen = batch.filter((el) => !passed.includes(el));
        gsap.set(passed, { opacity: 1, y: 0, overwrite: true });
        gsap.to(seen, { opacity: 1, y: 0, duration: 0.8, ease: EASE, stagger: 0.08, overwrite: true });
      },
    });
    all<HTMLElement>(".mark").filter((m) => !m.closest(".hero")).forEach((mark) => {
      gsap.to(mark, { "--d": 1, duration: 0.7, ease: EASE, scrollTrigger: { trigger: mark, start: "top 84%", once: true } });
    });

    return () => cleanups.forEach((fn) => fn());
  });

  // Web fonts change line breaks, so measure again once they are in.
  document.fonts?.ready.then(() => ScrollTrigger.refresh());
}
