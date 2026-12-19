# Delupad site

The landing page for Delupad, a writing app whose built-in reader asks questions and never writes. A static site: Astro, built and run with Bun. This folder stands alone and can move to its own repository as it is.

## Run it

```sh
bun install
bun run dev        # http://127.0.0.1:8859
bun run build      # writes dist/
bun run preview    # serves dist/ on http://127.0.0.1:8858
bun run check:copy # fails if a banned word reached the pages
cd worker && bun install && bun test   # the click handler's tests
```

`dist/` is plain files. Any static host works, and so does `python3 -m http.server --directory dist`.

## Checks

```sh
bunx playwright install chromium webkit   # once
bun run check       # every change, about 10 s
bun run check:all   # before a merge, about 30 s
```

Both build into `../target/site-check` (never `dist/`), then run `tsc`, the copy rules, the thought scene's physics as plain `bun test` (`tests/unit/`) and the browser checks (`tests/browser/`): the scene frame by frame (black words, words on words), every control changes something in view, pressed buttons stay put, nothing sticks out sideways, reduced motion, the keyboard, an idle page that asks for no frame, reload and back in the middle of the page, a resize mid-scene, no JavaScript. The pages are served with `dist/_headers`, so a script the policy blocks fails the run. `check` uses 390 and 1352x1370; `check:all` adds 320, 768, 900, 1440, WebKit for the scene, and the long-task check, which runs alone and is not judged when the machine's load is over 12.

The browser checks run on Playwright's fake clock and wait for states (one exception, in the WebKit reload check, says why). The reload check starts its own server on a free loopback port. One browser per engine, at most four pages at once. `ONLY="controls 390" bun tests/browser.mjs` runs one check against the last build.

## Opening the beta

The beta section is a table: each platform with its icon and status. The rows and the platform sentence live in `src/config.ts`. One more value there adds a download button:

```ts
betaUrl: "",
```

- **Empty (today):** no button. The nav's "Beta" and the footer link scroll to the table.
- **Set to a URL:** a "Download the beta" button appears under the platform table.

`url` is the site's public address; set it to get a canonical link and a share picture.

## The local AI switch

One value in `src/config.ts` switches one line of the page:

```ts
localAi: false,
```

In *Does it write for me?*, the provider line is "Use your own AI provider." while it is false (today) and "Use your own AI provider, or a local model on your computer." while it is true. Nothing else changes. Turn it on in the same commit as pointing the site at a build that offers the local model.

"No LLM required." and "Runs on your device after one small download." by the question chips always show: they are about finding similar notes, which Delupad does on your device with a small embeddings model, not an LLM.

## Where things are

| Path | What it holds |
| --- | --- |
| `src/pages/index.astro` | The page: hero, Meet Delu, Does it write for me?, Graph, the small app, Will it keep up?, Where do my notes live?, Where does it run? |
| `src/components/Graph.astro` | The big Graph, drawn as SVG (wide and phone drawings, same tensions) |
| `src/components/SpeedSlot.astro` | The thought cloud in *Will it keep up?* (version A, self-contained and swappable): cloud, dissolving right edge, flying letters and pad sheet, wide and phone compositions |
| `src/components/Logo.astro` | The pad mark, face drawn in two paths (eyes, mouth) so it can peek |
| `src/components/Glyph.astro` | The small mark each kind of question carries in the app |
| `src/components/OsIcon.astro` | The platform marks in the beta table (Apple, Android and Linux from Simple Icons, CC0) |
| `src/layouts/Base.astro` | Head, nav, footer, and the small inline script that gates motion |
| `src/bench-data.ts` | The small app's eight notes, links, tags, map positions and questions; the page and `bench.ts` both render from it |
| `src/scripts/asks.ts` | The Meet Delu question player (one question at a time, argue-back threads) |
| `src/scripts/bench.ts` | The small app: find, open, tick, write, link, tag, drag on its map, ask a found question |
| `src/scripts/motion.ts` | GSAP scenes, started by `seen.ts`. The page is complete without it |
| `src/scripts/seen.ts` | "Once it comes into view", with IntersectionObserver |
| `src/headers.ts` | Writes `dist/_headers`, the safety headers for the host, at build |
| `src/scripts/clicks.ts` | Anonymous click counts (under 1 KB) |
| `src/config.ts` | Site values: url, betaUrl, localAi, clicks hosts, platform rows |
| `src/styles/tokens.css` | Every colour, face, size, space and easing. Nothing else defines one |
| `src/styles/global.css` | The rest of the CSS |
| `worker/` | The Cloudflare Worker: `index.ts` (routes `/e`), `clicks.ts` (the click handler and its allowlist), `clicks.test.ts`, `cloudflare.config.ts` (the one deploy config), `wrangler.config.ts` (build setting: the assets directory) |
| `DESIGN.md` | The design direction, motion scenes and the slop-test result |
| `COPY.md` | Every line of copy on the page, and why it stays |

The page uses no app captures. The draft and questions, the Graph and the small app are rebuilt in HTML and SVG from the app's own parts (tokens, card shapes, colours), so nothing is a picture of the app that could go stale. The file view under *Where do my notes live?* is that same small app's open note as Markdown, kept in step by `bench.ts`.

## Rules the page keeps

- **Copy.** Short, concrete, plain English. The product is "Delupad". Delu is introduced before it is used as a name. Three words are banned from the copy; `bun run check:copy` knows them.
- **Platforms.** The platform rows and sentence are constants in `src/config.ts`. Change them there only. The sentence is the table's caption for screen readers.
- **Motion is an extra.** With no JavaScript, or with reduced motion, the page is laid out complete and still. No scene is pinned. Without JavaScript the question player bar is hidden and every card shows stacked. Font licences ship in `public/licenses/` (in `dist/licenses/`).
- **Tokens.** Colours are OKLCH custom properties. Type and space use a fluid (Utopia) scale from a 360 px phone to a 1440 px desktop.
- **"Will it keep up?"** Its picture (`src/components/SpeedSlot.astro`, the thought cloud) sits on the right on wide screens and below the text on phones; swap it by replacing that one component and its timeline in `motion.ts`.

## Deploy (Cloudflare Workers with static assets, `cf` CLI)

The site deploys as one Worker that serves `dist/` and counts anonymous clicks. It is deployed with Cloudflare's `cf` CLI, set up by `cf migrate` from the old `wrangler.jsonc`, which is gone: `worker/cloudflare.config.ts` is the only config.

Two toolchains, on purpose:

- **Bun** (checked with 1.4.5) builds the site: `bun install` and `bun run build` here in `site/`.
- **Node.js** runs `cf` (1.1.0, pinned in `worker/package.json`). `cf` 1.1.0 needs Node `^22.23.0 || ^24.22.0 || ^26.12.0` (its `engines` field; checked with Node 24.22.3) and does not run on Bun: "When `cf` runs on Bun, commands that load `cloudflare.config.ts` fail." Run it with `npx cf …`, never `bunx cf`.

The Worker lives in its own small package, `worker/`, next to the site rather than in `site/package.json`. `cf` hands a build to the detected framework first, so in `site/` it runs `astro build` and then looks for the Astro Cloudflare adapter's output, which a static site does not have. In `worker/` there is no framework, so `cf` builds with Wrangler, as the docs describe for a migrated project. The site stays a plain static build.

What `worker/cloudflare.config.ts` declares:

- `entrypoint: "./index.ts"`: `/e` goes to `clicks.ts`, everything else to `env.ASSETS.fetch`.
- `assets.runWorkerFirst: ["/e"]`: only the click endpoint runs the Worker first; every page, picture and font comes straight from the assets with no Worker call. (`run_worker_first` becomes `worker.assets.runWorkerFirst`.)
- `env.ASSETS: bindings.assets()` and, in `worker/wrangler.config.ts`, `assetsDirectory: "../dist"`: the Astro build, served as static assets. (`assets.directory` is a build setting and lives in `wrangler.config.ts`, not in `cloudflare.config.ts`.)
- `env.CLICKS: bindings.analyticsEngineDataset({ name: "delupad_clicks" })`: the click counts. There is nothing to create first; the dataset is created on the first write.
- `domains: ["beta.example.com"]`: the custom domain (a placeholder: put the deployment's own domain here, and set `PUBLIC_SITE_URL`, `PUBLIC_SITE_HOST`, `PUBLIC_CREDIT_NAME` and `PUBLIC_CREDIT_URL` when building). It is applied when the Worker is deployed, and Cloudflare creates the DNS record and certificate.
- `observability.enabled: false`: no request logs, which would hold IP addresses and user agents.

To deploy (only on the owner's go; live since 14 December 2026):

```sh
cd site
bun install && bun run build        # dist/
cd worker
bun install                         # cf and wrangler into worker/node_modules
npx cf auth login                   # once; cf keeps its own sign-in, separate from Wrangler's
npx cf auth whoami
npx cf deploy --dry-run             # builds and checks, uploads nothing
npx cf deploy
```

`beta.example.com` must be in a zone on the same Cloudflare account (`example.com`). If your sign-in can reach more than one account, set `CLOUDFLARE_ACCOUNT_ID` or add `accountId` to `cloudflare.config.ts`. `cf` asks otherwise.

Local check with no sign-in and no account calls:

```sh
cd site && bun run build
cd worker
CF_SEND_TELEMETRY=0 npx cf dev -- --port 8787 --ip localhost
```

Then open http://localhost:8787. The bindings run locally, and the page only sends clicks on the host named by `PUBLIC_SITE_HOST` at build time, `localhost:8787` and `127.0.0.1:8787` (`clicks.hosts` in `src/config.ts`). The handler's tests: `cd worker && bun test`.

Live logs are off on purpose. `cf` has no `tail` yet; the docs point to `npx wrangler tail delupad-site` for that.

## Click counts

What is collected, per click on one of the elements below: the event name, a label from a fixed list, the page section, the viewport class (`m` phone or `d` desktop, at 40em), and the host of the site that sent the visitor (only on the first click of a visit, only when it is another site). Nothing else: no cookies, no client or session ids, no IP address, no user agent, no full URLs, no free text, no third-party script.

How it works:

- `src/scripts/clicks.ts` (under 1 KB, loaded with the page's deferred modules) listens for clicks on elements with `data-ev`. It does nothing unless the page runs on one of `clicks.hosts`, and nothing when the browser sends Do Not Track or Global Privacy Control. In-page clicks are batched (up to 10, sent after 2 s or when the page is hidden); a link that leaves the page sends at once. It uses `navigator.sendBeacon`, so it never blocks navigation, and a missing `/e` (a plain static preview) costs nothing: no request is made there.
- `worker/clicks.ts` accepts `POST /e` from the same origin only, honours `Sec-GPC` and `DNT` again, refuses bodies over 2 KB or with more than 10 events, keeps only events, labels and sections from fixed lists, and writes one data point per click: `index1` and `blob1` the event, `blob2` the label, `blob3` the section, `blob4` the viewport, `blob5` the referrer host, `double1` = 1.

| Event | Element | Label |
| --- | --- | --- |
| `skip_link` | "Skip to the page" (keyboard users) | |
| `nav_home` | Header logo | |
| `nav_beta` | Header "Beta" button | |
| `hero_meet_delu` | Hero "Meet Delu" | |
| `hero_try` | Hero "Try it without AI" | |
| `underline_to_card` | An underline in the Meet Delu draft (shows its question) | `assume`, `contra`, `steel` or `fallacy` |
| `question_tab` | A progress segment above the Meet Delu question (picks that kind) | `assume`, `contra`, `steel` or `fallacy` |
| `questions_play` | The play/pause button beside the segments | `pause` or `play` (what the click did) |
| `next_click` | The Next question button beside play/pause | |
| `graph_mode` | Graph switch | `all` or `tensions` (the mode chosen) |
| `bench_ask` | A question chip in the small app (puts it in the open note) | `work`, `torch` or `rent` |
| `zed_link` | "Zed" in the Will it keep up? lines (zed.dev) | |
| `beta_download` | "Download the beta" (shown once `site.betaUrl` is set) | |
| `foot_home` | Footer logo | |
| `foot_top` | Footer "Back to top" | |
| `credit_link` | Footer credit (`credit` in `src/config.ts`) | |

The page says so in its footer: "This site counts anonymous visits and clicks."

## Visitor statistics

Visits come from Cloudflare Web Analytics (dashboard: Web Analytics, `example.com`), which Cloudflare adds to the live page by itself; nothing in this folder loads it. It reports page views, the referring page and load times to the site's own `/cdn-cgi/rum`. It is the one script from another host the safety headers allow (`src/headers.ts`).

### Querying

Run SQL against the dataset with `cf analytics-engine sql query` (after `npx cf auth login`; it calls the Analytics Engine SQL API, `POST /accounts/{account_id}/analytics_engine/sql`). Analytics Engine may sample at high volume, so count with `SUM(_sample_interval)`, not `COUNT()`. Add `--dry-run` to see the request without sending it.

```sh
cd site/worker
npx cf analytics-engine sql query --body "SELECT blob1 AS event, SUM(_sample_interval) AS clicks FROM delupad_clicks WHERE timestamp > NOW() - INTERVAL '7' DAY GROUP BY event ORDER BY clicks DESC"
```

The result is newline-delimited JSON; add `FORMAT JSON` to the query for one JSON object. Longer queries read better from a file: `npx cf analytics-engine sql query --file query.sql`.

Per CTA, phone against desktop (the header Beta button and the two hero buttons):

```sql
SELECT blob1 AS event, blob4 AS viewport, SUM(_sample_interval) AS clicks
FROM delupad_clicks
WHERE blob1 IN ('nav_beta', 'hero_meet_delu', 'hero_try') AND timestamp > NOW() - INTERVAL '30' DAY
GROUP BY event, viewport ORDER BY event, viewport
```

Which Graph mode people pick, and which found-question chips they put in a note:

```sql
SELECT blob1 AS event, blob2 AS choice, SUM(_sample_interval) AS clicks
FROM delupad_clicks
WHERE blob1 IN ('graph_mode', 'bench_ask') AND timestamp > NOW() - INTERVAL '30' DAY
GROUP BY event, choice ORDER BY event, choice
```

Outbound links per day (Zed, the credit, the beta download):

```sql
SELECT toStartOfDay(timestamp) AS day, blob1 AS event, SUM(_sample_interval) AS clicks
FROM delupad_clicks
WHERE blob1 IN ('zed_link', 'credit_link', 'beta_download') AND timestamp > NOW() - INTERVAL '30' DAY
GROUP BY day, event ORDER BY day
```

Where visitors came from (first click of a visit only):

```sql
SELECT blob5 AS from_host, SUM(_sample_interval) AS clicks
FROM delupad_clicks
WHERE blob5 != '' AND timestamp > NOW() - INTERVAL '30' DAY
GROUP BY from_host ORDER BY clicks DESC LIMIT 20
```

### Sources (checked 14 Dec 2026)

- `cf` migration (`cf migrate --dry-run`, `cf migrate`, the Wrangler bundler and `wrangler.config.ts`): https://developers.cloudflare.com/cf/wrangler/migrate/
- Wrangler-to-`cf` config reference (`assets.binding` → `bindings.assets()`, `run_worker_first` → `worker.assets.runWorkerFirst`, `assets.directory` → build settings, `observability` → `worker.observability`): https://developers.cloudflare.com/cf/wrangler/reference/
- `cloudflare.config.ts` (`runWorkerFirst`, `domains`, `bindings.analyticsEngineDataset`): https://developers.cloudflare.com/cf/projects/cloudflare-config/
- How `cf` picks the build tool (framework command first, then Wrangler): https://developers.cloudflare.com/cf/projects/
- Install, requirements (Node, not Bun), sign-in and account selection: https://developers.cloudflare.com/cf/get-started/
- Using `cf` with coding agents: https://developers.cloudflare.com/cf/agents/
- `CF_SEND_TELEMETRY`: https://developers.cloudflare.com/cf/environment-variables/
- Custom Domains (DNS record and certificate made on attach): https://developers.cloudflare.com/workers/configuration/routing/custom-domains/
- Analytics Engine datasets are created on the first write: https://developers.cloudflare.com/analytics/analytics-engine/get-started/
- Static assets with a Worker script, `binding` and `run_worker_first` route patterns: https://developers.cloudflare.com/workers/static-assets/ and https://developers.cloudflare.com/workers/static-assets/routing/worker-script/
- Writing data points (non-blocking, no `await` needed): https://developers.cloudflare.com/workers/examples/analytics-engine/
- Limits: 20 blobs, 20 doubles and 1 index per data point; 16 KB of blobs; index at most 96 bytes; 250 data points per Worker invocation; data kept three months: https://developers.cloudflare.com/analytics/analytics-engine/limits/
- SQL API, table columns and `_sample_interval`: https://developers.cloudflare.com/analytics/analytics-engine/sql-api/

## Link previews

`src/og/share.ts` draws the share picture (1200 x 630, about 60 KB) at build time with Satori and resvg, from the page's own fonts and colour tokens; `src/pages/og.png.ts` writes it to `dist/og.png`. `src/layouts/Base.astro` carries the Open Graph and Twitter tags, which need `site.url` in `src/config.ts` for their absolute URLs. Keep what matters inside the central 1000 x 500: some apps crop the edges.
