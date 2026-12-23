import { click, note, words } from '../support/app';
import { expect, open, test } from '../support/test';

// The note a delete leaves on screen was not chosen by the person: the next key is not for it.
test('the key typed after a delete changes no file, and undo brings the note back', async ({ page, library }) => {
  await open(page);
  const path = 'Essays/A street is a room without a ceiling.md';
  const was = library.was(path)!;
  // The caret is in the text when the note goes.
  const { title, blocks } = await note(page);
  const line = await words(page, blocks.find((b) => b.length > 20)!.slice(0, 12));
  await page.mouse.click(line.x + 5, line.y + line.h / 2);

  await click(page, 'doc-more');
  await click(page, 'dm-delete');
  await expect.poll(() => library.file(path)).toBeUndefined();
  await expect.poll(async () => (await note(page)).title).not.toBe(title);
  const neighbour = await note(page);

  await page.keyboard.type('x');
  expect(await library.changes(), 'only the deleted note differs').toEqual([path]);
  expect(await note(page)).toEqual(neighbour);

  await page.keyboard.press('ControlOrMeta+z');
  await expect.poll(() => library.file(path)).toBe(was);
  expect(await library.changes()).toEqual([]);
});
