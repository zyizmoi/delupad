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

One value decides what every beta button does. It is in `src/config.ts`:

```ts
betaUrl: "",
```

- **Empty (today):** the buttons say "Read the beta notes" and go to `/beta/`, a short page that says where the beta runs, who can get it and what happens to your files.
- **Set to a URL:** the buttons say "Download the beta" and go there. The beta notes stay linked beside them.

`inviteEmail` in the same file adds an "Ask for an invite" link to the beta notes. `url` is the site's public address; set it to get a canonical link and a share picture.

## Where things are

| Path | What it holds |
| --- | --- |
| `src/pages/index.astro` | The page: eight sections, in order |
| `src/pages/beta.astro` | The beta notes |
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
- **Platforms.** The platform sentence is one constant in `src/config.ts`. Change it there only.
- **Motion is an extra.** With no JavaScript, or with reduced motion, the page is laid out complete and still. Pinned scenes run only in a window at least 60 rem wide and 35 rem tall.
- **Tokens.** Colours are OKLCH custom properties. Type and space use a fluid (Utopia) scale from a 360 px phone to a 1440 px desktop.

## Captures

All captures come from a release web build of the app with its demo library, read from the canvas at 2x. To retake them, save new `captures/raw-*.png` files and run `bun run captures`. Two things to know:

- `hero` covers a small label in the capture that named the test model; the script paints that patch with the surrounding colour.
- Captures are shown as plain figures: rounded corners and one soft shadow. No window or phone frame is drawn around them.
