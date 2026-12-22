import { answerSheet, checkMe, click, comments, newNote, note } from '../support/app';
import { expect, open, test } from '../support/test';

test('Check me shows a comment that can be answered and accepted', async ({ page, ai, library }) => {
  const comment = {
    quote: 'counted gulls',
    title: 'Why gulls?',
    body: 'A reader may not see why the gulls matter.',
    question: 'What did counting them give you?',
  };
  const answer = 'What would you tell someone who saw none?';
  ai.comments = [comment];
  ai.reply = answer;
  await open(page, { provider: true });
  library.touched('Essays/Rain on the ferry.md');
  const paragraph = 'The deck was empty, so I stood by the rail and counted gulls.';
  await newNote(page, 'Rain on the ferry', paragraph);

  await checkMe(page);
  await answerSheet(page, 'consent-turn-on');
  await expect.poll(() => comments(page)).toMatchObject([
    { state: 'Open', title: comment.title, quote: comment.quote, body: comment.body },
  ]);
  expect(ai.asked).toHaveLength(1);
  expect(ai.asked[0]).toContain(paragraph);
  const { id } = (await comments(page))[0];

  await click(page, `mn-card-${id}`, { hit: false });
  await click(page, 'note-argue');
  const reply = 'They were the only thing moving.';
  await page.keyboard.type(reply);
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await comments(page))[0].thread).toEqual([
    { mine: true, body: reply },
    { mine: false, body: answer },
  ]);

  await click(page, 'note-accept');
  await expect.poll(() => comments(page)).toMatchObject([{ id, state: 'Accepted' }]);
  // Delu never writes the note's text.
  expect((await note(page)).blocks).toEqual([paragraph]);
});
