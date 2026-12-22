import { expect, test } from '@playwright/test';
import { open, spot } from '../support/app';
import { fakeAi } from '../support/fake-ai';

// A trial, off by default: the picture depends on this machine's GPU and fonts, so no baseline is
// committed. `E2E_SHOT=1 npx playwright test screenshot --update-snapshots` writes one, then
// `E2E_SHOT=1 npx playwright test screenshot` compares. https://playwright.dev/docs/test-snapshots
test('the first note looks as it did', async ({ page, context, baseURL }) => {
  test.skip(!process.env.E2E_SHOT, 'set E2E_SHOT=1 to compare screenshots');
  await fakeAi(context, new URL(baseURL!).origin);
  await open(page);
  await spot(page, 'reader-check');
  // The blinking caret is paint on the canvas, which `caret: 'hide'` cannot reach: allow its
  // pixels (45 at most here). A change smaller than that goes unseen.
  await expect(page).toHaveScreenshot('first-note.png', { maxDiffPixels: 60 });
});
