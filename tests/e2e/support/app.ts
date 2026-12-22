import { expect, type Page } from '@playwright/test';

// Delupad draws on one canvas, so there is no HTML to find. The debug-api web build's
// `window.__delu` (apps/delu-pad/src/delu_reader/debug.rs) says where things are and what the
// note holds. It is only ever read here: every action is a mouse or key event from Playwright.

export type Rect = { x: number; y: number; w: number; h: number };
export type Comment = { id: string; state: string; title: string; quote: string; body: string; thread: { mine: boolean; body: string }[] };

declare global {
  interface Window {
    __delu?: {
      state(): string;
      text(): string;
      textRects(quote: string): string;
      unsaved(): boolean;
      bounds(selector: string): string;
      hit(x: number, y: number): string;
      drag(): string;
    };
    __e2eSeen?: string;
  }
}

/** Waits for the app to have a window that answers. */
export async function ready(page: Page) {
  await page.waitForFunction(() => window.__delu !== undefined && window.__delu.state() !== '{}');
}

/** A first visit: the demo library, the dev proxy provider picked, Getting started closed by its ×. */
export async function open(page: Page) {
  await page.goto('/?debug&ai=proxy');
  await ready(page);
  await click(page, 'gs-close-x');
  await page.waitForFunction(() => window.__delu!.bounds('gs-card') === '');
}

/**
 * The centre of a named element, once two frames agree on where it is and a press there would
 * reach it (nothing over it). The canvas twin of Playwright's actionability checks.
 * https://playwright.dev/docs/actionability
 *
 * `hit: false` is for a box with no hit area of its own (a closed comment card: the handler is on
 * a child without a name).
 */
export async function spot(page: Page, selector: string, { hit = true } = {}) {
  const found = await page.waitForFunction(
    ([selector, hit]) => {
      const delu = window.__delu!;
      const raw = delu.bounds(selector);
      const same = window.__e2eSeen === selector + raw;
      window.__e2eSeen = selector + raw;
      if (!raw || !same) return null;
      const b = JSON.parse(raw);
      const at = { x: b.x + b.w / 2, y: b.y + b.h / 2 };
      return !hit || (JSON.parse(delu.hit(at.x, at.y)) as string[]).includes(selector) ? at : null;
    },
    [selector, hit] as const,
    { polling: 'raf' },
  );
  return (await found.jsonValue())!;
}

export async function click(page: Page, selector: string, options?: { hit?: boolean }) {
  const at = await spot(page, selector, options);
  await page.mouse.click(at.x, at.y);
}

/** Where the note's body paints `quote` (its first row). */
export async function words(page: Page, quote: string): Promise<Rect> {
  const found = await page.waitForFunction(
    (quote) => (JSON.parse(window.__delu!.textRects(quote)) as Rect[])[0] ?? null,
    quote,
    { polling: 'raf' },
  );
  return (await found.jsonValue())!;
}

/** The open note's title and block texts. */
export const note = (page: Page): Promise<{ title: string; blocks: string[] }> =>
  page.evaluate(() => JSON.parse(window.__delu!.text()));

/** Delu's comments on the open note. */
export const comments = (page: Page): Promise<Comment[]> =>
  page.evaluate(() => JSON.parse(window.__delu!.state()).notes);

/** "New note" in the sidebar, then the title, Return, and one paragraph. */
export async function newNote(page: Page, title: string, paragraph: string) {
  await click(page, 'sb-new-note');
  await expect.poll(() => note(page)).toEqual({ title: '', blocks: [''] });
  await page.keyboard.type(title);
  await page.keyboard.press('Enter');
  await page.keyboard.type(paragraph);
  await expect.poll(() => note(page)).toEqual({ title, blocks: [paragraph] });
}

/** Nothing left to write, to the note or to the browser's storage. */
export async function saved(page: Page) {
  await page.waitForFunction(() => !window.__delu!.unsaved());
}
