import { click, named, palette } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 1. A start note of the demo library, with frontmatter and comments of its own.
test('a deleted note comes back from Trash byte for byte', async ({ page, library }) => {
  await open(page);
  const path = 'Essays/A street is a room without a ceiling.md';
  const was = library.was(path)!;
  const trash = async () =>
    [...(await library.now())].filter(([p]) => p.startsWith('.delu/library/trash/')).map(([, bytes]) => bytes.toString());

  await click(page, 'doc-more');
  await click(page, 'dm-delete');
  await expect.poll(() => library.file(path)).toBeUndefined();
  expect(await trash()).toContain(was);

  await palette(page, 'trash');
  const row = await named(page, 'trash-row-');
  await click(page, row, { button: 'right' });
  await click(page, 'tm-restore');
  await named(page, 'confirm-ok');
  await page.keyboard.press('Enter');
  await expect.poll(() => library.file(path)).toBe(was);
  expect(await trash()).not.toContain(was);
});
