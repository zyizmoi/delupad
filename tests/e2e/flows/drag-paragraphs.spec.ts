import { newNote, note, words } from '../support/app';
import { expect, open, test } from '../support/test';

// Two whole paragraphs, held and dragged down: they go between paragraphs, at the boundary
// nearest to where their top is under the pointer, however the pointer got there.
test('held paragraphs drop under the pointer, between paragraphs', async ({ page, library }) => {
  await open(page);
  library.touched('Essays/Harbour.md');
  const paragraphs = Array.from(
    { length: 10 },
    (_, i) => `P${String(i + 1).padStart(2, '0')} the ferry leaves at noon.`,
  );
  await newNote(page, 'Harbour', ...paragraphs);

  // Typing left the page at the end of the note.
  await page.mouse.move(640, 400);
  await page.mouse.wheel(0, -2000);
  await expect.poll(async () => (await words(page, 'P01')).y).toBeGreaterThan(80);

  const first = await words(page, 'P02');
  const second = await words(page, 'P03 the ferry leaves at noon.');
  const y = first.y + first.h / 2;
  await page.mouse.move(first.x + 1, y);
  await page.mouse.down();
  await page.mouse.move(second.x + second.w - 1, second.y + second.h / 2, { steps: 10 });
  await page.mouse.up();

  // Picked up on its first line, held where P07 is now. Without the two, P09 is the paragraph
  // there, so that is where they go.
  const target = await words(page, 'P07');
  const at = { x: target.x + 40, y: target.y + target.h * 0.6 };
  await page.mouse.move(first.x + 40, y);
  await page.mouse.down();
  // Past it, then back, so the way there is not the straight one.
  await page.mouse.move(at.x, at.y + 150, { steps: 10 });
  await page.mouse.move(at.x, at.y, { steps: 10 });
  const names = (order: number[]) => order.map((n) => paragraphs[n - 1]);
  const moved = names([1, 4, 5, 6, 7, 8, 2, 3, 9, 10]);
  // Held, the first of them is on the line the pointer is on.
  await expect.poll(async () => {
    const held = await words(page, 'P02');
    return at.y >= held.y && at.y < held.y + held.h;
  }).toBe(true);
  await page.mouse.up();
  await expect.poll(async () => (await note(page)).blocks).toEqual(moved);

  await page.keyboard.press('ControlOrMeta+z');
  await expect.poll(async () => (await note(page)).blocks).toEqual(paragraphs);
});
