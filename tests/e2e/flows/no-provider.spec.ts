import { click, named, newNote, state } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 14.
test('with no provider Check me sends nothing and says where to set one up', async ({ page, ai, library }) => {
  await open(page);
  library.touched('Essays/Rain on the ferry.md');
  await newNote(page, 'Rain on the ferry', 'The deck was empty, so I stood by the rail and counted gulls.');
  await click(page, 'reader-check');
  await expect.poll(async () => (await state(page)).held).toBe('no provider ready');
  await named(page, 'toaster');
  expect(ai.asked).toEqual([]);
  expect(ai.cut).toEqual([]);
});
