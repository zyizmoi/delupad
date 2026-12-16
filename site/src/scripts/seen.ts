// "Once it comes into view", with IntersectionObserver: nothing runs while the page is still.
// Each helper returns its own stop.

/** Everything above the fold line counts as seen, so a jump past an element still tells us. */
const ABOVE = "100000px";

/** Calls `fn` once for the elements whose top has passed `at` of the window's height (0.8: the
 * top is 80 % of the way down, or higher, or already gone). Those arriving together come together. */
export function onSeen(els: Element[], at: number, fn: (batch: Element[]) => void): () => void {
  const left = new Set(els);
  let io: IntersectionObserver | null = null;
  const watch = () => {
    io?.disconnect();
    if (!left.size) return stop();
    io = new IntersectionObserver((entries) => {
      const batch = entries.filter((e) => e.isIntersecting && left.delete(e.target)).map((e) => e.target);
      if (batch.length) fn(batch);
      if (!left.size) stop();
    }, { rootMargin: `${ABOVE} 0px -${Math.round(innerHeight * (1 - at))}px 0px` });
    left.forEach((el) => io!.observe(el));
  };
  // The fold line is in pixels, so a new window height needs a new observer.
  let timer = 0;
  const resize = () => { clearTimeout(timer); timer = window.setTimeout(watch, 180); };
  const stop = () => { io?.disconnect(); clearTimeout(timer); removeEventListener("resize", resize); };
  addEventListener("resize", resize, { passive: true });
  watch();
  return stop;
}

/** Calls `fn` once when `el` is within a screen and a half, either way: time to get it ready. */
export function onNear(el: Element, fn: () => void): () => void {
  const io = new IntersectionObserver((entries) => {
    if (!entries.some((e) => e.isIntersecting)) return;
    io.disconnect();
    fn();
  }, { rootMargin: `${Math.round(innerHeight * 1.5)}px 0px` });
  io.observe(el);
  return () => io.disconnect();
}

/** Calls `fn` with where `el` is every time it leaves the screen (or is off it at the start). */
export function onGone(el: Element, fn: (box: DOMRectReadOnly) => void): () => void {
  const io = new IntersectionObserver((entries) => entries.forEach((e) => { if (!e.isIntersecting) fn(e.boundingClientRect); }));
  io.observe(el);
  return () => io.disconnect();
}
