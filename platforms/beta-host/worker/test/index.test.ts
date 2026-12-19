import { env, exports } from "cloudflare:workers";
import { beforeAll, describe, expect, it } from "vite-plus/test";
import {
	clientClass,
	countryCode,
	dataPointFor,
	parseSingleRange,
	resolvePath,
	routeForPath,
	serveBetaDownload,
	smallFilePaths,
	versionFromFileName,
} from "../src/index.ts";
import config from "../cloudflare.config.ts";
import { DOWNLOADS_PREFIX, LEGACY_ROUTE_PATHS } from "../src/host.ts";

// Fixture objects seeded into the simulated bucket. The disk image is 1000
// bytes of a repeating pattern, so a range slice is easy to check.
const VERSION = "0.2.0-beta.1";
const DMG_FILE = "delu-pad-0.2.0-beta.1+20261213T0000Z-macos-arm64-unsigned.dmg";
const DMG_PATH = `/releases/${VERSION}/${DMG_FILE}`;
const DMG_BYTES = new Uint8Array(1000);
for (let i = 0; i < DMG_BYTES.length; i++) DMG_BYTES[i] = i % 251;
const INSTALLER = "#!/bin/sh\n# fixture installer\n";
const ZIP_FILE = "delu-pad-0.2.0-beta.1+20261213T0000Z-macos-arm64-unsigned.zip";
const ZIP_PATH = `/releases/${VERSION}/${ZIP_FILE}`;
const APPCAST = "<rss><channel><item><title>Version 0.2.0-beta.1</title></item></channel></rss>\n";
const BETA_JSON = '{"payload":"e30=","signature":"AAAA"}\n';
const NOTES_HTML = "<!DOCTYPE html><title>Delupad 0.2.0-beta.1</title>\n";

beforeAll(async () => {
	await env.BETA_BUCKET.put("install.sh", INSTALLER, {
		httpMetadata: { contentType: "text/plain; charset=utf-8" },
	});
	await env.BETA_BUCKET.put("SHA256SUMS", "deadbeef  releases/0.2.0-beta.1/x.dmg\n", {
		httpMetadata: { contentType: "text/plain; charset=utf-8" },
	});
	await env.BETA_BUCKET.put("tester-guide.md", "# Guide\n", {
		httpMetadata: { contentType: "text/markdown; charset=utf-8" },
	});
	await env.BETA_BUCKET.put(`releases/${VERSION}/${DMG_FILE}`, DMG_BYTES, {
		httpMetadata: { contentType: "application/octet-stream" },
	});
	await env.BETA_BUCKET.put("appcast.xml", APPCAST, {
		httpMetadata: { contentType: "application/xml; charset=utf-8" },
	});
	await env.BETA_BUCKET.put("beta.json", BETA_JSON, {
		httpMetadata: { contentType: "application/json; charset=utf-8" },
	});
	await env.BETA_BUCKET.put(`notes/${VERSION}.html`, NOTES_HTML, {
		httpMetadata: { contentType: "text/html; charset=utf-8" },
	});
	await env.BETA_BUCKET.put(`releases/${VERSION}/${ZIP_FILE}`, DMG_BYTES, {
		httpMetadata: { contentType: "application/octet-stream" },
	});
	// Exists in the bucket but is not an allowlisted path: must stay a 404.
	await env.BETA_BUCKET.put("secret.txt", "not public\n");
});

/** A path below the downloads prefix: where every file is served. */
const DL = (path: string): string => `${DOWNLOADS_PREFIX}${path}`;

function get(path: string, init?: RequestInit): Promise<Response> {
	return exports.default.fetch(new Request(`https://beta.example.com${path}`, init));
}

function getDl(path: string, init?: RequestInit): Promise<Response> {
	return get(DL(path), init);
}

describe("routeForPath", () => {
	it("serves the small moving files with a one-minute cache", () => {
		expect(routeForPath("/install.sh")).toMatchObject({
			key: "install.sh",
			kind: "file",
			version: "",
			cacheControl: "public, max-age=60",
			contentType: "text/plain; charset=utf-8",
		});
		expect(routeForPath("/SHA256SUMS")?.key).toBe("SHA256SUMS");
		expect(routeForPath("/tester-guide.md")).toMatchObject({
			key: "tester-guide.md",
			contentType: "text/markdown; charset=utf-8",
		});
	});

	it("serves a release disk image as immutable with its version", () => {
		expect(routeForPath(DMG_PATH)).toEqual({
			key: `releases/${VERSION}/${DMG_FILE}`,
			kind: "dmg",
			version: VERSION,
			cacheControl: "public, max-age=31536000, immutable",
			contentType: "application/octet-stream",
		});
	});

	it("accepts the /beta/ aliases for the same object", () => {
		expect(routeForPath(`/beta/${VERSION}/${DMG_FILE}`)?.key).toBe(
			`releases/${VERSION}/${DMG_FILE}`,
		);
		expect(routeForPath(`/beta/${DMG_FILE}`)?.key).toBe(`releases/${VERSION}/${DMG_FILE}`);
		expect(routeForPath(`/beta/${DMG_FILE}`)?.version).toBe(VERSION);
	});

	it("serves the feed pointers with a one-minute cache", () => {
		expect(routeForPath("/beta/appcast.xml")).toMatchObject({
			key: "appcast.xml",
			kind: "file",
			version: "",
			cacheControl: "public, max-age=60",
			contentType: "application/xml; charset=utf-8",
		});
		expect(routeForPath("/beta/beta.json")).toMatchObject({
			key: "beta.json",
			contentType: "application/json; charset=utf-8",
		});
		expect(routeForPath(`/notes/${VERSION}.html`)).toMatchObject({
			key: `notes/${VERSION}.html`,
			kind: "file",
			version: VERSION,
			contentType: "text/html; charset=utf-8",
		});
	});

	it("serves an update zip and its deltas as immutable archives", () => {
		expect(routeForPath(ZIP_PATH)).toEqual({
			key: `releases/${VERSION}/${ZIP_FILE}`,
			kind: "archive",
			version: VERSION,
			cacheControl: "public, max-age=31536000, immutable",
			contentType: "application/octet-stream",
		});
		expect(routeForPath(`/beta/${ZIP_FILE}`)?.key).toBe(`releases/${VERSION}/${ZIP_FILE}`);
		// A developer-ID zip carries no -unsigned marker.
		expect(
			routeForPath(`/releases/${VERSION}/delu-pad-${VERSION}+20261213T0000Z-macos-arm64.zip`)
				?.kind,
		).toBe("archive");
		expect(routeForPath(`/releases/${VERSION}/${ZIP_FILE}.delta`)?.kind).toBe("archive");
	});

	it("refuses everything else", () => {
		for (const path of [
			"/",
			"/secret.txt",
			"/install.sh/extra",
			"/releases/0.2.0-beta.1/not-a-dmg.txt",
			"/releases/0.2.0-beta.1/delu-pad-0.2.0-beta.1+20261213T0000Z-macos-arm64.dmg",
			"/releases/../install.sh",
			"/releases//x.dmg",
			"/beta/other.dmg",
			"/appcast.xml",
			"/beta.json",
			"/notes/0.2.0-alpha.1.html",
			"/notes/0.2.0.html",
			`/releases/${VERSION}/delu-pad-${VERSION}+20261213T0000Z-macos-arm64.zip.delta/extra`,
			"install.sh",
			"",
		]) {
			expect(routeForPath(path), path).toBeNull();
		}
	});
});

describe("versionFromFileName", () => {
	it("reads the version before the build stamp", () => {
		expect(versionFromFileName(DMG_FILE)).toBe(VERSION);
		expect(
			versionFromFileName("delu-pad-0.2.0-beta.2+20270101T1200Z-macos-x86_64-unsigned.dmg"),
		).toBe("0.2.0-beta.2");
		expect(versionFromFileName("delu-pad-0.2.0-macos-arm64-unsigned.dmg")).toBe("0.2.0");
		expect(versionFromFileName("install.sh")).toBe("");
		expect(versionFromFileName("delu-pad-.dmg")).toBe("");
	});
});

describe("clientClass", () => {
	it("classifies curl, browser and everything else", () => {
		expect(clientClass("curl/8.7.1")).toBe("curl");
		expect(clientClass("CURL/8.7.1")).toBe("curl");
		expect(
			clientClass(
				"Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/120 Safari/537.36",
			),
		).toBe("browser");
		expect(clientClass("Wget/1.24.5")).toBe("other");
		expect(clientClass("")).toBe("other");
		expect(clientClass(null)).toBe("other");
	});
});

describe("parseSingleRange", () => {
	it("parses closed, open-ended and suffix ranges", () => {
		expect(parseSingleRange("bytes=10-19", 1000)).toEqual({
			offset: 10,
			length: 10,
		});
		expect(parseSingleRange("bytes=990-", 1000)).toEqual({
			offset: 990,
			length: 10,
		});
		expect(parseSingleRange("bytes=-25", 1000)).toEqual({
			offset: 975,
			length: 25,
		});
		expect(parseSingleRange("bytes=-2000", 1000)).toEqual({
			offset: 0,
			length: 1000,
		});
		expect(parseSingleRange("bytes=0-99999", 1000)).toEqual({
			offset: 0,
			length: 1000,
		});
	});

	it("marks ranges past the end unsatisfiable", () => {
		expect(parseSingleRange("bytes=1000-", 1000)).toBe("unsatisfiable");
		expect(parseSingleRange("bytes=99999-", 1000)).toBe("unsatisfiable");
		expect(parseSingleRange("bytes=20-10", 1000)).toBe("unsatisfiable");
		expect(parseSingleRange("bytes=-0", 1000)).toBe("unsatisfiable");
		expect(parseSingleRange("bytes=0-", 0)).toBe("unsatisfiable");
	});

	it("ignores malformed and multi-range headers", () => {
		expect(parseSingleRange("bytes=-", 1000)).toBeNull();
		expect(parseSingleRange("bytes=0-9,20-29", 1000)).toBeNull();
		expect(parseSingleRange("items=0-9", 1000)).toBeNull();
		expect(parseSingleRange("nonsense", 1000)).toBeNull();
	});
});

describe("countryCode", () => {
	it("keeps two-character codes and drops the rest", () => {
		expect(countryCode("DE")).toBe("DE");
		expect(countryCode("T1")).toBe("T1");
		expect(countryCode(undefined)).toBe("");
		expect(countryCode("de")).toBe("");
		expect(countryCode("TOOLONG")).toBe("");
		expect(countryCode("D")).toBe("");
	});
});

describe("cloudflare.config.ts observability (privacy)", () => {
	it("keeps invocation logs and traces off", () => {
		// Invocation logs store request headers (client IP, full
		// User-Agent) and cf properties; traces store the original
		// User-Agent, ASN and city-level geo. The download site must
		// store none of that (hosting.md), so both stay off. Error
		// logging stays on: the Worker logs nothing itself.
		const observability = config.worker?.observability;
		expect(observability).toBeDefined();
		expect(observability?.logs?.invocationLogs).toBe(false);
		expect(observability?.traces?.enabled).toBe(false);
	});
});

describe("cloudflare.config.ts routes", () => {
	const HOST = "beta.example.com";
	const patterns = (config.worker?.triggers ?? []).map((trigger) =>
		trigger.type === "fetch" ? trigger.pattern : "",
	);
	// Cloudflare's rule: the only wildcard here is a final "*", and a pattern
	// without one matches that address exactly.
	const routed = (path: string) =>
		patterns.filter((pattern) =>
			pattern.endsWith("*")
				? `${HOST}${path}`.startsWith(pattern.slice(0, -1))
				: `${HOST}${path}` === pattern,
		);
	// Every inner path routeForPath serves.
	const served = [
		...smallFilePaths(),
		DMG_PATH,
		ZIP_PATH,
		`${ZIP_PATH}.delta`,
		`/releases/${VERSION}/delu-pad-${VERSION}.delta`,
		`/beta/${VERSION}/${DMG_FILE}`,
		`/beta/${DMG_FILE}`,
		`/beta/${ZIP_FILE}`,
		`/notes/${VERSION}.html`,
	];

	it("routes every served path, under the prefix and at the old address", () => {
		for (const path of served) {
			expect(routeForPath(path), path).not.toBeNull();
			// One route per address: the prefix route for the new one...
			expect(routed(DL(path)), DL(path)).toEqual([`${HOST}${DOWNLOADS_PREFIX}/*`]);
			// ...and one legacy route for the old one (it answers 301).
			expect(routed(path), path).toHaveLength(1);
			expect(LEGACY_ROUTE_PATHS.map((legacy) => `${HOST}${legacy}`)).toContain(
				routed(path)[0],
			);
		}
	});

	it("leaves the website's own pages to the website", () => {
		for (const path of [
			"/",
			"/index.html",
			"/favicon.ico",
			"/notes",
			"/releases",
			"/downloads",
		]) {
			expect(routed(path), path).toEqual([]);
		}
	});

	it("routes nothing the Worker would only answer with 404 by design", () => {
		// Each pattern serves (or redirects) at least one allowlisted path.
		for (const pattern of patterns) {
			const stem = pattern.slice(HOST.length).replace(/\*$/, "");
			expect(
				served.some((path) => DL(path).startsWith(stem) || path.startsWith(stem)),
				pattern,
			).toBe(true);
		}
		expect(patterns).toHaveLength(1 + LEGACY_ROUTE_PATHS.length);
		expect(patterns).toHaveLength(7);
	});
});

describe("resolvePath", () => {
	it("serves a path below the prefix with the same route as routeForPath", () => {
		for (const path of [
			"/install.sh",
			"/SHA256SUMS",
			DMG_PATH,
			`/beta/${DMG_FILE}`,
			`/notes/${VERSION}.html`,
		]) {
			expect(resolvePath(DL(path)), path).toEqual({
				route: routeForPath(path),
				legacy: false,
			});
		}
	});

	it("marks the old unprefixed addresses as legacy", () => {
		for (const path of [
			"/install.sh",
			"/SHA256SUMS",
			"/tester-guide.md",
			DMG_PATH,
			"/beta/appcast.xml",
		]) {
			expect(resolvePath(path), path).toEqual({ route: routeForPath(path), legacy: true });
		}
	});

	it("refuses what is neither", () => {
		for (const path of [
			"/",
			"/downloads",
			"/downloads/",
			"/downloads/secret.txt",
			"/downloads//install.sh",
			"/downloads/downloads/install.sh",
			"/downloadsinstall.sh",
			"/downloads/releases/../install.sh",
			"/secret.txt",
		]) {
			expect(resolvePath(path), path).toBeNull();
		}
	});
});

describe("dataPointFor", () => {
	it("holds only the path, version, class, country and counts", () => {
		const route = routeForPath(DMG_PATH);
		if (!route) throw new Error("fixture path must route");
		const point = dataPointFor(
			route,
			"curl/8.7.1 from 203.0.113.9 with a long user agent string",
			"DE",
			1,
			1000,
		);
		expect(point).toEqual({
			blobs: [`releases/${VERSION}/${DMG_FILE}`, VERSION, "curl", "DE"],
			doubles: [1, 1000],
			indexes: [`releases/${VERSION}/${DMG_FILE}`],
		});
		const resumed = dataPointFor(route, "curl/8.7.1", "DE", 0, 100);
		expect(resumed.doubles).toEqual([0, 100]);
		const text = JSON.stringify(point);
		expect(text).not.toContain("203.0.113.9");
		expect(text).not.toContain("user agent string");
	});
});

describe("fetch (simulated bucket)", () => {
	it("serves install.sh with its headers and a quoted ETag", async () => {
		const res = await getDl("/install.sh", {
			headers: { "user-agent": "curl/8.7.1" },
		});
		expect(res.status).toBe(200);
		expect(await res.text()).toBe(INSTALLER);
		expect(res.headers.get("content-type")).toBe("text/plain; charset=utf-8");
		expect(res.headers.get("cache-control")).toBe("public, max-age=60");
		expect(res.headers.get("content-length")).toBe(
			String(new TextEncoder().encode(INSTALLER).length),
		);
		expect(res.headers.get("etag")).toMatch(/^"/);
	});

	it("answers 404 for a path that is not allowlisted, object or not", async () => {
		expect((await getDl("/secret.txt")).status).toBe(404);
		expect((await getDl("/")).status).toBe(404);
		expect((await getDl(`/releases/${VERSION}/missing.dmg`)).status).toBe(404);
	});

	it("serves the disk image immutable, with range support", async () => {
		const res = await getDl(DMG_PATH);
		expect(res.status).toBe(200);
		expect(res.headers.get("cache-control")).toBe("public, max-age=31536000, immutable");
		expect(res.headers.get("content-type")).toBe("application/octet-stream");
		expect(res.headers.get("accept-ranges")).toBe("bytes");
		expect(res.headers.get("content-length")).toBe("1000");
		expect(await res.arrayBuffer()).toEqual(await new Blob([DMG_BYTES.buffer]).arrayBuffer());
	});

	it("answers a single byte range with 206 and Content-Range", async () => {
		const res = await getDl(DMG_PATH, {
			headers: { range: "bytes=10-19" },
		});
		expect(res.status).toBe(206);
		expect(res.headers.get("content-range")).toBe("bytes 10-19/1000");
		expect(res.headers.get("content-length")).toBe("10");
		const body = new Uint8Array(await res.arrayBuffer());
		expect(body).toEqual(DMG_BYTES.slice(10, 20));
	});

	it("answers an unsatisfiable range with 416", async () => {
		const res = await getDl(DMG_PATH, {
			headers: { range: "bytes=99999-" },
		});
		expect(res.status).toBe(416);
		expect(res.headers.get("content-range")).toBe("bytes */1000");
	});

	it("serves the /beta/ alias for the same disk image", async () => {
		const res = await getDl(`/beta/${DMG_FILE}`);
		expect(res.status).toBe(200);
		expect(res.headers.get("content-length")).toBe("1000");
	});

	it("serves the feed pointers and notes page with a one-minute cache", async () => {
		const appcast = await getDl("/beta/appcast.xml");
		expect(appcast.status).toBe(200);
		expect(appcast.headers.get("content-type")).toBe("application/xml; charset=utf-8");
		expect(appcast.headers.get("cache-control")).toBe("public, max-age=60");
		expect(await appcast.text()).toBe(APPCAST);
		const manifest = await getDl("/beta/beta.json");
		expect(manifest.status).toBe(200);
		expect(manifest.headers.get("content-type")).toBe("application/json; charset=utf-8");
		expect(await manifest.text()).toBe(BETA_JSON);
		const notes = await getDl(`/notes/${VERSION}.html`);
		expect(notes.status).toBe(200);
		expect(notes.headers.get("content-type")).toBe("text/html; charset=utf-8");
		expect(await notes.text()).toBe(NOTES_HTML);
	});

	it("serves an update zip immutable, with range support", async () => {
		const res = await getDl(ZIP_PATH);
		expect(res.status).toBe(200);
		expect(res.headers.get("cache-control")).toBe("public, max-age=31536000, immutable");
		expect(res.headers.get("accept-ranges")).toBe("bytes");
		const ranged = await getDl(ZIP_PATH, { headers: { range: "bytes=0-9" } });
		expect(ranged.status).toBe(206);
		expect(new Uint8Array(await ranged.arrayBuffer())).toEqual(DMG_BYTES.slice(0, 10));
	});

	it("answers HEAD with headers and no body", async () => {
		const res = await getDl(DMG_PATH, { method: "HEAD" });
		expect(res.status).toBe(200);
		expect(res.headers.get("content-length")).toBe("1000");
		expect(await res.text()).toBe("");
	});

	it("answers a matching conditional GET with 304", async () => {
		const first = await getDl("/install.sh");
		const etag = first.headers.get("etag");
		if (!etag) throw new Error("first response must carry an ETag");
		const res = await getDl("/install.sh", {
			headers: { "if-none-match": etag },
		});
		expect(res.status).toBe(304);
		expect(await res.text()).toBe("");
	});

	it("answers a failed If-Match with 412, not 304", async () => {
		const res = await getDl("/install.sh", {
			headers: { "if-match": '"no-such-etag"' },
		});
		expect(res.status).toBe(412);
		expect(await res.text()).toBe("");
	});

	it("serves a matching If-Match normally", async () => {
		const first = await getDl("/install.sh");
		const etag = first.headers.get("etag");
		if (!etag) throw new Error("first response must carry an ETag");
		const res = await getDl("/install.sh", {
			headers: { "if-match": etag },
		});
		expect(res.status).toBe(200);
	});

	it("answers a failed If-Unmodified-Since with 412", async () => {
		const res = await getDl("/install.sh", {
			headers: { "if-unmodified-since": "Wed, 01 Jan 2020 00:00:00 GMT" },
		});
		expect(res.status).toBe(412);
	});

	it("answers a failed If-Match on HEAD with 412", async () => {
		const res = await getDl("/install.sh", {
			method: "HEAD",
			headers: { "if-match": '"no-such-etag"' },
		});
		expect(res.status).toBe(412);
		expect(await res.text()).toBe("");
	});

	it("refuses other methods with 405", async () => {
		const res = await getDl("/install.sh", { method: "POST" });
		expect(res.status).toBe(405);
		expect(res.headers.get("allow")).toContain("GET");
		expect(res.headers.get("allow")).toContain("HEAD");
	});
});

describe("legacy addresses (301 to the prefix)", () => {
	const ORIGIN = "https://beta.example.com";

	it("redirects every old address to the same path under /downloads", async () => {
		for (const path of [
			"/install.sh",
			"/SHA256SUMS",
			"/tester-guide.md",
			DMG_PATH,
			ZIP_PATH,
			`/beta/${DMG_FILE}`,
			`/beta/${VERSION}/${DMG_FILE}`,
			"/beta/appcast.xml",
			"/beta/beta.json",
			`/notes/${VERSION}.html`,
		]) {
			const res = await get(path, { redirect: "manual" });
			expect(res.status, path).toBe(301);
			expect(res.headers.get("location"), path).toBe(`${ORIGIN}${DL(path)}`);
			expect(res.headers.get("cache-control"), path).toBe("public, max-age=3600");
			expect(await res.text(), path).toBe("Moved Permanently\n");
		}
	});

	it("keeps the query string and answers HEAD the same way", async () => {
		const res = await get("/install.sh?x=1", { method: "HEAD", redirect: "manual" });
		expect(res.status).toBe(301);
		expect(res.headers.get("location")).toBe(`${ORIGIN}/downloads/install.sh?x=1`);
	});

	it("follows through to the file, range requests included", async () => {
		const res = await get(DMG_PATH, { headers: { range: "bytes=0-9" }, redirect: "follow" });
		expect(res.status).toBe(206);
		expect(new Uint8Array(await res.arrayBuffer())).toEqual(DMG_BYTES.slice(0, 10));
	});

	it("does not redirect what the Worker would not serve, and refuses other methods", async () => {
		expect((await get("/secret.txt")).status).toBe(404);
		expect(
			(await get(`/releases/${VERSION}/not-a-dmg.txt`, { redirect: "manual" })).status,
		).toBe(404);
		expect((await get("/downloads/downloads/install.sh", { redirect: "manual" })).status).toBe(
			404,
		);
		const post = await get("/install.sh", { method: "POST", redirect: "manual" });
		expect(post.status).toBe(405);
		expect(post.headers.get("location")).toBeNull();
	});

	it("serves a missing object under the prefix as 404, not a redirect loop", async () => {
		const res = await getDl(
			`/releases/${VERSION}/delu-pad-${VERSION}+20990101T0000Z-macos-arm64-unsigned.dmg`,
		);
		expect(res.status).toBe(404);
	});
});

describe("counting (spy dataset)", () => {
	function spy() {
		const points: AnalyticsEngineDataPoint[] = [];
		const dataset: AnalyticsEngineDataset = {
			writeDataPoint(point: AnalyticsEngineDataPoint) {
				points.push(point);
			},
		};
		return { points, dataset };
	}

	it("counts a full GET once with all its bytes", async () => {
		const { points, dataset } = spy();
		const res = await serveBetaDownload(
			new Request(`https://beta.example.com${DL(DMG_PATH)}`),
			{
				BETA_BUCKET: env.BETA_BUCKET,
				DOWNLOADS: dataset,
			},
		);
		expect(res.status).toBe(200);
		expect(points).toHaveLength(1);
		expect(points[0]?.doubles).toEqual([1, 1000]);
	});

	it("counts a range starting at byte 0 as the download", async () => {
		const { points, dataset } = spy();
		const res = await serveBetaDownload(
			new Request(`https://beta.example.com${DL(DMG_PATH)}`, {
				headers: { range: "bytes=0-99" },
			}),
			{ BETA_BUCKET: env.BETA_BUCKET, DOWNLOADS: dataset },
		);
		expect(res.status).toBe(206);
		expect(points).toHaveLength(1);
		expect(points[0]?.doubles).toEqual([1, 100]);
	});

	it("records a resumed chunk's bytes without counting a download", async () => {
		const { points, dataset } = spy();
		const res = await serveBetaDownload(
			new Request(`https://beta.example.com${DL(DMG_PATH)}`, {
				headers: { range: "bytes=100-199" },
			}),
			{ BETA_BUCKET: env.BETA_BUCKET, DOWNLOADS: dataset },
		);
		expect(res.status).toBe(206);
		expect(points).toHaveLength(1);
		expect(points[0]?.doubles).toEqual([0, 100]);
	});

	it("counts every alias under the canonical bucket key", async () => {
		const { points, dataset } = spy();
		for (const path of [DMG_PATH, `/beta/${VERSION}/${DMG_FILE}`, `/beta/${DMG_FILE}`]) {
			const res = await serveBetaDownload(
				new Request(`https://beta.example.com${DL(path)}`),
				{
					BETA_BUCKET: env.BETA_BUCKET,
					DOWNLOADS: dataset,
				},
			);
			expect(res.status, path).toBe(200);
		}
		expect(points).toHaveLength(3);
		for (const point of points) {
			expect(point.blobs?.[0]).toBe(`releases/${VERSION}/${DMG_FILE}`);
			expect(point.indexes).toEqual([`releases/${VERSION}/${DMG_FILE}`]);
		}
	});

	it("writes no point for HEAD, 301, 304, 404, 405, 412 or 416", async () => {
		const seeded = await env.BETA_BUCKET.head("install.sh");
		if (!seeded) throw new Error("fixture install.sh must exist");
		const cases: Array<[string, Request, number]> = [
			[
				"HEAD",
				new Request(`https://beta.example.com${DL(DMG_PATH)}`, { method: "HEAD" }),
				200,
			],
			[
				"304",
				new Request(`https://beta.example.com${DL("/install.sh")}`, {
					headers: { "if-none-match": seeded.httpEtag },
				}),
				304,
			],
			[
				"404 unknown path",
				new Request(`https://beta.example.com${DL("/secret.txt")}`),
				404,
			],
			[
				"404 missing object",
				new Request(
					`https://beta.example.com${DL("/releases/")}${VERSION}/delu-pad-${VERSION}+20990101T0000Z-macos-arm64-unsigned.dmg`,
				),
				404,
			],
			[
				"301 old address",
				new Request(`https://beta.example.com${DMG_PATH}`, { redirect: "manual" }),
				301,
			],
			[
				"405",
				new Request(`https://beta.example.com${DL("/install.sh")}`, { method: "POST" }),
				405,
			],
			[
				"412",
				new Request(`https://beta.example.com${DL("/install.sh")}`, {
					headers: { "if-match": '"no-such-etag"' },
				}),
				412,
			],
			[
				"416",
				new Request(`https://beta.example.com${DL(DMG_PATH)}`, {
					headers: { range: "bytes=99999-" },
				}),
				416,
			],
		];
		for (const [name, request, status] of cases) {
			const { points, dataset } = spy();
			const res = await serveBetaDownload(request, {
				BETA_BUCKET: env.BETA_BUCKET,
				DOWNLOADS: dataset,
			});
			expect(res.status, name).toBe(status);
			expect(points, name).toHaveLength(0);
		}
	});
});
