import { newNote, note, ready, saved } from '../support/app';
import { expect, open, test } from '../support/test';

// The page goes away while a title is half typed: the file keeps its name, and the letters are
// kept beside the library for the next visit.
test('the letters of a half-typed title come back after a reload', async ({ page, library }) => {
  await open(page);
  const wall = 'Essays/Harbour wall.md';
  library.touched(wall);
  await newNote(page, 'Harbour wall', 'Stones.');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('End');
  await page.keyboard.type(' east');
  await expect.poll(() => note(page)).toEqual({ title: 'Harbour wall east', blocks: ['Stones.'] });
  const kept = [...(await library.now())].filter(([path]) => path.includes('/titles/'));
  expect(kept.map(([, bytes]) => bytes.toString())).toEqual(['Harbour wall east']);
  await saved(page);

  await page.reload();
  await ready(page);
  await expect.poll(async () => (await note(page)).blocks).toEqual(['Stones.']);
  expect(await library.file(wall)).toBe('Stones.\n');
  await library.checkUntouched();

  // Fault: the letters are stored under this device's id (`.delu/library/local/<id>/titles/`), and
  // the web build does not keep that id: every page load makes a new one and looks past them.
  test.fail();
  expect((await note(page)).title).toBe('Harbour wall east');
});
