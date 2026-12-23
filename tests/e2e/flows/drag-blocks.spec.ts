import { newNote, note, spot, words } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 7. Only the result of a drop and of undo is checked, not what shows while held.
const paragraphs = ['Alpha one two.', 'Bravo three four.', 'Charlie five six.'];
const path = 'Essays/Tides.md';
const markdown = paragraphs.join('\n\n') + '\n';
const everyWord = (blocks: string[]) => blocks.join(' ').split(/\s+/).filter(Boolean).sort();

test('a paragraph dragged by its handle moves, and undo puts it back', async ({ page, library }) => {
  await open(page);
  library.touched(path);
  await newNote(page, 'Tides', ...paragraphs);

  const first = await words(page, 'Alpha');
  await page.mouse.move(first.x + 10, first.y + first.h / 2);
  const handle = await spot(page, 'block-handle');
  await page.mouse.move(handle.x, handle.y);
  await page.mouse.down();
  const last = await words(page, 'Charlie');
  await page.mouse.move(last.x + 40, last.y + last.h + 6, { steps: 12 });
  await page.mouse.up();
  const moved = [paragraphs[1], paragraphs[2], paragraphs[0]];
  await expect.poll(async () => (await note(page)).blocks).toEqual(moved);
  await expect.poll(() => library.file(path)).toBe(moved.join('\n\n') + '\n');

  await page.keyboard.press('ControlOrMeta+z');
  await expect.poll(async () => (await note(page)).blocks).toEqual(paragraphs);
  await expect.poll(() => library.file(path)).toBe(markdown);
});

test('several paragraphs dragged keep every word once, and undo puts them back', async ({ page, library }) => {
  await open(page);
  library.touched(path);
  await newNote(page, 'Tides', ...paragraphs);

  // From the middle of the first paragraph to the middle of the second.
  const from = await words(page, 'one');
  const to = await words(page, 'three');
  await page.mouse.move(from.x + 1, from.y + from.h / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + to.w - 1, to.y + to.h / 2, { steps: 10 });
  await page.mouse.up();
  // Drag the selection to the end of the last paragraph.
  const held = await words(page, 'two.');
  await page.mouse.move(held.x + 5, held.y + held.h / 2);
  await page.mouse.down();
  const end = await words(page, 'six.');
  // Below the last line: after the last paragraph.
  await page.mouse.move(end.x + end.w - 1, end.y + end.h + 12, { steps: 14 });
  await page.mouse.up();

  await expect.poll(async () => (await note(page)).blocks).not.toEqual(paragraphs);
  const blocks = (await note(page)).blocks;
  expect(everyWord(blocks)).toEqual(everyWord(paragraphs));
  // The run is at the end now, after what stayed.
  expect(blocks.join(' ').replace(/\s+/g, ' ')).toBe('Alpha four. Charlie five six. one two. Bravo three');
  await expect.poll(async () => everyWord([(await library.file(path))!])).toEqual(everyWord(paragraphs));

  await page.keyboard.press('ControlOrMeta+z');
  await expect.poll(async () => (await note(page)).blocks).toEqual(paragraphs);
  await expect.poll(() => library.file(path)).toBe(markdown);
});
