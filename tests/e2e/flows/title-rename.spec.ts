import { click, named, newNote, note, palette, words } from '../support/app';
import { expect, open, test } from '../support/test';

// CONSTITUTION Article 7, on the stored files: a title renames its file once, when it is finished.
test('a title renames its file only when it is finished, and a link follows', async ({ page, library }) => {
  await open(page);
  const untitled = 'Essays/Untitled.md';
  const wall = 'Essays/Harbour wall.md';
  const east = 'Essays/Harbour wall east.md';
  const walk = 'Essays/Walk home.md';
  library.touched(untitled, wall, east, walk);

  // A word typed into an empty title, erased and left: the file keeps its name.
  await click(page, 'sb-new-note');
  await expect.poll(() => note(page)).toEqual({ title: '', blocks: [''] });
  await page.keyboard.press('Enter');
  await page.keyboard.type('two three');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.type('Trash');
  await expect.poll(async () => (await note(page)).title).toBe('Trash');
  expect(await library.changes()).toEqual([untitled]);
  for (let i = 0; i < 'Trash'.length; i++) await page.keyboard.press('Backspace');
  await expect.poll(async () => (await note(page)).title).toBe('');
  const line = await words(page, 'two three');
  await page.mouse.click(line.x + 1, line.y + line.h / 2);
  await page.keyboard.type('One ');
  await expect.poll(() => library.file(untitled)).toBe('One two three\n');
  expect(await library.changes()).toEqual([untitled]);

  // A title typed and not finished moves nothing; Return renames once and the link follows.
  await newNote(page, 'Harbour wall', 'Stones.');
  await newNote(page, 'Walk home', '');
  await page.keyboard.type('See [[Harb');
  await named(page, 'mention-0');
  await page.keyboard.press('Enter');
  await palette(page, 'Harbour wall');
  await words(page, 'Stones.');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('End');
  await page.keyboard.type(' east');
  await expect.poll(async () => (await note(page)).title).toBe('Harbour wall east');
  expect(await library.changes()).toEqual([wall, untitled, walk]);
  expect(await library.file(walk)).toBe('See [[Harbour wall]]\n');
  await page.keyboard.press('Enter');
  await expect.poll(() => library.file(walk)).toBe('See [[Harbour wall east]]\n');
  expect(await library.file(east)).toBe('Stones.\n');
  expect(await library.changes()).toEqual([east, untitled, walk]);
});
