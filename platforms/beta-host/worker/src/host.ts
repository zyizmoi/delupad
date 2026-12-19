// Where the beta downloads sit on beta.example.com: one place for the Worker
// (src/index.ts), its Worker routes (cloudflare.config.ts) and the tests.
// The shell side has one more copy of the prefix, the BASE_URL default in
// platforms/beta-host/install.sh (a tester pipes that file to sh, so it cannot
// import anything); scripts/test-beta-host.sh fails when the two disagree, and
// every other script reads the installer's value (scripts/lib/beta-host.sh).

/** Every download is served under this prefix. R2 object keys carry no prefix. */
export const DOWNLOADS_PREFIX = "/downloads";

/** The Worker route patterns for the downloads (a final "*" is the only wildcard). */
export const DOWNLOAD_ROUTE_PATHS = [`${DOWNLOADS_PREFIX}/*`];

/**
 * The paths the host answered before the prefix existed (until 19 Dec 2026),
 * routed only so the Worker can 301 them to `/downloads/...` for testers who
 * still have the old command. Delete this list, and the redirect in
 * serveBetaDownload, once the old addresses are no longer used.
 */
export const LEGACY_ROUTE_PATHS = [
	"/install.sh",
	"/SHA256SUMS",
	"/tester-guide.md",
	"/releases/*",
	"/beta/*",
	"/notes/*",
];
