import { click, newNote, note, ready, state, words } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 6.
test('a highlight and a note on words are kept, and the words are unchanged', async ({ page, library }) => {
  await open(page);
  const path = 'Essays/Ferry.md';
  library.touched(path);
  const paragraph = 'The deck was empty, so I stood by the rail.';
  await newNote(page, 'Ferry', paragraph);
  const pick = async (word: string) => {
    const at = await words(page, word);
    await page.mouse.dblclick(at.x + at.w / 2, at.y + at.h / 2);
  };

  await pick('empty');
  await click(page, 'tb-highlight');
  await expect.poll(async () => (await state(page)).highlights).toHaveLength(1);
  await pick('rail');
  await click(page, 'tb-note');
  await page.keyboard.type('Which rail?');
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await state(page)).notes).toMatchObject([{ quote: 'rail', body: 'Which rail?' }]);
  const kept = await state(page);

  // The note's file gains an id in its frontmatter; its words are the same.
  const frontmatter = /^---\ndelu-id: \S+\n---\n/;
  await expect.poll(() => library.file(path)).toMatch(frontmatter);
  expect((await library.file(path))!.replace(frontmatter, '')).toBe(`${paragraph}\n`);

  await page.reload();
  await ready(page);
  await expect.poll(async () => (await state(page)).highlights).toEqual(kept.highlights);
  expect((await state(page)).notes).toMatchObject([{ quote: 'rail', body: 'Which rail?' }]);
  expect((await note(page)).blocks).toEqual([paragraph]);
});
