import { click, named } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 3. The sidebar has no dragging of notes: a note is moved from its menu.
test('a note moved to another folder keeps every byte', async ({ page, library }) => {
  await open(page);
  const from = 'Essays/A street is a room without a ceiling.md';
  const to = 'Inbox/A street is a room without a ceiling.md';
  library.touched(from, to);
  await click(page, 'doc-more');
  await click(page, 'dm-move');
  await page.keyboard.type('Inbox');
  await click(page, await named(page, 'move-hit-'));
  await click(page, 'move-ok');
  await expect.poll(() => library.file(to)).toBe(library.was(from));
  expect(await library.file(from)).toBeUndefined();
});
