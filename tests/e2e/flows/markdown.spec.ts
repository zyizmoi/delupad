import { click, newNote, note, ready, saved, words } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 4.
test('Markdown typed as shortcuts is saved as Markdown', async ({ page, library }) => {
  await open(page);
  const path = 'Essays/Morning list.md';
  library.touched(path);
  await newNote(page, 'Morning list', '');
  await page.keyboard.type('# Morning\n- apples\npears\n\n[] call Ines\nwater plants\n\n1. first\n\n> said\n\ndone');
  const markdown = '# Morning\n\n- apples\n- pears\n- [ ] call Ines\n- [ ] water plants\n\n1. first\n\n> said\n\ndone\n';
  await expect.poll(() => library.file(path)).toBe(markdown);

  // The to-do's box sits left of its words.
  const todo = await words(page, 'call Ines');
  await page.mouse.click(todo.x - 23, todo.y + todo.h / 2);
  const ticked = markdown.replace('- [ ] call Ines', '- [x] call Ines');
  await expect.poll(() => library.file(path)).toBe(ticked);

  const blocks = await note(page);
  await page.reload();
  await ready(page);
  await expect.poll(() => note(page)).toEqual(blocks);
  expect(await library.file(path)).toBe(ticked);
});
