import { expect, type Page } from '@playwright/test';

// Delupad draws on one canvas, so there is no HTML to find. The debug-api web build's
// `window.__delu` (apps/delu-pad/src/delu_reader/debug.rs) says where things are and what the
// note holds. It is only ever read here: every action is a mouse or key event from Playwright.

export type Rect = { x: number; y: number; w: number; h: number };
export type Comment = { id: string; state: string; title: string; quote: string; body: string; thread: { mine: boolean; body: string }[] };
export type State = {
  note: string;
  status: string;
  statusText: string;
  error: string | null;
  held: string | null;
  notes: Comment[];
  highlights: unknown[];
};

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

/** A wait that ran out says what it waited for. */
const because = (what: string) => (cause: Error) => {
  throw new Error(`${what}\n${cause.message}`, { cause });
};

/** Waits for the app to have a window that answers. */
export async function ready(page: Page) {
  // The first paint compiles the whole app, several browsers at once: longer than a step.
  await page.waitForFunction(() => window.__delu !== undefined && window.__delu.state() !== '{}', undefined, {
    timeout: 45_000,
  });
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
  ).catch(because(`nothing to press at "${selector}"`));
  return (await found.jsonValue())!;
}

export async function click(page: Page, selector: string, { hit = true, button = 'left' as 'left' | 'right' } = {}) {
  const at = await spot(page, selector, { hit });
  await page.mouse.click(at.x, at.y, { button });
}

/** The first painted element whose name starts with `prefix`, for names that carry an id. */
export async function named(page: Page, prefix: string) {
  const found = await page.waitForFunction(
    (prefix) => {
      for (let y = 4; y < innerHeight; y += 6)
        for (let x = 20; x < innerWidth; x += 50) {
          const name = (JSON.parse(window.__delu!.hit(x, y)) as string[]).find((n) => n.startsWith(prefix));
          if (name) return name;
        }
      return null;
    },
    prefix,
    { polling: 100 },
  ).catch(because(`nothing named "${prefix}…" is painted`));
  return (await found.jsonValue())!;
}

/** The app's status: the open note, the comments, what holds a read back. */
export const state = (page: Page): Promise<State> => page.evaluate(() => JSON.parse(window.__delu!.state()));

/** Scrolls with the wheel until a named element is inside the window. */
export async function reveal(page: Page, selector: string) {
  const { width, height } = page.viewportSize()!;
  await page.mouse.move(width / 2, height / 2);
  await expect
    .poll(async () => {
      const raw = await page.evaluate((selector) => window.__delu!.bounds(selector), selector);
      const box: Rect | undefined = raw ? JSON.parse(raw) : undefined;
      if (box && box.y > 50 && box.y + box.h < height - 40) return true;
      await page.mouse.wheel(0, box && box.y <= 50 ? -200 : 200);
      return false;
    }, { message: `scroll to "${selector}"` })
    .toBe(true);
}

/** Check me, unless the consent sheet already came up by itself for an automatic read. */
export async function checkMe(page: Page) {
  if (!(await page.evaluate(() => window.__delu!.bounds('consent-sheet')))) await click(page, 'reader-check');
}

/**
 * Answers the permission sheet. It takes no press until it has stood still for half a second
 * (`STILL` in delu_consent.rs), so that a double click on what opened it is no answer.
 */
export async function answerSheet(page: Page, selector: 'consent-turn-on' | 'consent-not-now') {
  await spot(page, selector);
  await page.waitForTimeout(700);
  await click(page, selector);
}

/** A finger's tap on a named element. */
export async function tap(page: Page, selector: string) {
  const at = await spot(page, selector);
  await page.touchscreen.tap(at.x, at.y);
}

/** Where the note's body paints `quote` (its first row). */
export async function words(page: Page, quote: string): Promise<Rect> {
  const found = await page.waitForFunction(
    (quote) => (JSON.parse(window.__delu!.textRects(quote)) as Rect[])[0] ?? null,
    quote,
    { polling: 'raf' },
  ).catch(because(`the note does not paint "${quote}"`));
  return (await found.jsonValue())!;
}

/** Whether the last frame painted `quote` in the note's body. A folded line is not painted. */
export const shows = (page: Page, quote: string): Promise<boolean> =>
  page.evaluate((quote) => JSON.parse(window.__delu!.textRects(quote)).length > 0, quote);

/**
 * From an empty first paragraph, by keys: a line, a Toggle from the "/" menu with a line inside it,
 * and a line below. Returns the Markdown that makes.
 */
export async function typeToggle(page: Page) {
  await page.keyboard.type('above\n/toggle');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Sources\nfolded words\n\nbelow');
  await expect.poll(async () => (await note(page)).blocks).toEqual(['above', '', 'Sources', 'folded words', 'below']);
  return 'above\n\n> [!note]-\n> Sources\n>\n> folded words\n\nbelow\n';
}

/** The open note's title and block texts. */
export const note = (page: Page): Promise<{ title: string; blocks: string[] }> =>
  page.evaluate(() => JSON.parse(window.__delu!.text()));

/** Delu's comments on the open note. */
export const comments = (page: Page): Promise<Comment[]> =>
  page.evaluate(() => JSON.parse(window.__delu!.state()).notes);

/** "New note" in the sidebar, then the title, Return, and the paragraphs. */
export async function newNote(page: Page, title: string, ...paragraphs: string[]) {
  // The app drops a second press within 400 ms of the last, as a double click would make two
  // notes (app.rs, button_new_allowed). Only a script types a note that fast; the save that
  // follows the typing takes longer.
  await saved(page);
  await click(page, 'sb-new-note');
  await expect.poll(() => note(page)).toEqual({ title: '', blocks: [''] });
  await page.keyboard.type(title);
  await page.keyboard.press('Enter');
  await page.keyboard.type(paragraphs.join('\n'));
  await expect.poll(() => note(page)).toEqual({ title, blocks: paragraphs });
}

/** The palette: type what to look for, then Return takes the first row. */
export async function palette(page: Page, query: string) {
  await page.keyboard.press('ControlOrMeta+k');
  await page.keyboard.type(query);
  await page.keyboard.press('Enter');
}

/** Nothing left to write, to the note or to the browser's storage. */
export async function saved(page: Page) {
  await page.waitForFunction(() => !window.__delu!.unsaved());
}
