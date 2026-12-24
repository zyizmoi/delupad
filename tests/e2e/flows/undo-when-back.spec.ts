import { newNote, note, palette, saved } from '../support/app';
import { expect, open, test } from '../support/test';

test.use({ permissions: ['clipboard-read', 'clipboard-write'] });

test('words cut from one note and pasted in another can still be undone back in the first', async ({ page, library }) => {
  await open(page);
  library.touched('Essays/Packing.md', 'Essays/Bag.md');
  await newNote(page, 'Packing', 'Two shirts and a book.');
  await saved(page);
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.press('ControlOrMeta+x');
  await expect.poll(async () => (await note(page)).blocks).toEqual(['']);
  await newNote(page, 'Bag', '');
  await page.keyboard.press('ControlOrMeta+v');
  await expect.poll(() => library.file('Essays/Bag.md')).toBe('Two shirts and a book.\n');
  await saved(page);

  await palette(page, 'Packing');
  await expect.poll(() => note(page)).toEqual({ title: 'Packing', blocks: [''] });
  await page.keyboard.press('ControlOrMeta+z');
  await expect.poll(async () => (await note(page)).blocks).toEqual(['Two shirts and a book.']);
  await expect.poll(() => library.file('Essays/Packing.md')).toBe('Two shirts and a book.\n');
  expect(await library.file('Essays/Bag.md')).toBe('Two shirts and a book.\n');
});
