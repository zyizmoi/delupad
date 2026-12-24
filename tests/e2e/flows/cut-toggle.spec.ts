import { newNote, saved, typeToggle } from '../support/app';
import { expect, open, test } from '../support/test';

// The browser's clipboard keeps text alone: a Toggle cut here still comes back as one.
test.use({ permissions: ['clipboard-read', 'clipboard-write'] });

test('a Toggle and a bold italic word cut and pasted come back as they were', async ({ page, library }) => {
  await open(page);
  library.touched('Essays/Packing.md', 'Essays/Bag.md');
  await newNote(page, 'Packing', '');
  const markdown = await typeToggle(page);
  await page.keyboard.type(' ***now***');
  await expect.poll(() => library.file('Essays/Packing.md')).toBe(markdown.trimEnd() + ' ***now***\n');
  await saved(page);
  const whole = await library.file('Essays/Packing.md');

  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.press('ControlOrMeta+x');
  await expect.poll(() => library.file('Essays/Packing.md')).not.toContain('Sources');
  await newNote(page, 'Bag', '');
  await page.keyboard.press('ControlOrMeta+v');
  await expect.poll(async () => (await library.file('Essays/Bag.md'))?.trim()).toBe(whole!.trim());
});
