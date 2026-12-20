// Where the beta downloads sit on the install host (platforms/beta-host/INSTALL_HOST): one place for the Worker
// (src/index.ts), its Worker routes (cloudflare.config.ts) and the tests.
// The shell side has one more copy of the base path, the BASE_URL default in
// platforms/beta-host/install.sh (a tester pipes that file to sh, so it cannot
// import anything); scripts/test-beta-host.sh fails when the two disagree, and
// every other script reads the installer's value (scripts/lib/beta-host.sh).

/** The path the downloads are served under: the root of the host. R2 object keys carry no prefix either. */
export const DOWNLOADS_BASE_PATH = "";

/** The Worker route patterns for the downloads (a final "*" is the only wildcard). */
export const DOWNLOAD_ROUTE_PATHS = [
	"/install.sh",
	"/SHA256SUMS",
	"/tester-guide.md",
	"/releases/*",
	"/beta/*",
	"/notes/*",
];

/**
 * The prefix the downloads sat under for a few hours on 19 Dec 2026. Routed only
 * so the Worker can answer 301 to the same path at the root, for anyone who
 * copied that address. Delete this constant, MOVED_ROUTE_PATHS and the redirect
 * in serveBetaDownload once nobody uses it.
 */
export const MOVED_PREFIX = "/downloads";

/** The Worker route patterns that exist only for the redirect from MOVED_PREFIX. */
export const MOVED_ROUTE_PATHS = [`${MOVED_PREFIX}/*`];
