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
