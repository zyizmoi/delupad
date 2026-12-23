import { click, spot } from '../support/app';
import { expect, open, test } from '../support/test';

// Flow 17. The demo note's proposed link to another, confirmed in Connections.
test('confirming a link writes it to the frontmatter and changes nothing else', async ({ page, library }) => {
  await open(page);
  const path = 'Essays/A street is a room without a ceiling.md';
  const other = 'Ideas/Cities/Corner shops are infrastructure';
  library.touched(path);
  await click(page, 'tb-conn');
  // The similar notes are found on this machine, which takes a while the first time. The passages
  // near the paragraph come last, above them, and the dot on Connections says they are in.
  await spot(page, 'tb-conn-live-dot', { hit: false });
  await click(page, `gx-card-line-${other}.md`);
  await click(page, 'gx-pick-0');
  const confirmed = library.was(path)!.replace('\n---\n', `\nsupports:\n  - "[[${other}]]"\n---\n`);
  await expect.poll(() => library.file(path)).toBe(confirmed);
});
