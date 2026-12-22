import { expect, test } from '@playwright/test';
import { newNote, note, open, words } from '../support/app';
import { fakeAi } from '../support/fake-ai';

test('a dragged word moves, and undo puts it back', async ({ page, context, baseURL }) => {
  await fakeAi(context, new URL(baseURL!).origin);
  await open(page);
  const before = 'I walked home slowly after the late train.';
  const after = 'I slowly walked home after the late train.';
  await newNote(page, 'Ferry', before);

  // Select the word, then press elsewhere in it: the app counts a press within 5 px and
  // 400 ms of the last one as a further click, and a third click takes the paragraph.
  const word = await words(page, 'slowly');
  const y = word.y + word.h / 2;
  await page.mouse.dblclick(word.x + word.w * 0.75, y);
  await page.mouse.move(word.x + word.w * 0.25, y);
  await page.mouse.down();
  const to = await words(page, 'walked');
  await page.mouse.move(to.x + 1, to.y + to.h / 2, { steps: 10 });
  // The drop preview has found the gap before "walked".
  await page.waitForFunction((offset) => JSON.parse(window.__delu!.drag()).slot === offset, before.indexOf('walked'));
  await page.mouse.up();
  await expect.poll(() => note(page)).toEqual({ title: 'Ferry', blocks: [after] });

  await page.keyboard.press('ControlOrMeta+z');
  await expect.poll(() => note(page)).toEqual({ title: 'Ferry', blocks: [before] });
});
