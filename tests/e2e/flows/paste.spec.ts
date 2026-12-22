import { newNote, note, ready } from '../support/app';
import { expect, open, test } from '../support/test';

// Added flow: a formatted page from the clipboard, pasted with the real keys.
test.use({ permissions: ['clipboard-read', 'clipboard-write'] });

const tex = 'E = mc^2';
// A formula as KaTeX draws it on a web page: the source in MathML, then the painted glyphs.
const katex = `<span class="katex"><span class="katex-mathml"><math xmlns="http://www.w3.org/1998/Math/MathML"><semantics><mrow><mi>E</mi></mrow><annotation encoding="application/x-tex">${tex}</annotation></semantics></math></span><span class="katex-html" aria-hidden="true"><span class="base">E=mc2</span></span></span>`;
const html =
  '<h2>Harbour guide</h2><p>Bring these:</p><ul><li>lantern</li><li>rope</li></ul>' +
  '<table><thead><tr><th>Boat</th><th>Berth</th></tr></thead><tbody><tr><td>Gannet</td><td>seven</td></tr></tbody></table>' +
  `<p>Energy stays ${katex} forever.</p>`;
const text = `Harbour guide\nBring these:\nlantern\nrope\nBoat\tBerth\nGannet\tseven\nEnergy stays $${tex}$ forever.`;

test('a pasted page keeps its list, table and formula, every word once', async ({ page, library }) => {
  await open(page);
  const path = 'Essays/Clipped.md';
  library.touched(path);
  await newNote(page, 'Clipped', '');
  await page.evaluate(
    ([html, text]) =>
      navigator.clipboard.write([
        new ClipboardItem({
          'text/html': new Blob([html], { type: 'text/html' }),
          'text/plain': new Blob([text], { type: 'text/plain' }),
        }),
      ]),
    [html, text],
  );
  await page.keyboard.press('ControlOrMeta+v');
  const markdown =
    `## Harbour guide\n\nBring these:\n\n- lantern\n- rope\n\n| Boat | Berth |\n| --- | --- |\n| Gannet | seven |\n\nEnergy stays $${tex}$ forever.\n`;
  await expect.poll(() => library.file(path)).toBe(markdown);

  const blocks = await note(page);
  await page.reload();
  await ready(page);
  await expect.poll(() => note(page)).toEqual(blocks);
  expect(await library.file(path)).toBe(markdown);
});
