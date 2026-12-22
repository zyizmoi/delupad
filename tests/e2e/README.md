# End-to-end tests of the web build (trial)

Three whole flows in a real browser, driven by real mouse and key events. Delupad draws on one
canvas, so the tests read places and text from `window.__delu`, which only the quick web build has
(`apps/delu-pad/src/delu_reader/debug.rs`). It is never used to act.

Not part of the Rust build and not run in CI.

## Run

```sh
FAST=1 platforms/web/build.sh target/e2e-web   # from the repo root
cd tests/e2e
npm ci && npm run browsers                     # once; about 400 MB of Chromium
npm test                                       # E2E_PORT=8865 if 8863 is taken
```

`E2E_BUILD=<directory>` tests another build. Failures keep a trace under `target/e2e-results`
(`npx playwright show-trace <trace.zip>`, https://playwright.dev/docs/trace-viewer).

## Rules

- Act only with Playwright's mouse, touch and keys. `__delu` is for finding and reading.
- Wait on state (`expect.poll`, `waitForFunction`), never for a length of time.
- No retries (`retries: 0`): a flaky test must show.
- Each test has a fresh browser context, so no notes or settings carry over.
- No network. `support/fake-ai.ts` answers the model calls inside the browser and cuts every other
  request off the page's origin. No key, no proxy, no open port.

## What these cannot see

Anything outside the browser build: native menus, windows, files on disk, the keychain, system
input methods, phone keyboards and touch. The web build also differs from the desktop app in
storage, fonts and GPU backend (`platforms/web/README.md`).
