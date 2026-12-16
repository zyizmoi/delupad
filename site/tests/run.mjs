#!/usr/bin/env bun
// `bun run check` (every change) and `bun run check:all` (before a merge), from site/.
// Builds into ../target/site-check (never dist/), then runs the checks side by side.
import { fileURLToPath } from "node:url";

const all = process.argv.includes("--all");
const site = fileURLToPath(new URL("..", import.meta.url));
const dist = fileURLToPath(new URL("../../target/site-check", import.meta.url));
const env = { ...process.env, CHECK_DIST: dist, COPY_DIST: dist };
const t0 = Date.now();
const secs = (from) => ((Date.now() - from) / 1000).toFixed(1);
let failed = 0;

async function step(name, cmd, { live = false } = {}) {
  const from = Date.now();
  const p = Bun.spawn(cmd, { cwd: site, env, stdout: live ? "inherit" : "pipe", stderr: live ? "inherit" : "pipe" });
  const [out, err, code] = await Promise.all([live ? "" : new Response(p.stdout).text(), live ? "" : new Response(p.stderr).text(), p.exited]);
  if (code) failed++;
  console.log(`${code ? "FAIL" : "ok  "} ${name.padEnd(8)} ${secs(from)} s`);
  if (code && !live) console.log((out + err).trim());
  return code;
}

if (await step("build", ["bunx", "astro", "build", "--outDir", dist])) process.exit(1);
await Promise.all([
  step("tsc", ["bunx", "tsc", "--noEmit", "-p", "."]),
  step("copy", ["bun", "scripts/check-copy.mjs"]),
  step("scene", ["bun", "test", "./tests/unit"]),
  step("browser", ["bun", "tests/browser.mjs", ...(all ? ["--all"] : [])], { live: true }),
]);
// Alone and last: it measures time.
if (all) await step("longtask", ["bun", "tests/longtask.mjs"], { live: true });
console.log(`\n${failed ? `${failed} step(s) FAILED` : "all checks passed"} in ${secs(t0)} s`);
process.exit(failed ? 1 : 0);
