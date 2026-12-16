import { defineConfig } from "astro/config";
import headers from "./src/headers.ts";

// A static site: `bun run build` writes plain files to dist/.
export default defineConfig({
  output: "static",
  // The stylesheet stays a file of its own, so the HTML carries copy and nothing else.
  build: { inlineStylesheets: "never" },
  devToolbar: { enabled: false },
  integrations: [headers()],
});
