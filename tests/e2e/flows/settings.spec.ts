import { click, newNote, ready, reveal, saved, spot, words } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 16. Wide enough that a page width shows: at 1280 the comment margin's room sets the column.
test.use({ viewport: { width: 1600, height: 900 } });

test('the theme, text size and page width picked are there after a reload', async ({ page, library }) => {
  await open(page);
  const prefs = async () => JSON.parse((await library.file('.delu/library/preferences.json')) ?? '{}');
  // The app notes the look it draws with for the page's loader (src/settings.rs).
  const look = () => page.evaluate(() => localStorage.getItem('delu.look'));
  await expect.poll(look).toBe('light');
  const before = await prefs();

  await click(page, 'sidebar-settings');
  await click(page, 'settings-nav-Appearance');
  await click(page, 'appearance-2');
  await expect.poll(look).toBe('dark');
  await reveal(page, 'doc-size-3');
  await click(page, 'doc-size-3');
  await click(page, 'settings-close');
  await expect.poll(prefs).not.toEqual(before);
  const picked = await prefs();
  expect(picked).toMatchObject({ doc_size: expect.any(String) });

  // Page width is the note's own, from its menu. A note without comments, so the margin does not
  // set the column: a full-width page starts its lines further left.
  library.touched('Essays/Wide page.md');
  await newNote(page, 'Wide page', 'The tide was out and the whole harbour smelled of weed and diesel.');
  const left = async () => (await words(page, 'The tide')).x;
  const narrow = await left();
  await click(page, 'doc-more');
  await click(page, 'dm-view');
  await click(page, 'dm-view-width');
  // Three choices side by side; "Full width" is the third.
  const panel = await spot(page, 'dm-width-panel', { hit: false });
  const { w } = JSON.parse(await page.evaluate(() => window.__delu!.bounds('dm-width-panel')));
  await page.mouse.click(panel.x + w * 0.3, panel.y);
  await expect.poll(left).toBeLessThan(narrow);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => window.__delu!.bounds('dm-view-width') === '');
  const wide = await left();

  await saved(page);
  await page.evaluate(() => localStorage.removeItem('delu.look'));
  await page.reload();
  await ready(page);
  // Drawn dark again from the saved preference.
  await expect.poll(look).toBe('dark');
  await expect.poll(left).toBe(wide);
  expect(await prefs()).toEqual(picked);
});
