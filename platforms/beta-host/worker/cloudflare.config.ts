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
		// Privacy first (docs/beta/hosting.md): Workers Logs invocation
		// logs would store request headers (client IP, full User-Agent)
		// and selected cf properties, and traces would store the original
		// User-Agent, ASN and city-level geo. Keep error logging only:
		// this Worker logs nothing itself, so just uncaught exceptions.
		observability: {
			logs: { enabled: true, invocationLogs: false },
			traces: { enabled: false },
		},
		// Only the download paths (routeForPath in src/index.ts): the website
		// is served on the same host by its Custom Domain, and a route wins
		// over a Custom Domain, so "/*" would take the whole site. A pattern
		// without "*" matches that one address (no query string).
		triggers: [
			"install.sh",
			"SHA256SUMS",
			"tester-guide.md",
			"releases/*",
			"beta/*",
			"notes/*",
		].map((path) =>
			triggers.fetch({ pattern: `beta.example.com/${path}`, zone: "example.com" }),
		),
		env: {
			BETA_BUCKET: bindings.r2({ name: "delupad-beta" }),
			DOWNLOADS: bindings.analyticsEngineDataset({
				name: "beta_downloads",
			}),
		},
	},
});
