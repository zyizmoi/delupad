export {};
// Bundles the harness into dist/ as one ES module and one self-contained script (IIFE).
const common = { entrypoints: ["src/index.ts"], target: "browser" as const, minify: true, sourcemap: "none" as const };

for (const [format, name] of [["esm", "ai-harness.js"], ["iife", "ai-harness.iife.js"]] as const) {
  const out = await Bun.build({ ...common, format, naming: name, outdir: "dist" });
  if (!out.success) {
    for (const log of out.logs) console.error(log);
    process.exit(1);
  }
}
console.log("built dist/ai-harness.js and dist/ai-harness.iife.js");
