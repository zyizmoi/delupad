// The site's Worker: serves the static build (dist/) and counts anonymous clicks (clicks.ts).
// Only POST /e reaches this script first (cloudflare.config.ts, worker.assets.runWorkerFirst); every other path is
// served straight from the assets. The entry module exports only its handler, as Workers require.
import { handleClicks, type Env } from "./clicks";

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    if (new URL(request.url).pathname === "/e") return handleClicks(request, env);
    return env.ASSETS.fetch(request);
  },
};
