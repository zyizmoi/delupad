# Delupad site

The landing page for Delupad, a writing app whose built-in reader asks questions and never writes. A static site: Astro, built and run with Bun. This folder stands alone and can move to its own repository as it is.

## Run it

```sh
bun install
bun run dev        # http://127.0.0.1:8859
bun run build      # writes dist/
bun run preview    # serves dist/ on http://127.0.0.1:8858
bun run check:copy # fails if a banned word reached the pages
```

`dist/` is plain files. Any static host works, and so does `python3 -m http.server --directory dist`.

## Opening the beta

The beta section is a table: each platform with its icon and status. The rows and the platform sentence live in `src/config.ts`. One more value there adds a download button:

```ts
betaUrl: "",
```

- **Empty (today):** no button. The nav's "Beta" and the hero's "Where it runs" scroll to the table.
- **Set to a URL:** a "Download the beta" button appears under the table.

`url` is the site's public address; set it to get a canonical link and a share picture.

## Where things are

| Path | What it holds |
| --- | --- |
| `src/pages/index.astro` | The page: seven sections, in order |
| `src/components/OsIcon.astro` | The platform marks in the beta table (Apple, Android and Linux from Simple Icons, CC0) |
| `src/layouts/Base.astro` | Head, nav, footer, and the small inline script that gates motion |
| `src/components/Shot.astro` | One app capture as a responsive picture (AVIF and WebP, several widths, a phone version where there is one) |
| `src/styles/tokens.css` | Every colour, face, size, space and easing. Nothing else defines one |
| `src/styles/global.css` | The rest of the CSS |
| `src/scripts/motion.ts` | GSAP and ScrollTrigger. The page is complete without it |
| `src/assets/shots/` | The app captures the page uses |
| `captures/` | The raw 2x captures they were cut from |
| `scripts/prepare-captures.mjs` | Cuts `captures/raw-*.png` into `src/assets/shots/` |
| `DESIGN.md` | The design direction and the slop-test result |
| `COPY.md` | Every line of copy: the candidates and the pick |

## Rules the page keeps

- **Copy.** Short, concrete, plain English. The product is "Delupad". Delu is introduced before it is used as a name. Three words are banned from the copy; `bun run check:copy` knows them.
- **Platforms.** The platform rows and sentence are constants in `src/config.ts`. Change them there only. The sentence is the table's caption for screen readers.
- **Motion is an extra.** With no JavaScript, or with reduced motion, the page is laid out complete and still. Pinned scenes run only in a window at least 60 rem wide and 35 rem tall.
- **Tokens.** Colours are OKLCH custom properties. Type and space use a fluid (Utopia) scale from a 360 px phone to a 1440 px desktop.

## Captures

All captures come from the quick (FAST=1) web build of main 54108318e with its demo library, read from the canvas at 2x (desktop) or 3x (phone). The release web build ships the demo without Delu's sample reads or relations, so it shows no questions and no tensions; the quick build adds only those sample reads, which name no model. Same app code, same notes. To retake them, save new `captures/raw-*.png` files and run `bun run captures`. Things to know:

- Retake captures on a clean origin: `localhost` on a new port, with its storage cleared first (IndexedDB, OPFS, localStorage) and the light colour scheme set before the app loads. An origin keeps a copy of the library, and a browser can carry that copy across ports on `127.0.0.1`, so a new port alone is not enough.
- Nothing in a capture is painted over. All four were retaken on 14 Dec 2026.
- Captures are shown as plain figures: rounded corners and one soft shadow. No window or phone frame is drawn around them.

## Deploy (Cloudflare Workers with static assets)

The site deploys as one Worker that serves `dist/` and counts anonymous clicks. `wrangler.jsonc` holds the whole setup:

- `assets.directory: "./dist"` and `assets.binding: "ASSETS"`: the Astro build, served as static assets.
- `assets.run_worker_first: ["/e"]`: only the click endpoint runs the Worker script first; every page, picture and font is served straight from the assets with no Worker call.
- `analytics_engine_datasets: [{ binding: "CLICKS", dataset: "delupad_clicks" }]`: the dataset is created on the first write.
- `observability.enabled: false`: no request logs, which would hold IP addresses and user agents.

To deploy (the owner's step; nothing has been deployed, and no dataset, route or DNS record has been created):

```sh
cd site
bun install && bun run build
bunx wrangler login          # once, into the owner's Cloudflare account
bunx wrangler deploy
```

Then attach the custom domain `beta.example.com` to the Worker (dashboard: Workers & Pages › delupad-site › Settings › Domains & Routes), or add `"routes": [{ "pattern": "beta.example.com", "custom_domain": true }]` to `wrangler.jsonc` before deploying.

Local check with no account calls: `WRANGLER_SEND_METRICS=false bunx wrangler dev --local --port 8787`, then open http://localhost:8787 (the page only sends clicks on `beta.example.com`, `localhost:8787` and `127.0.0.1:8787`; see `clicks.hosts` in `src/config.ts`). The handler's tests: `bun test worker`.

## Click counts

What is collected, per click on one of the elements below: the event name, a label from a fixed list, the page section, the viewport class (`m` phone or `d` desktop, at 40em), and the host of the site that sent the visitor (only on the first click of a visit, only when it is another site). Nothing else: no cookies, no client or session ids, no IP address, no user agent, no full URLs, no free text, no third-party script.

How it works:

- `src/scripts/clicks.ts` (under 1 KB, loaded with the page's deferred module) listens for clicks on elements with `data-ev`. It does nothing unless the page runs on one of `clicks.hosts`, and nothing when the browser sends Do Not Track or Global Privacy Control. In-page clicks are batched (up to 10, sent after 2 s or when the page is hidden); a link that leaves the page sends at once. It uses `navigator.sendBeacon`, so it never blocks navigation, and a missing `/e` (a plain static preview) costs nothing: no request is made there.
- `worker/clicks.ts` accepts `POST /e` from the same origin only, honours `Sec-GPC` and `DNT` again, refuses bodies over 2 KB or with more than 10 events, keeps only events, labels and sections from fixed lists, and writes one data point per click: `index1` and `blob1` the event, `blob2` the label, `blob3` the section, `blob4` the viewport, `blob5` the referrer host, `double1` = 1.

| Event | Element | Label |
| --- | --- | --- |
| `skip_link` | "Skip to the page" (keyboard users) | |
| `nav_home` | Header logo | |
| `nav_beta` | Header "Beta" button | |
| `hero_where_it_runs` | Hero "Where it runs" | |
| `hero_meet_delu` | Hero "Meet Delu ↓" | |
| `graph_mode` | Phone Graph switch | `all` or `tensions` (the mode chosen) |
| `underline_to_card` | An underline in the Meet Delu draft (jumps to its question) | `assume`, `counter`, `contra`, `steel` or `fallacy` |
| `zed_link` | "Zed" in the Speed footnote (zed.dev) | |
| `beta_download` | "Download the beta" (shown once `site.betaUrl` is set) | |
| `foot_home` | Footer logo | |
| `foot_top` | Footer "Back to top" | |
| `credit_link` | Footer "Delupad contributors" (example.com) | |

The page says so in its footer: "This site counts anonymous clicks. The app sends nothing."

### Querying

Use the Analytics Engine SQL API with an API token that has *Account Analytics: Read*. Analytics Engine may sample at high volume, so count with `SUM(_sample_interval)`, not `COUNT()`.

```sh
curl "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID/analytics_engine/sql" \
  --header "Authorization: Bearer $CLOUDFLARE_API_TOKEN" \
  --data "SELECT blob1 AS event, SUM(_sample_interval) AS clicks FROM delupad_clicks WHERE timestamp > NOW() - INTERVAL '7' DAY GROUP BY event ORDER BY clicks DESC"
```

Per CTA, phone against desktop (the header Beta button and the two hero buttons):

```sql
SELECT blob1 AS event, blob4 AS viewport, SUM(_sample_interval) AS clicks
FROM delupad_clicks
WHERE blob1 IN ('nav_beta', 'hero_where_it_runs', 'hero_meet_delu') AND timestamp > NOW() - INTERVAL '30' DAY
GROUP BY event, viewport ORDER BY event, viewport
```

Which Graph mode people pick on phones:

```sql
SELECT blob2 AS mode, SUM(_sample_interval) AS taps
FROM delupad_clicks
WHERE blob1 = 'graph_mode' AND timestamp > NOW() - INTERVAL '30' DAY
GROUP BY mode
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

- Static assets with a Worker script, `binding` and `run_worker_first` route patterns: https://developers.cloudflare.com/workers/static-assets/ and https://developers.cloudflare.com/workers/static-assets/routing/worker-script/
- Wrangler configuration (`assets`, `analytics_engine_datasets`): https://developers.cloudflare.com/workers/wrangler/configuration/
- Writing data points (non-blocking, no `await` needed): https://developers.cloudflare.com/workers/examples/analytics-engine/
- Limits: 20 blobs, 20 doubles and 1 index per data point; 16 KB of blobs; index at most 96 bytes; 250 data points per Worker invocation; data kept three months: https://developers.cloudflare.com/analytics/analytics-engine/limits/
- SQL API, table columns and `_sample_interval`: https://developers.cloudflare.com/analytics/analytics-engine/sql-api/
