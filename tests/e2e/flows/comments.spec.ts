import { click, comments, ready, reveal, saved, spot } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 12. The demo note's own comments; no provider, so nothing is read again.
test('dismiss, pin and accept a comment are kept across a reload', async ({ page, library }) => {
  await open(page);
  // Acting on a comment gives the note its `delu-id:` line (BRIEF), and nothing else.
  const path = 'Essays/A street is a room without a ceiling.md';
  library.touched(path);
  const stateOf = async (id: string) => (await comments(page)).find((c) => c.id === id)?.state;
  const open_ = (await comments(page)).filter((c) => c.state === 'Open' && c.title !== '');
  expect(open_.length).toBeGreaterThan(2);
  const [dismiss, pin, accept] = open_.map((c) => c.id);
  const press = async (id: string, key: string, want: string) => {
    await reveal(page, `mn-card-${id}`);
    await click(page, `mn-card-${id}`, { hit: false });
    await page.keyboard.press(key);
    await expect.poll(() => stateOf(id)).toBe(want);
  };

  await press(dismiss, 'd', 'Dismissed');
  await click(page, 'note-undo');
  await expect.poll(() => stateOf(dismiss)).toBe('Open');
  await press(dismiss, 'd', 'Dismissed');
  await press(pin, 'p', 'Pinned');
  await press(accept, 'a', 'Accepted');
  await expect.poll(async () => (await library.file(path))?.replace(/^delu-id: \S+\n/m, '')).toBe(library.was(path));

  await saved(page);
  await page.reload();
  await ready(page);
  await spot(page, 'reader-check');
  await expect.poll(async () => [await stateOf(pin), await stateOf(accept)]).toEqual(['Pinned', 'Accepted']);
  // A dismissed comment stays put away: not listed at all, or listed as dismissed.
  expect((await comments(page)).filter((c) => c.id === dismiss && c.state !== 'Dismissed')).toEqual([]);
});
