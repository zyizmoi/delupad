import type { FullResult, Reporter, TestCase, TestError, TestResult } from '@playwright/test/reporter';
import { relative } from 'node:path';

/** One line per test as it ends, then only what failed, each with its trace.
 * https://playwright.dev/docs/api/class-reporter */
export default class Short implements Reporter {
  private readonly failed: string[] = [];
  private passed = 0;
  private skipped = 0;

  onTestEnd(test: TestCase, result: TestResult) {
    const outcome = result.status === 'skipped' ? 'skip' : result.status === test.expectedStatus ? 'ok' : 'FAIL';
    const where = `${relative(process.cwd(), test.location.file)}:${test.location.line} [${test.parent.project()?.name}] ${test.title}`;
    const known = outcome === 'ok' && test.expectedStatus === 'failed' ? ' (known fault, expected to fail)' : '';
    console.log(`${outcome.padEnd(4)} ${(result.duration / 1000).toFixed(1).padStart(5)}s ${where}${known}`);
    if (outcome === 'skip') this.skipped++;
    else if (outcome === 'ok') this.passed++;
    else {
      const why = (result.error?.message ?? result.status).replace(/\x1b\[[0-9;]*m/g, '').split('\n').filter(Boolean);
      const trace = result.attachments.find((a) => a.name === 'trace')?.path;
      // The flow's own line, not the helper's it failed in.
      const at = result.error?.stack?.match(/flows\/[\w.-]+:\d+/)?.[0];
      this.failed.push([where, at && `at ${at}`, ...why.slice(0, 3), trace && `trace: npx playwright show-trace ${trace}`].filter(Boolean).join('\n    '));
    }
  }

  /** What goes wrong outside any test, such as the server not starting. */
  onError(error: TestError) {
    this.failed.push(error.message ?? String(error.value));
  }

  onEnd(result: FullResult) {
    if (this.failed.length) console.log(`\nFailures:\n${this.failed.map((f) => `  ${f}`).join('\n')}`);
    console.log(`\n${result.status}: ${this.passed} passed, ${this.failed.length} failed, ${this.skipped} skipped, ${(result.duration / 1000).toFixed(0)}s`);
  }

  printsToStdio() {
    return true;
  }
}
