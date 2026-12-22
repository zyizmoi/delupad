import { note, ready, words } from '../support/app';
import { expect, open, test } from '../support/test';
import type { BrowserContext } from '@playwright/test';

// Flow 18.
async function secondTab(context: BrowserContext) {
  const second = await context.newPage();
  await second.goto('/?debug');
  await ready(second);
  await expect.poll(() => second.evaluate(() => document.body.innerText)).toContain('open in another tab');
  return second;
}

test('a second tab says it is read-only and writes nothing', async ({ page, context }) => {
  await open(page);
  const second = await secondTab(context);
  const before = await note(second);
  const at = await words(second, 'I have started');
  await second.mouse.click(at.x + 1, at.y + at.h / 2);
  await second.keyboard.type('Never saved. ');
  // Neither tab takes the words: the second is read-only, the first never saw them.
  expect(await note(second)).toEqual(before);
  expect(await note(page)).toEqual(before);
  // The library check at the end reads what is stored: every note as it was.
});

test('the second tab takes over when the first closes', async ({ page, context }) => {
  await open(page);
  const second = await secondTab(context);
  test.fail(
    true,
    'Known fault: the tab that never led keeps the files the app itself wrote while loading ' +
      '(web/storage.rs, tab_can_lead), so it says it has unsaved edits and never takes over.',
  );
  const reloaded = second.waitForEvent('load', { timeout: 10_000 });
  await page.close();
  await reloaded;
});
