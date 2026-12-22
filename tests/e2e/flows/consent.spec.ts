import { answerSheet, checkMe, newNote, spot, state } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 13. No words are sent until the person says yes.
test('nothing is sent before the yes on the consent sheet', async ({ page, ai, library }) => {
  await open(page, { provider: true });
  library.touched('Essays/Rain on the ferry.md');
  const paragraph = 'The deck was empty, so I stood by the rail and counted gulls.';
  await newNote(page, 'Rain on the ferry', paragraph);

  await checkMe(page);
  // The sheet is up and unanswered: nothing has left.
  await spot(page, 'consent-not-now');
  expect([...ai.asked, ...ai.cut]).toEqual([]);
  await answerSheet(page, 'consent-not-now');
  // The sheet closes over a few frames; wait for it to be gone before asking again.
  await page.waitForFunction(() => window.__delu!.bounds('consent-sheet') === '');
  await expect.poll(async () => (await state(page)).held).toBe('consent');
  expect([...ai.asked, ...ai.cut]).toEqual([]);

  // Asked for again: the sheet comes back, and still nothing has left.
  await checkMe(page);
  await spot(page, 'consent-turn-on');
  expect([...ai.asked, ...ai.cut]).toEqual([]);
  await answerSheet(page, 'consent-turn-on');
  await expect.poll(() => ai.asked.length).toBe(1);
  expect(ai.asked[0]).toContain(paragraph);
});
