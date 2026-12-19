import { env } from "cloudflare:workers";

import { DOWNLOADS_PREFIX } from "./host.ts";

// Delupad beta downloads (docs/beta/hosting.md).
//
// Serves the public beta files from the R2 bucket bound as BETA_BUCKET and
// counts each served download in Workers Analytics Engine (DOWNLOADS).
// Every file is served under DOWNLOADS_PREFIX (/downloads/...); the Worker
// strips the prefix to find the allowlisted path in routeForPath, and the
// bucket keys carry no prefix. The paths the host used before the prefix
// (/install.sh, /releases/..., /beta/..., /notes/...) answer 301 to the
// same path under the prefix. Anything else is a 404 before the bucket is
// touched, and a missing object is a 404 too.
//
// One data point per GET that serves a body (200 or 206):
//   blobs[0]   bucket key (canonical, see below)
//   blobs[1]   version parsed from the file name ("" for the small files)
//   blobs[2]   client class: "curl", "browser" or "other" (see clientClass)
//   blobs[3]   country code from request.cf ("" when Cloudflare has none)
//   doubles[0] 1 for a download, 0 for a resumed chunk (see below)
//   doubles[1] bytes served (the range length for a 206)
//   indexes[0] bucket key
// Nothing else is stored: no IP address, no full User-Agent, no identifier.
// HEAD, 301, 304, 404, 405 and 416 responses write no point. A download counts
// once: doubles[0] is 1 only for a full GET (200) or a range starting at
// byte 0; a resumed chunk (206 with offset > 0) still records its bytes
// with doubles[0] 0, so one install is one download however it was fetched.
// blobs[0] and indexes[0] hold the bucket key, not the request path, so
// the /downloads prefix and the /beta/ aliases count under the same releases/<version>/<file> key
// (one row per file) and the index stays within the 96-byte limit.
//
// Binding names must match cloudflare.config.ts.

interface BetaDownloadsEnv {
	BETA_BUCKET: R2Bucket;
	DOWNLOADS: AnalyticsEngineDataset;
}

/** One allowlisted path: the bucket key it serves and how to label it. */
export interface BetaRoute {
	/** R2 object key. */
	key: string;
	/** "file": small moving text; "dmg"/"archive": immutable versioned binaries (ranges). */
	kind: "file" | "dmg" | "archive";
	/** Beta version parsed from the file name, or "" for the small moving files. */
	version: string;
	cacheControl: string;
	contentType: string;
}

// Release disk images are immutable at a versioned key: one year, matching
// the Cache Rules this Worker replaces (docs/beta/hosting.md). The small
// moving files get a minute, so a new upload shows up promptly.
const CACHE_IMMUTABLE = "public, max-age=31536000, immutable";
const CACHE_SHORT = "public, max-age=60";
const TEXT = "text/plain; charset=utf-8";
const MARKDOWN = "text/markdown; charset=utf-8";
const DMG = "application/octet-stream";
const XML = "application/xml; charset=utf-8";
const JSON_TYPE = "application/json; charset=utf-8";
const HTML = "text/html; charset=utf-8";

const SMALL_FILES: Record<string, BetaRoute> = {
	"/install.sh": {
		key: "install.sh",
		kind: "file",
		version: "",
		cacheControl: CACHE_SHORT,
		contentType: TEXT,
	},
	"/SHA256SUMS": {
		key: "SHA256SUMS",
		kind: "file",
		version: "",
		cacheControl: CACHE_SHORT,
		contentType: TEXT,
	},
	"/tester-guide.md": {
		key: "tester-guide.md",
		kind: "file",
		version: "",
		cacheControl: CACHE_SHORT,
		contentType: MARKDOWN,
	},
	// The release feed (scripts/release-feed.sh staging): the Sparkle appcast and the
	// signed shared manifest. Both are moving pointer files: one minute, like
	// install.sh, so a yank or a new beta shows up promptly. Artifacts upload first;
	// these keys move last (docs/beta/hosting.md).
	"/beta/appcast.xml": {
		key: "appcast.xml",
		kind: "file",
		version: "",
		cacheControl: CACHE_SHORT,
		contentType: XML,
	},
	"/beta/beta.json": {
		key: "beta.json",
		kind: "file",
		version: "",
		cacheControl: CACHE_SHORT,
		contentType: JSON_TYPE,
	},
};

// The naming scripts/beta-upload.sh accepts:
// delu-pad-<version>+<stamp>-macos-<arch>-unsigned.dmg.
const DMG_FILE = /^delu-pad-[A-Za-z0-9][A-Za-z0-9._+~-]*-macos-(?:arm64|x86_64)-unsigned\.dmg$/;
// The updater archives scripts/release-feed.sh stages: the release.sh zip (Sparkle's
// package, with or without the -unsigned marker once developer-ID signing ships) and
// generate_appcast's delta files. Same immutable versioned keys as the disk images.
const ZIP_FILE =
	/^delu-pad-[A-Za-z0-9][A-Za-z0-9._+~-]*-macos-(?:arm64|x86_64)(?:-unsigned)?\.zip$/;
const BETA_VERSION = /^[A-Za-z0-9][A-Za-z0-9._-]*-beta\.[0-9]+$/;
const SEGMENT = /^[A-Za-z0-9][A-Za-z0-9._-]*$/;
/** The version in `delu-pad-<version>+<stamp>-...`, or "" when absent. */
export function versionFromFileName(file: string): string {
	if (!file.startsWith("delu-pad-")) return "";
	const rest = file.slice("delu-pad-".length);
	const plus = rest.indexOf("+");
	if (plus > 0) return rest.slice(0, plus);
	const macos = rest.indexOf("-macos-");
	return macos > 0 ? rest.slice(0, macos) : "";
}

/** The exact paths (below the prefix) of the small moving files. */
export function smallFilePaths(): string[] {
	return Object.keys(SMALL_FILES);
}

/**
 * The bucket route for a path below the downloads prefix, or null when the
 * path is not one of the public beta files. Disk images live under releases/<version>/ in the
 * bucket (see scripts/beta-upload.sh); /beta/<file> and
 * /beta/<version>/<file> are accepted as aliases for the same object.
 */
export function routeForPath(pathname: string): BetaRoute | null {
	if (
		pathname === "" ||
		!pathname.startsWith("/") ||
		pathname.includes("//") ||
		pathname.includes("\\") ||
		pathname.includes("\0")
	) {
		return null;
	}
	const small = SMALL_FILES[pathname];
	if (small) return small;

	const parts = pathname.slice(1).split("/");
	// Release-notes pages: notes/<beta-version>.html, immutable at the versioned key
	// but served with the short cache (they are small; a minute costs nothing).
	if (parts[0] === "notes" && parts.length === 2) {
		const file = parts[1] ?? "";
		const stem = file.endsWith(".html") ? file.slice(0, -".html".length) : "";
		if (!BETA_VERSION.test(stem) || stem.includes("..")) return null;
		return {
			key: `notes/${file}`,
			kind: "file",
			version: stem,
			cacheControl: CACHE_SHORT,
			contentType: HTML,
		};
	}
	let dirVersion = "";
	let file = "";
	if (parts[0] === "releases" && parts.length === 3) {
		dirVersion = parts[1] ?? "";
		file = parts[2] ?? "";
	} else if (parts[0] === "beta" && parts.length === 3) {
		dirVersion = parts[1] ?? "";
		file = parts[2] ?? "";
	} else if (parts[0] === "beta" && parts.length === 2) {
		file = parts[1] ?? "";
		dirVersion = versionFromFileName(file);
		if (dirVersion === "") return null;
	} else {
		return null;
	}
	if (!SEGMENT.test(dirVersion) || dirVersion.includes("..") || file.includes("..")) {
		return null;
	}
	const isDelta = /^[A-Za-z0-9][A-Za-z0-9._+~-]*\.delta$/.test(file) && file.includes(dirVersion);
	if (DMG_FILE.test(file)) {
		return {
			key: `releases/${dirVersion}/${file}`,
			kind: "dmg",
			version: versionFromFileName(file) || dirVersion,
			cacheControl: CACHE_IMMUTABLE,
			contentType: DMG,
		};
	}
	if (ZIP_FILE.test(file) || isDelta) {
		return {
			key: `releases/${dirVersion}/${file}`,
			kind: "archive",
			version: versionFromFileName(file) || dirVersion,
			cacheControl: CACHE_IMMUTABLE,
			contentType: DMG,
		};
	}
	return null;
}

/** What a request path asks for: its route, and whether it used the pre-prefix address. */
export interface ResolvedPath {
	route: BetaRoute;
	/** True for an old address without the prefix: answered with a 301 to the prefixed one. */
	legacy: boolean;
}

/**
 * The route for a request path, or null for anything that is not a public
 * beta file. `/downloads/<path>` serves `<path>` (routeForPath); a path
 * routeForPath serves without the prefix is a legacy address.
 */
export function resolvePath(pathname: string): ResolvedPath | null {
	if (pathname.startsWith(`${DOWNLOADS_PREFIX}/`)) {
		const route = routeForPath(pathname.slice(DOWNLOADS_PREFIX.length));
		return route === null ? null : { route, legacy: false };
	}
	const route = routeForPath(pathname);
	return route === null ? null : { route, legacy: true };
}

/**
 * "curl" when the User-Agent names curl, "browser" when it names a browser
 * engine, else "other" (including a missing User-Agent). Best-effort only:
 * a client can send any User-Agent, so this splits installers from browser
 * downloads, nothing more. The full User-Agent is never stored.
 */
export function clientClass(userAgent: string | null): string {
	if (userAgent === null || userAgent === "") return "other";
	if (/curl\//i.test(userAgent)) return "curl";
	if (
		/Mozilla\/|AppleWebKit|Gecko\/|Chrome\/|Safari\/|Firefox\/|Edg(?:e)?\/|OPR\//i.test(
			userAgent,
		)
	) {
		return "browser";
	}
	return "other";
}

/**
 * Parses one HTTP byte range against the object size: the slice to serve,
 * "unsatisfiable" for a range that cannot be served (a 416), or null when
 * the header should be ignored (malformed, or more than one range, which
 * this Worker does not serve). R2 does the slicing; this only decides
 * which answer the range gets, the same in every runtime.
 */
export function parseSingleRange(
	header: string,
	size: number,
): { offset: number; length: number } | "unsatisfiable" | null {
	const match = /^bytes=(\d*)-(\d*)$/.exec(header.trim());
	if (!match) return null;
	const startText = match[1] ?? "";
	const endText = match[2] ?? "";
	if (startText === "" && endText === "") return null;
	if (size === 0) return "unsatisfiable";
	if (startText === "") {
		const suffix = Number(endText);
		if (suffix === 0) return "unsatisfiable";
		const length = Math.min(suffix, size);
		return { offset: size - length, length };
	}
	const start = Number(startText);
	if (start >= size) return "unsatisfiable";
	if (endText === "") return { offset: start, length: size - start };
	const end = Number(endText);
	if (end < start) return "unsatisfiable";
	const clampedEnd = Math.min(end, size - 1);
	return { offset: start, length: clampedEnd - start + 1 };
}

/** A two-character Cloudflare country code, or "" for anything else. */
export function countryCode(country: unknown): string {
	return typeof country === "string" && /^[A-Z0-9]{2}$/.test(country) ? country : "";
}

/** The Analytics Engine data point for one served GET. See the header. */
export function dataPointFor(
	route: BetaRoute,
	userAgent: string | null,
	country: unknown,
	downloads: number,
	bytesServed: number,
): AnalyticsEngineDataPoint {
	return {
		blobs: [route.key, route.version, clientClass(userAgent), countryCode(country)],
		doubles: [downloads, bytesServed],
		indexes: [route.key],
	};
}

function plainResponse(body: string, status: number, extra: Record<string, string>): Response {
	return new Response(body, {
		status,
		headers: {
			"content-type": TEXT,
			"cache-control": "no-store",
			"x-content-type-options": "nosniff",
			...extra,
		},
	});
}

function notFound(): Response {
	return plainResponse("Not Found\n", 404, {});
}

// The old addresses are in testers' hands, so the 301 may be cached for an
// hour but no longer: the redirect is removed once they are not used.
function movedToDownloads(url: URL): Response {
	const location = new URL(`${DOWNLOADS_PREFIX}${url.pathname}${url.search}`, url).href;
	return plainResponse("Moved Permanently\n", 301, {
		location,
		"cache-control": "public, max-age=3600",
	});
}

function headersFor(object: R2Object | R2ObjectBody, route: BetaRoute): Headers {
	const headers = new Headers();
	object.writeHttpMetadata(headers);
	headers.set("content-type", route.contentType);
	headers.set("cache-control", route.cacheControl);
	headers.set("etag", object.httpEtag);
	headers.set("x-content-type-options", "nosniff");
	if (route.kind !== "file") headers.set("accept-ranges", "bytes");
	return headers;
}

function etagMatches(ifNoneMatch: string | null, etag: string): boolean {
	if (ifNoneMatch === null) return false;
	return ifNoneMatch
		.split(",")
		.map((tag) => tag.trim())
		.some((tag) => tag === "*" || tag === etag || tag === `W/${etag}`);
}

/**
 * Whether an If-Match / If-Unmodified-Since precondition fails (412),
 * per RFC 9110: If-Match when present decides alone (strong comparison:
 * `*` or an exact quoted ETag; a weak tag never matches), otherwise
 * If-Unmodified-Since fails when the object was uploaded after it.
 * Checked here against head() so the answer does not depend on how the
 * runtime evaluates onlyIf. If-None-Match / If-Modified-Since failures
 * are 304s, handled elsewhere.
 */
function preconditionFailed(request: Request, etag: string, uploaded: Date): boolean {
	const ifMatch = request.headers.get("if-match");
	if (ifMatch !== null) {
		return ifMatch
			.split(",")
			.map((tag) => tag.trim())
			.every((tag) => tag !== "*" && tag !== etag);
	}
	const sinceHeader = request.headers.get("if-unmodified-since");
	if (sinceHeader === null) return false;
	const since = Date.parse(sinceHeader);
	if (Number.isNaN(since)) return false;
	return Math.floor(uploaded.getTime() / 1000) > Math.floor(since / 1000);
}

function preconditionFailedResponse(head: R2Object, route: BetaRoute): Response {
	const headers = headersFor(head, route);
	headers.delete("content-length");
	return new Response(null, { status: 412, headers });
}

function rangeNotSatisfiable(head: R2Object, route: BetaRoute): Response {
	return plainResponse("Range Not Satisfiable\n", 416, {
		"content-range": `bytes */${head.size}`,
		etag: head.httpEtag,
		"cache-control": route.cacheControl,
		"accept-ranges": "bytes",
	});
}

/** Serves one beta-download request against the given bindings. */
export async function serveBetaDownload(
	request: Request,
	bindings: BetaDownloadsEnv,
): Promise<Response> {
	const url = new URL(request.url);
	const resolved = resolvePath(url.pathname);
	if (resolved === null) return notFound();
	const { route } = resolved;
	if (request.method !== "GET" && request.method !== "HEAD") {
		return plainResponse("Method Not Allowed\n", 405, { allow: "GET, HEAD" });
	}
	if (resolved.legacy) return movedToDownloads(url);

	if (request.method === "HEAD") {
		const head = await bindings.BETA_BUCKET.head(route.key);
		if (head === null) return notFound();
		const headers = headersFor(head, route);
		if (preconditionFailed(request, head.httpEtag, head.uploaded)) {
			return preconditionFailedResponse(head, route);
		}
		if (etagMatches(request.headers.get("if-none-match"), head.httpEtag)) {
			headers.delete("content-length");
			return new Response(null, { status: 304, headers });
		}
		headers.set("content-length", String(head.size));
		return new Response(null, { headers });
	}

	// Range reads: let R2 slice a single byte range for a disk image, and
	// ignore Range when If-Range is present. A range head() shows cannot
	// be satisfied is a 416 here, before the read; a malformed or
	// multi-range header is ignored and the whole object is served.
	// Conditional headers go to R2 as onlyIf, so a failed
	// If-None-Match / If-Modified-Since comes back body-less (a 304).
	// A failed If-Match / If-Unmodified-Since is a 412, checked against
	// head() below before the read (only when such a header is present).
	let rangeHeaders =
		route.kind !== "file" && !request.headers.has("if-range") ? request.headers : undefined;
	if (rangeHeaders !== undefined) {
		const rangeHeader = request.headers.get("range");
		if (rangeHeader !== null) {
			const head = await bindings.BETA_BUCKET.head(route.key);
			if (head === null) return notFound();
			const parsed = parseSingleRange(rangeHeader, head.size);
			if (parsed === "unsatisfiable") {
				return rangeNotSatisfiable(head, route);
			}
			if (parsed === null) rangeHeaders = undefined;
		}
	}
	if (request.headers.has("if-match") || request.headers.has("if-unmodified-since")) {
		const head = await bindings.BETA_BUCKET.head(route.key);
		if (head === null) return notFound();
		if (preconditionFailed(request, head.httpEtag, head.uploaded)) {
			return preconditionFailedResponse(head, route);
		}
	}
	let object: R2ObjectBody | R2Object | null;
	try {
		object = await bindings.BETA_BUCKET.get(route.key, {
			range: rangeHeaders,
			onlyIf: request.headers,
		});
	} catch (error) {
		// R2 cannot satisfy the range (error code 10039): look the size up
		// with head() and answer 416, per the R2 range-requests guidance.
		if (route.kind !== "file" && error instanceof Error && error.message.endsWith("(10039)")) {
			const head = await bindings.BETA_BUCKET.head(route.key);
			if (head === null) return notFound();
			return rangeNotSatisfiable(head, route);
		}
		throw error;
	}
	if (object === null) return notFound();

	const headers = headersFor(object, route);
	if (!("body" in object)) {
		// Not modified (the 412 preconditions were checked above): a
		// failed If-None-Match / If-Modified-Since. Never counted.
		headers.delete("content-length");
		return new Response(null, { status: 304, headers });
	}

	let status = 200;
	let served = object.size;
	let rangeOffset: number | undefined;
	const range = object.range;
	if (
		range &&
		"offset" in range &&
		typeof range.offset === "number" &&
		typeof range.length === "number" &&
		range.length > 0 &&
		range.length < object.size
	) {
		headers.set(
			"content-range",
			`bytes ${range.offset}-${range.offset + range.length - 1}/${object.size}`,
		);
		status = 206;
		served = range.length;
		rangeOffset = range.offset;
	}
	headers.set("content-length", String(served));

	// Count the download once (see the header): a full GET or a range
	// starting at byte 0 is the download; a resumed chunk still records
	// its bytes with a zero count. Record before streaming the body
	// back; writeDataPoint returns at once and the runtime writes in
	// the background.
	const downloads = status === 200 || rangeOffset === 0 ? 1 : 0;
	bindings.DOWNLOADS.writeDataPoint(
		dataPointFor(
			route,
			request.headers.get("user-agent"),
			request.cf?.country,
			downloads,
			served,
		),
	);
	return new Response(object.body, { status, headers });
}

export default {
	async fetch(request: Request): Promise<Response> {
		return serveBetaDownload(request, env);
	},
} satisfies ExportedHandler;
