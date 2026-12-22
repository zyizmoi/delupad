import { expect, test as base, type BrowserContext, type Page } from '@playwright/test';
import { click, ready } from './app';
import { Library } from './disk';
import { fakeAi, type FakeAi } from './fake-ai';

// Every flow gets these without asking: a page error, a wasm panic, a crash or a console error
// fails it, notes it did not name must be as they were (CONSTITUTION Article 7), and nothing
// leaves the page's own server.

export class Errors {
  private readonly seen: string[] = [];
  private readonly allowed: RegExp[] = [];

  watch(context: BrowserContext) {
    // A wasm panic reaches both: the panic hook logs it, then the trap is an uncaught error.
    context.on('console', (m) => {
      if (m.type() !== 'error') return;
      const { url } = m.location();
      // On a busy machine the test server now and then drops a connection. For the page's icon that
      // says nothing about the app; a missing icon is a 404 and still fails.
      if (/net::ERR_(SOCKET_NOT_CONNECTED|CONNECTION_RESET)/.test(m.text()) && /\/favicon\.(svg|ico)$/.test(url)) return;
      this.seen.push(`console: ${m.text()} (${url})`);
    });
    context.on('weberror', (e) => this.seen.push(`page error: ${e.error().stack ?? e.error()}`));
    const crash = (page: { on(event: 'crash', f: () => void): unknown }) =>
      page.on('crash', () => this.seen.push('the page crashed'));
    context.pages().forEach(crash);
    context.on('page', crash);
  }

  /** A console error this flow causes on purpose, such as a provider's refusal. */
  allow(pattern: RegExp) {
    this.allowed.push(pattern);
  }

  check() {
    const bad = this.seen.filter((line) => !this.allowed.some((a) => a.test(line)));
    expect(bad, 'no page error, panic or console error').toEqual([]);
  }
}

const libraries = new WeakMap<BrowserContext, Library>();

export const test = base.extend<{ errors: Errors; library: Library; ai: FakeAi }>({
  errors: [
    async ({ context }, use, testInfo) => {
      const errors = new Errors();
      errors.watch(context);
      await use(errors);
      // A flow that already failed says why; this would only bury it.
      if (testInfo.errors.length === 0) errors.check();
    },
    { auto: true },
  ],
  library: [
    async ({ context }, use, testInfo) => {
      // The first open page reads the storage, which all pages of a context share. (A second tab is
      // read-only and never has "nothing left to write".)
      const library = new Library(() => context.pages().find((p) => !p.isClosed())!);
      libraries.set(context, library);
      await use(library);
      // Only after a flow that ran and passed: a skipped one took no baseline.
      if (testInfo.status === 'passed' && testInfo.errors.length === 0) await library.checkUntouched();
    },
    { auto: true },
  ],
  ai: [
    async ({ context, baseURL }, use) => use(await fakeAi(context, new URL(baseURL!).origin)),
    { auto: true },
  ],
});

/**
 * A first visit: the demo library, Getting started closed by its ×, and the library's baseline
 * taken. `provider` picks the dev proxy provider; without it Delupad has none and reads nothing.
 */
export async function open(page: Page, { provider = false } = {}) {
  await page.goto(provider ? '/?debug&ai=proxy' : '/?debug');
  await ready(page);
  await click(page, 'gs-close-x');
  await page.waitForFunction(() => window.__delu!.bounds('gs-card') === '');
  await libraries.get(page.context())!.mark();
}

export { expect };
