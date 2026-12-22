import { click, newNote, note, palette, saved, words } from '../support/app';
import { expect, open, test } from '../support/test';

// Added flow: Copy as Markdown is the title and the text, with no front matter.
test.use({ permissions: ['clipboard-read', 'clipboard-write'] });

test('a copied note is its title and text, and pastes back as one title', async ({ page, library }) => {
  await open(page);
  const clipboard = () => page.evaluate(() => navigator.clipboard.readText());
  const copy = async () => {
    await page.evaluate(() => navigator.clipboard.writeText(''));
    await page.keyboard.press('ControlOrMeta+Shift+c');
    await expect.poll(clipboard).not.toBe('');
    return clipboard();
  };

  // A note with front matter of its own.
  const title = 'A street is a room without a ceiling';
  await palette(page, title);
  await expect.poll(async () => (await note(page)).title).toBe(title);
  expect(library.was(`Essays/${title}.md`)).toMatch(/^---\n/);
  const whole = await copy();
  expect(whole.startsWith(`# ${title}\n\n`)).toBe(true);
  expect(whole).not.toMatch(/^---$/m);

  // A note without any, and a selection of it.
  library.touched('Essays/Tea.md', 'Essays/Untitled.md', 'Essays/Tea (2).md');
  await newNote(page, 'Tea', 'Leaves and water.');
  expect(await copy()).toBe('# Tea\n\nLeaves and water.\n');
  const at = await words(page, 'water');
  await page.mouse.dblclick(at.x + at.w / 2, at.y + at.h / 2);
  expect((await copy()).trim()).toBe('water');

  // Pasted into a new note's title, the copy gives the title once and the text.
  await page.keyboard.press('ArrowRight');
  await copy();
  // As `newNote` does: a press while the typing is still being written is a script's speed.
  await saved(page);
  await click(page, 'sb-new-note');
  await expect.poll(() => note(page)).toEqual({ title: '', blocks: [''] });
  await page.keyboard.press('ControlOrMeta+v');
  await expect.poll(async () => (await note(page)).title).toBe('Tea');
  expect((await note(page)).blocks.filter((b) => b !== '')).toEqual(['Leaves and water.']);
});
