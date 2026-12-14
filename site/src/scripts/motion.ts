// Scroll motion for the Delupad page. Everything here is an extra: with no script, or with reduced
// motion, the page is already complete and still (see the inline script in Base.astro).
import { gsap } from "gsap";
import { ScrollTrigger } from "gsap/ScrollTrigger";

gsap.registerPlugin(ScrollTrigger);

declare global {
  interface Window { __motionGuard?: number; __deluNoteAt?: (i: number) => number | null }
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
      // The moment: the page arrives, the claim is underlined word by word, then the question slides up.
      const shot = document.querySelector<HTMLElement>("[data-hero-shot]");
      if (shot) {
        // The page itself is there from the first paint (it is the largest thing on a phone screen).
        intro
          .to(all(".w", shot), { "--d": 1, duration: 0.18, stagger: 0.05, ease: "none" }, 0.9)
          .to("[data-moment-card]", { opacity: 1, y: 0, duration: 0.8 }, ">-0.1");
      }
    }

    // 2. Meet Delu: the draft stays put while five underlines are drawn and five questions arrive.
    const scene = document.querySelector<HTMLElement>("[data-scene]");
    if (scene) {
      const notes = all<HTMLElement>("[data-note]", scene);
      const claims = notes.map((_, i) => scene.querySelector<HTMLElement>(`[data-u="${i}"]`));
      if (wide) {
        scene.classList.add("is-pinned");
        cleanups.push(() => scene.classList.remove("is-pinned"));
        gsap.set(notes, { autoAlpha: 0, y: 24 });
        const tl = gsap.timeline({
          defaults: { ease: "none" },
          scrollTrigger: { trigger: scene, start: "top top", end: () => "+=" + notes.length * 560, pin: true, scrub: 0.6, anticipatePin: 1 },
        });
        notes.forEach((note, i) => {
          const claim = claims[i];
          if (!claim) return;
          if (i > 0) {
            tl.to(notes[i - 1]!, { autoAlpha: 0, y: -24, duration: 0.3 });
            const before = claims[i - 1];
            if (before) tl.to(before, { "--t": 0, duration: 0.3 }, "<");
          }
          tl.to(all(".w", claim), { "--d": 1, duration: 0.2, stagger: 0.07 })
            .to(claim, { "--t": 1, duration: 0.3 }, ">-0.1")
            .to(note, { autoAlpha: 1, y: 0, duration: 0.4 }, "<")
            .addLabel(`note${i}`)
            .to({}, { duration: 0.7 });
        });
        // An underline link asks for the scroll position where its question is on show.
        const st = tl.scrollTrigger;
        window.__deluNoteAt = (i: number) => {
          const at = tl.labels[`note${i}`];
          return st && at !== undefined ? st.start + (st.end - st.start) * (at + 0.2) / tl.duration() : null;
        };
        cleanups.push(() => { window.__deluNoteAt = undefined; });
      } else {
        claims.forEach((claim) => {
          if (!claim) return;
          gsap.to(all(".w", claim), {
            "--d": 1, duration: 0.24, stagger: 0.05, ease: "none",
            scrollTrigger: { trigger: claim, start: "top 82%", once: true },
          });
        });
        // The question row slides in from the right, one card after another; the peek says it scrolls.
        gsap.from(notes, { x: 64, opacity: 0, duration: 0.8, stagger: 0.12, ease: EASE, scrollTrigger: { trigger: notes[0], start: "top 88%", once: true } });
      }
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
