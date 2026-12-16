// Anonymous click counts for the site (not the app). Sends only on the live host, never when the
// browser asks not to be tracked (Do Not Track, Global Privacy Control), never blocks navigation.
// Each beacon carries fixed names only: event, label, section, viewport (m/d) and the referrer's host.
import { clicks } from "../config";

const nav = navigator as Navigator & { globalPrivacyControl?: boolean };
if ((clicks.hosts as readonly string[]).includes(location.host) && nav.doNotTrack !== "1" && !nav.globalPrivacyControl && "sendBeacon" in nav) {
  const queue: { n: string; l: string; s: string }[] = [];
  let ref = "";
  try { const h = new URL(document.referrer).host; if (h && h !== location.host) ref = h; } catch { /* no referrer */ }
  let timer = 0, last = "", lastAt = 0;
  const flush = () => {
    window.clearTimeout(timer);
    while (queue.length) {
      const v = matchMedia("(max-width: 39.99em)").matches ? "m" : "d";
      nav.sendBeacon("/e", new Blob([JSON.stringify({ v, r: ref, e: queue.splice(0, 10) })], { type: "text/plain" }));
      ref = "";
    }
  };
  document.addEventListener("click", (event) => {
    const el = (event.target as Element | null)?.closest?.<HTMLElement>("[data-ev]");
    if (!el?.dataset.ev) return;
    const n = el.dataset.ev, l = el.dataset.evLabel ?? "";
    const now = performance.now();
    if (n + l === last && now - lastAt < 400) return; // a double tap counts once
    last = n + l; lastAt = now;
    const s = el.closest("header") ? "nav" : el.closest("footer") ? "footer" : el.closest("section[id]")?.id ?? "other";
    queue.push({ n, l, s });
    // A link that leaves the page goes now; in-page clicks wait a moment and travel together.
    const href = el.getAttribute("href");
    if (href && !href.startsWith("#")) flush();
    else { window.clearTimeout(timer); timer = window.setTimeout(flush, 2000); }
  }, { capture: true, passive: true });
  addEventListener("pagehide", flush);
  document.addEventListener("visibilitychange", () => { if (document.visibilityState === "hidden") flush(); });
}
