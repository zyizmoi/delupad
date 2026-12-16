// dist/_headers: the safety headers, for Cloudflare's static assets
// (https://developers.cloudflare.com/workers/static-assets/headers/). Written after the build,
// so the hashes of the page's inline scripts are always those of the page that ships.
import type { AstroIntegration } from "astro";
import { createHash } from "node:crypto";
import { readdir, readFile, writeFile } from "node:fs/promises";

export default function headers(): AstroIntegration {
  return {
    name: "delupad-headers",
    hooks: {
      "astro:build:done": async ({ dir }) => {
        const hashes = new Set<string>();
        for (const file of await readdir(dir, { recursive: true })) {
          if (!file.endsWith(".html")) continue;
          const html = await readFile(new URL(file, dir), "utf8");
          for (const [, attrs, code] of html.matchAll(/<script([^>]*)>([\s\S]*?)<\/script>/g)) {
            if (!/\ssrc=/.test(attrs!) && code) hashes.add(`'sha256-${createHash("sha256").update(code).digest("base64")}'`);
          }
        }
        const csp = [
          "default-src 'none'",
          `script-src 'self' ${[...hashes].sort().join(" ")}`,
          // The font faces are an inline <style>, and the drawings carry style attributes.
          "style-src 'self' 'unsafe-inline'",
          "img-src 'self' data:",
          "font-src 'self'",
          // The click counter's own /e.
          "connect-src 'self'",
          "base-uri 'none'",
          "form-action 'none'",
          "frame-ancestors 'none'",
        ].join("; ");
        await writeFile(
          new URL("_headers", dir),
          `/*
  Content-Security-Policy: ${csp}
  Referrer-Policy: strict-origin-when-cross-origin
  X-Content-Type-Options: nosniff
  Permissions-Policy: camera=(), microphone=(), geolocation=(), payment=(), usb=()
`,
        );
      },
    },
  };
}
