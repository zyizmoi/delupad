import { newNote, note, ready, saved } from '../support/app';
import { expect, open, test } from '../support/test';

test('a note typed by hand is still there after a reload', async ({ page, ai, library }) => {
  await open(page);
  const title = 'Rain on the ferry';
  library.touched(`Essays/${title}.md`);
  const paragraph = 'The deck was empty, so I stood by the rail and counted gulls.';
  await newNote(page, title, paragraph);
  await saved(page);

  await page.reload();
  await ready(page);
  await expect.poll(() => note(page)).toEqual({ title, blocks: [paragraph] });
  expect(await library.file(`Essays/${title}.md`)).toBe(`${paragraph}\n`);
  expect([...ai.asked, ...ai.cut]).toEqual([]);
});
