import { bindings, defineConfig } from "cf/config";

export default defineConfig({
	worker: {
		name: "delupad-site",
		domains: ["beta.example.com"],
		compatibilityDate: "2026-12-01",
		entrypoint: "./index.ts",
		observability: {
			enabled: false,
		},
		assets: {
			runWorkerFirst: [
				"/e",
			],
		},
		env: {
			CLICKS: bindings.analyticsEngineDataset({
				name: "delupad_clicks",
			}),
			ASSETS: bindings.assets(),
		},
	},
});
