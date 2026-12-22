import { answerSheet, checkMe, newNote, note, state } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 15. The provider says no; the app says why in plain words and leaves the note alone.
for (const [status, says] of [
  [401, /refused your key/],
  [429, /asked Delu to slow down/],
  [500, /AI service is unavailable/],
] as const) {
  test(`a ${status} from the provider is said and nothing else changes`, async ({ page, ai, errors, library }) => {
    errors.allow(new RegExp(`Failed to load resource.*${status}`));
    ai.refuse = status;
    await open(page, { provider: true });
    library.touched('Essays/Rain on the ferry.md');
    const paragraph = 'The deck was empty, so I stood by the rail and counted gulls.';
    await newNote(page, 'Rain on the ferry', paragraph);
    await checkMe(page);
    await answerSheet(page, 'consent-turn-on');
    await expect.poll(async () => (await state(page)).error).toMatch(says);
    expect((await state(page)).notes).toEqual([]);
    expect((await note(page)).blocks).toEqual([paragraph]);
    await expect.poll(() => library.file('Essays/Rain on the ferry.md')).toBe(`${paragraph}\n`);
  });
}
