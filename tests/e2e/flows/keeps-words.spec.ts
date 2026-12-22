import { expect, test } from '@playwright/test';
import { newNote, note, open, ready, saved } from '../support/app';
import { fakeAi } from '../support/fake-ai';

test('a note typed by hand is still there after a reload', async ({ page, context, baseURL }) => {
  const ai = await fakeAi(context, new URL(baseURL!).origin);
  await open(page);
  const title = 'Rain on the ferry';
  const paragraph = 'The deck was empty, so I stood by the rail and counted gulls.';
  await newNote(page, title, paragraph);
  await saved(page);

  await page.reload();
  await ready(page);
  await expect.poll(() => note(page)).toEqual({ title, blocks: [paragraph] });
  expect(ai.asked).toEqual([]);
});
