import { newNote, note, ready } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 5. "/" comes through the browser's own text input.
test('the slash menu makes a code block that is saved as one', async ({ page, library }) => {
  await open(page);
  const path = 'Essays/Snippet.md';
  library.touched(path);
  await newNote(page, 'Snippet', '');
  await page.keyboard.type('/code');
  await page.keyboard.press('Enter');
  await page.keyboard.type('let tide = 7;');
  await expect.poll(async () => (await note(page)).blocks).toContain('let tide = 7;');
  await expect.poll(() => library.file(path)).toMatch(/^```.*\nlet tide = 7;\n```\n$/);
  const before = await library.file(path);
  await page.reload();
  await ready(page);
  await expect.poll(async () => (await note(page)).blocks).toContain('let tide = 7;');
  expect(await library.file(path)).toBe(before);
});
