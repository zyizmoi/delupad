import { named, note, ready, shows, spot, state, tap, typeToggle, words } from '../support/app';
import { expect, test } from '../support/test';

// The phone layout, by touch (the "touch" project: 390 x 844).
test('a note made by touch: a word is held and dragged, undone, and Connections opens and closes', async ({
  page,
  context,
  library,
}) => {
  await page.goto('/?debug');
  await ready(page);
  await library.mark();

  await spot(page, 'lib-search');
  await tap(page, 'lib-new');
  await tap(page, 'gs-close-x');
  const before = 'I walked home slowly after the train.';
  const after = 'I walked home after the train. slowly';
  await expect.poll(() => note(page)).toEqual({ title: '', blocks: [''] });
  await page.keyboard.type('Phone day\n' + before);
  await expect.poll(() => note(page)).toEqual({ title: 'Phone day', blocks: [before] });
  await expect.poll(async () => (await state(page)).note).toMatch(/Phone day\.md$/);
  const path = (await state(page)).note;
  library.touched(path);

  // Real touch events: Playwright's touchscreen only taps, so the hold and the drag go through
  // the browser's own input protocol. https://chromedevtools.github.io/devtools-protocol/tot/Input/
  const cdp = await context.newCDPSession(page);
  const touch = (type: 'touchStart' | 'touchMove' | 'touchEnd', x = 0, y = 0) =>
    cdp.send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x, y }] });
  const word = await words(page, 'slowly');
  const from = { x: word.x + word.w / 2, y: word.y + word.h / 2 };
  const end = await words(page, 'train.');
  const to = { x: end.x + end.w - 2, y: end.y + end.h / 2 };
  // A first hold selects the word.
  await touch('touchStart', from.x, from.y);
  await named(page, 'selection-bar');
  await touch('touchEnd');
  // A second hold, on the selection, lifts it; then it follows the finger.
  await touch('touchStart', from.x, from.y);
  await page.waitForFunction(() => window.__delu!.drag() !== '{}');
  for (let i = 1; i <= 12; i++) {
    await touch('touchMove', from.x + ((to.x - from.x) * i) / 12, from.y + ((to.y - from.y) * i) / 12);
  }
  await page.waitForFunction((slot) => JSON.parse(window.__delu!.drag()).slot === slot, before.length);
  await touch('touchEnd');
  await expect.poll(() => note(page)).toEqual({ title: 'Phone day', blocks: [after] });

  await tap(page, 'toast-action');
  await expect.poll(() => note(page)).toEqual({ title: 'Phone day', blocks: [before] });
  await expect.poll(() => library.file(path)).toContain(before);

  await tap(page, 'phone-conn');
  await spot(page, 'gx-panel-sheet', { hit: false });
  await tap(page, 'cx-close');
  await page.waitForFunction(() => window.__delu!.bounds('gx-panel-sheet') === '');
});

test('a Toggle folded by a tap leaves its file and stays folded after a reload', async ({ page, library }) => {
  await page.goto('/?debug');
  await ready(page);
  await library.mark();

  await spot(page, 'lib-search');
  await tap(page, 'lib-new');
  await tap(page, 'gs-close-x');
  await expect.poll(() => note(page)).toEqual({ title: '', blocks: [''] });
  await page.keyboard.type('Packing\n');
  const markdown = await typeToggle(page);
  await expect.poll(async () => (await state(page)).note).toMatch(/Packing\.md$/);
  const path = (await state(page)).note;
  library.touched(path);
  await expect.poll(() => library.file(path)).toBe(markdown);
  const bytes = (await library.now()).get(path)!;
  const same = async () => expect((await library.now()).get(path)!.equals(bytes), 'the file is not written').toBe(true);
  await expect.poll(() => shows(page, 'folded words')).toBe(true);

  await tap(page, 'toggle-chevron');
  await expect.poll(() => shows(page, 'folded words')).toBe(false);
  expect(await shows(page, 'Sources')).toBe(true);
  await same();

  await page.reload();
  await ready(page);
  await words(page, 'below');
  expect(await shows(page, 'folded words')).toBe(false);
  await same();
});
