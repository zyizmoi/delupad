import { newNote, note, words } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 8. Three edits of one step each, then every state back and forth, and the saved file.
test('undo and redo walk back and forth through edits', async ({ page, library }) => {
  await open(page);
  const path = 'Essays/Ferry.md';
  library.touched(path);
  await newNote(page, 'Ferry', 'I walked home slowly.', 'The train was late.');
  const states = [(await note(page)).blocks];
  const edit = async (act: () => Promise<void>) => {
    await act();
    await expect.poll(async () => (await note(page)).blocks).not.toEqual(states.at(-1));
    states.push((await note(page)).blocks);
  };
  const pick = async (word: string) => {
    const at = await words(page, word);
    await page.mouse.dblclick(at.x + at.w / 2, at.y + at.h / 2);
  };

  await edit(async () => {
    await pick('slowly');
    await page.keyboard.press('Backspace');
  });
  await edit(async () => {
    await pick('late');
    await page.keyboard.press('ControlOrMeta+x');
  });
  await edit(async () => {
    await pick('walked');
    await page.keyboard.type('ran');
  });
  const last = await library.file(path);

  // Typing "ran" over a word is one step or a few; the two cuts are one step each.
  const back = async (key: string, want: string[]) => {
    for (let n = 0; n < 4; n++) {
      await page.keyboard.press(key);
      if (JSON.stringify((await note(page)).blocks) === JSON.stringify(want)) return;
    }
    expect((await note(page)).blocks).toEqual(want);
  };
  for (const want of states.slice(0, -1).reverse()) await back('ControlOrMeta+z', want);
  await expect.poll(() => library.file(path)).toBe(states[0].join('\n\n') + '\n');
  for (const want of states.slice(1)) await back('ControlOrMeta+Shift+z', want);
  await expect.poll(() => library.file(path)).toBe(last);
});
