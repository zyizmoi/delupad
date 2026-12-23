import { newNote, note, ready, saved, words } from '../support/app';
import { expect, open, test } from '../support/test';

/** The device folders the library holds, by their names: one for each device that wrote here. */
const devices = (files: Map<string, Buffer>) =>
  [...new Set([...files.keys()].flatMap((p) => /^\.delu\/library\/(?:meta|local)\/([^/]+)\//.exec(p)?.[1] ?? []))].sort();

// The page goes away while a title is half typed: the file keeps its name, and the letters are
// kept beside the library for the next visit, by this device: the browser stays one.
test('the letters of a half-typed title come back after a reload', async ({ page, library }) => {
  await open(page);
  const wall = 'Essays/Harbour wall.md';
  const renamed = 'Essays/Harbour wall east.md';
  library.touched(wall, renamed);
  await newNote(page, 'Harbour wall', 'Stones.');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('End');
  await page.keyboard.type(' east');
  await expect.poll(() => note(page)).toEqual({ title: 'Harbour wall east', blocks: ['Stones.'] });
  const kept = [...(await library.now())].filter(([path]) => path.includes('/titles/'));
  expect(kept.map(([, bytes]) => bytes.toString())).toEqual(['Harbour wall east']);
  const before = devices(await library.now());

  await page.reload();
  await ready(page);
  await expect.poll(() => note(page)).toEqual({ title: 'Harbour wall east', blocks: ['Stones.'] });
  expect(await library.file(wall)).toBe('Stones.\n');
  await library.checkUntouched();

  // They go on writing: the title is finished, so the file takes its name. What this visit writes
  // goes where the last one wrote: no folder for a new device.
  const at = await words(page, 'Stones');
  await page.mouse.click(at.x + at.w - 1, at.y + at.h / 2);
  await page.keyboard.press('End');
  await page.keyboard.type(' More.');
  await expect.poll(() => library.file(renamed)).toBe('Stones. More.\n');
  expect(await library.file(wall)).toBeUndefined();
  expect(devices(await library.now())).toEqual(before);
});

// A browser that refuses the page its storage: every visit is a new device, and nothing fails.
test('refused storage: the app starts and writes as before', async ({ page, context, library }) => {
  await context.addInitScript(() => {
    Object.defineProperty(window, 'localStorage', {
      get() {
        throw new DOMException('refused', 'SecurityError');
      },
    });
  });
  await open(page);
  const wall = 'Essays/Harbour wall.md';
  library.touched(wall);
  await newNote(page, 'Harbour wall', 'Stones.');
  await saved(page);
  await page.reload();
  await ready(page);
  await expect.poll(async () => (await note(page)).title).toBe('Harbour wall');
  expect(await library.file(wall)).toBe('Stones.\n');
});
