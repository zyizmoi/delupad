import { click, comments, note, palette, ready, reveal, saved, state, words, type Comment } from '../support/app';
import { expect, open, test } from '../support/test';
import type { BrowserContext, Page } from '@playwright/test';

// Flow 18. The library's Web Lock goes to one tab (apps/delu-pad/src/web/persist.js).
/** What was said on each comment and where it stands; not which card is open. */
const said = (cards: Comment[]) =>
  cards.map(({ id, state, title, quote, body, thread }) => ({ id, state, title, quote, body, thread }));

async function secondTab(context: BrowserContext) {
  const second = await context.newPage();
  await second.goto('/?debug');
  await ready(second);
  await expect.poll(() => second.evaluate(() => document.body.innerText)).toContain('open in another tab');
  return second;
}

async function typeAt(page: Page, quote: string, text: string) {
  const at = await words(page, quote);
  await page.mouse.click(at.x + 1, at.y + at.h / 2);
  await page.keyboard.type(text);
}

test.describe(() => {
  test.use({ permissions: ['clipboard-read', 'clipboard-write'] });

test('a second tab changes nothing', async ({ page, context }) => {
  await open(page);
  const device = () => page.evaluate(() => localStorage.getItem('delu.device'));
  const named = await device();
  expect(named).toContain('"id"');
  const second = await secondTab(context);
  // The same browser is the same device: the second tab names no new one.
  expect(await device()).toBe(named);
  const before = await note(second);
  const kept = await comments(second);
  const unchanged = async (after: string) => expect(await note(second), `after ${after}`).toEqual(before);
  const highlights = (await state(second)).highlights;
  await typeAt(second, 'I have started', 'Never saved. ');
  await unchanged('typing');
  await second.evaluate(() => navigator.clipboard.writeText('Pasted and never saved. '));
  await second.keyboard.press('ControlOrMeta+v');
  await unchanged('paste');
  const word = await words(second, 'started');
  await second.mouse.dblclick(word.x + word.w / 2, word.y + word.h / 2);
  // A read-only page offers no selection toolbar; the shortcut is the way in.
  await second.keyboard.press('ControlOrMeta+Shift+y');
  expect((await state(second)).highlights, 'after Highlight').toEqual(highlights);
  await second.keyboard.press('Escape');
  await click(second, 'sb-new-note');
  await unchanged('New note');
  await click(second, 'doc-more');
  await click(second, 'dm-delete');
  await unchanged('Delete');
  const card = kept.find((c) => c.state === 'Open' && c.title !== '')!;
  await reveal(second, `mn-card-${card.id}`);
  await click(second, `mn-card-${card.id}`, { hit: false });
  await second.keyboard.press('d');
  expect(said(await comments(second)), 'after dismissing a comment').toEqual(said(kept));
  // Argue back opens no field: there is nothing to type into and lose.
  await second.keyboard.press('r');
  await second.keyboard.type('Never saved either.');
  await second.keyboard.press('Enter');
  expect(said(await comments(second)), 'after Argue back').toEqual(said(kept));
  expect(await note(page)).toEqual(before);
  // The library check at the end reads what is stored: every note as it was.
});
});

// A tab that crashed counts as closed: the browser releases its locks either way.
for (const how of ['closes', 'crashes'] as const) {
  test(`the second tab takes over when the first ${how}`, async ({ page, context, library, errors }) => {
    errors.allow(/^the page crashed$/);
    await open(page);
    const second = await secondTab(context);
    // Looking around in the second tab makes the app write files of its own, never the person's.
    await palette(second, 'Ferry');
    await typeAt(page, 'I have started', 'Kept from the first tab. ');
    await saved(page);
    const wrote = await note(page);
    const changed = await library.changes();
    expect(changed).toHaveLength(1);
    library.touched(...changed);

    const reloaded = second.waitForEvent('load', { timeout: 10_000 });
    if (how === 'closes') await page.close();
    else {
      const devtools = await context.newCDPSession(page);
      void devtools.send('Page.crash').catch(() => {});
    }
    await reloaded;
    if (how === 'crashes') await page.close();
    await ready(second);
    // It comes back on the note it showed; the first tab's words are in theirs.
    await palette(second, wrote.title);
    await expect.poll(() => note(second)).toEqual(wrote);
    // It leads now: what is typed here is stored, beside what the first tab wrote.
    await typeAt(second, 'I have started', 'Then from the second. ');
    await saved(second);
    const stored = await library.file(changed[0]);
    expect(stored).toContain('Kept from the first tab. ');
    expect(stored).toContain('Then from the second. ');
  });
}
