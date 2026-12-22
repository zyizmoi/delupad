import { click, named, newNote, note, palette, words } from '../support/app';
import { expect, open, test } from '../support/test';

// Flows 2, 10 and 11: a link made with the picker, a note found with the palette, the link
// followed and Back, then a rename that rewrites the link.
test('renaming a note rewrites the links to it and nothing else', async ({ page, library }) => {
  await open(page);
  const wall = 'Essays/Harbour wall.md';
  const walk = 'Essays/Walk home.md';
  const renamed = 'Essays/Harbour wall east.md';
  library.touched(wall, walk, renamed);

  await newNote(page, 'Harbour wall', 'Stones.');
  await newNote(page, 'Walk home', '');
  await page.keyboard.type('See [[Harb');
  await named(page, 'mention-0');
  await page.keyboard.press('Enter');
  await page.keyboard.type(' tonight.');
  await expect.poll(() => library.file(walk)).toBe('See [[Harbour wall]] tonight.\n');

  const link = await words(page, 'Harbour wall');
  await page.mouse.click(link.x + 20, link.y + link.h / 2);
  await expect.poll(() => note(page)).toEqual({ title: 'Harbour wall', blocks: ['Stones.'] });
  await page.keyboard.press('ControlOrMeta+[');
  await expect.poll(async () => (await note(page)).title).toBe('Walk home');

  await palette(page, 'Harbour wall');
  await expect.poll(async () => (await note(page)).title).toBe('Harbour wall');
  await words(page, 'Stones.');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('End');
  await page.keyboard.type(' east');
  await page.keyboard.press('Enter');
  await expect.poll(() => library.file(renamed)).toBe('Stones.\n');
  await expect.poll(() => library.file(walk)).toBe('See [[Harbour wall east]] tonight.\n');
  expect(await library.file(wall)).toBeUndefined();
});
