import { click, newNote, ready, shows, typeToggle, words } from '../support/app';
import { expect, open, test } from '../support/test';

// Folding is the view's alone: the file is not written. The touch twin is in touch.spec.ts.
test('a Toggle folded by a click leaves its file, stays folded after a reload, and Find opens it', async ({
  page,
  library,
}) => {
  await open(page);
  const path = 'Essays/Packing.md';
  library.touched(path);
  await newNote(page, 'Packing', '');
  const markdown = await typeToggle(page);
  await expect.poll(() => library.file(path)).toBe(markdown);
  const bytes = (await library.now()).get(path)!;
  const same = async () => expect((await library.now()).get(path)!.equals(bytes), 'the file is not written').toBe(true);
  await expect.poll(() => shows(page, 'folded words')).toBe(true);

  await click(page, 'toggle-chevron');
  await expect.poll(() => shows(page, 'folded words')).toBe(false);
  expect(await shows(page, 'Sources')).toBe(true);
  await same();

  await page.reload();
  await ready(page);
  await words(page, 'below');
  expect(await shows(page, 'folded words')).toBe(false);
  await same();

  await page.keyboard.press('ControlOrMeta+f');
  await page.keyboard.type('folded words');
  await expect.poll(() => shows(page, 'folded words')).toBe(true);
  await same();
});
