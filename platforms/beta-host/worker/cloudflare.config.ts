import { bindings, defineConfig, triggers } from "cf/config";

import * as entrypoint from "./src/index.ts" with { type: "cf-worker" };

export default defineConfig({
	worker: {
		name: "delupad-beta-downloads",
		// Today's date, per Workers best practices for new Workers.
		compatibilityDate: "2026-12-13",
		entrypoint,
		// Only the route below serves this Worker: no public workers.dev
		// hostname, so the bucket is reachable only through the beta host.
		workersDev: false,
		observability: {
			enabled: true,
			logs: { enabled: true },
			traces: { enabled: true },
		},
		// The hostname still needs its proxied DNS record in the zone
		// before this route can fire (docs/beta/hosting.md, owner-go step).
		triggers: [
			triggers.fetch({
				pattern: "beta.example.com/*",
				zone: "example.com",
			}),
		],
		env: {
			BETA_BUCKET: bindings.r2({ name: "delupad-beta" }),
			DOWNLOADS: bindings.analyticsEngineDataset({
				name: "beta_downloads",
			}),
		},
	},
});
