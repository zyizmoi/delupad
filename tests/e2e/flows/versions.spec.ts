import { click, newNote, note, ready, saved, spot } from '../support/app';
import { expect, open, test } from '../support/test';
import type { Page } from '@playwright/test';

// Added flow: Restore this version is an edit the person can take back.

const blocks = async (page: Page) => (await note(page)).blocks;

/** The oldest version, from the note's sheet, put back. */
async function restore(page: Page) {
  await click(page, 'doc-more');
  await click(page, 'dm-note');
  await click(page, 'note-tab-history');
  await click(page, 'note-version-0');
  await click(page, 'history-restore');
}

test('a restored version is taken back by Undo and by the keys', async ({ page, library }) => {
  await open(page);
  const path = 'Essays/Ferry.md';
  library.touched(path);
  await newNote(page, 'Ferry', 'First.');
  await saved(page);
  // A text the app reads is kept at the next save: the version this flow restores.
  await page.reload();
  await ready(page);
  await expect.poll(() => blocks(page)).toEqual(['First.']);
  await page.keyboard.press('ControlOrMeta+ArrowDown');
  await page.keyboard.type(' More.');
  await expect.poll(() => blocks(page)).toEqual(['First. More.']);
  await saved(page);

  await restore(page);
  await expect.poll(() => blocks(page)).toEqual(['First.']);
  await expect.poll(() => library.file(path)).toBe('First.\n');
  await click(page, 'toast-action');
  await expect.poll(() => blocks(page)).toEqual(['First. More.']);
  await expect.poll(() => library.file(path)).toBe('First. More.\n');

  // Typing on takes the message away, so its Undo cannot take the typing.
  await restore(page);
  await expect.poll(() => blocks(page)).toEqual(['First.']);
  await spot(page, 'toast-action');
  await page.keyboard.press('ControlOrMeta+ArrowDown');
  await page.keyboard.type(' Typed.');
  await page.waitForFunction(() => window.__delu!.bounds('toast-action') === '');
  const typed = await blocks(page);
  for (let n = 0; n < 4 && JSON.stringify(await blocks(page)) !== '["First."]'; n++) {
    await page.keyboard.press('ControlOrMeta+z');
  }
  expect(await blocks(page)).toEqual(['First.']);
  expect(typed).not.toEqual(['First.']);
  await page.keyboard.press('ControlOrMeta+z');
  await expect.poll(() => blocks(page)).toEqual(['First. More.']);
});
