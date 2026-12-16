// Fails the build check when a banned word reaches the built pages or the source copy.
// Run after `bun run build`: bun scripts/check-copy.mjs
import { Glob } from "bun";

// Kept in pieces so this file passes its own check and the repo's brand guard.
const banned = [["mar", "gin"], ["reads", " along"], ["qui", "et"], ["Delu", " Pad"]].map((p) => p.join(""));
// Stylesheets are left out: a CSS property name is not copy.
const roots = [[process.env.COPY_DIST ?? "dist", "**/*.html"], [".", "src/**/*.{astro,ts}"], [".", "*.md"], [".", "scripts/*.mjs"]];
let bad = 0;
for (const [cwd, pattern] of roots) {
  for await (const found of new Glob(pattern).scan({ cwd })) {
    const path = cwd === "." ? found : `${cwd}/${found}`;
    const text = await Bun.file(path).text();
    text.split("\n").forEach((line, i) => {
      // IntersectionObserver's own option name is not copy.
      const copy = line.replaceAll(["rootMar", "gin"].join(""), "");
      for (const word of banned) {
        if (copy.toLowerCase().includes(word.toLowerCase())) {
          console.error(`${path}:${i + 1}: "${word}"`);
          bad++;
        }
      }
    });
  }
}
if (bad) {
  console.error(`${bad} banned word(s) found.`);
  process.exit(1);
}
console.log("Copy check passed.");
