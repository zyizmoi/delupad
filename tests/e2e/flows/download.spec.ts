import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { click, note, palette, words } from '../support/app';
import { expect, open, test } from '../support/test';

// Added flow: saving a file out of the web build is a browser download.

/** Download ▸ Markdown, and what the browser was handed. */
async function download(page: Page, all = false) {
  await click(page, 'doc-more');
  await click(page, 'dm-download');
  await click(page, 'dm-md');
  if (all) await click(page, 'export-md-all');
  const [file] = await Promise.all([page.waitForEvent('download'), click(page, 'export-md-ok')]);
  return { name: file.suggestedFilename(), bytes: await readFile(await file.path()) };
}

test('a Markdown export downloads the note with its own properties', async ({ page, library }) => {
  await open(page);
  const title = 'A street is a room without a ceiling';
  await palette(page, title);
  await expect.poll(async () => (await note(page)).title).toBe(title);
  const got = await download(page);
  expect(got.name).toBe(`${title}.md`);
  const stored = library.was(`Essays/${title}.md`)!;
  expect(got.bytes.toString('utf8')).toBe(stored.replace(/^delu-id:.*\n/m, ''));

  // With its pictures it is one zip.
  await palette(page, 'The bench survey');
  await expect.poll(async () => (await note(page)).title).toBe('The bench survey');
  const zip = await download(page, true);
  expect(zip.name).toBe('The bench survey.zip');
  expect(zip.bytes.subarray(0, 2).toString()).toBe('PK');
  expect(zip.bytes.includes('The bench survey.assets/The bench survey-1.png')).toBe(true);
});

test('a picture saved from the viewer is a browser download', async ({ page }) => {
  await open(page);
  await palette(page, 'The bench survey');
  await expect.poll(async () => (await note(page)).title).toBe('The bench survey');
  // The picture stands under the method. One press selects it, a second opens the viewer.
  const last = await words(page, 'making you order');
  const picture = { x: last.x + last.w, y: last.y + 170 };
  await page.mouse.click(picture.x, picture.y);
  await page.waitForTimeout(600);
  await page.mouse.click(picture.x, picture.y);
  const [file] = await Promise.all([page.waitForEvent('download'), click(page, 'lb-download')]);
  expect(file.suggestedFilename()).toMatch(/^image\./);
  expect((await readFile(await file.path())).length).toBeGreaterThan(1000);
});
