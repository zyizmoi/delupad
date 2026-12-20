# Icons

How Delupad's interface icons are drawn and where they come from. The licence summary is in [THIRD_PARTY.md](../../THIRD_PARTY.md), and an SVG that is not an obvious Lucide copy opens with a comment naming its source. `cargo xtask guard no-nucleo` fails when a shipped asset names, or matches the geometry of, the retired commercial icon set Delupad does not hold a licence for, or uses that set's 18 or 16 px grid outside a short allowlist of size-fitted drawings.

## Drawing rules: Lucide pinned, at 0.83 scale

Interface icons are Lucide (ISC), pinned at `lucide-static` 0.544.0 and vendored file by file (`LICENSE-lucide` sits beside each folder). Re-probe the pin before copying: current Lucide main has renamed or removed some icons (`bold`, `trash-2`, `circle-help`). Each icon is drawn at 0.83 geometry scale:

- A 24 × 24 `viewBox`, `fill="none"`, `stroke="currentColor"`, `stroke-width="2"`, `stroke-linecap="round"`, `stroke-linejoin="round"`, with the Lucide drawing wrapped in `<g transform="translate(12 12) scale(0.83) translate(-12 -12)">`. Lucide fills about 83% of its box. At 0.83 the span is about 69% while the stroke stays 2/24.
- Coordinates stay on Lucide's paths, with no hand-tuning of vendored geometry. Filled states Lucide does not ship (`pin-filled`, `tree-triangle`, `pause-filled`) are project-drawn fills on the same Lucide geometry (fill and stroke `currentColor`, MIT). The pin is tilted 45° everywhere.
- Project-drawn icons that sit beside them (the shell, the block handle, the slash and convert menus, graph and palette faces) are redrawn to the same 24 box under the same 0.83 scale, so the effective stroke matches Lucide exactly (1.66). A redrawn file's opening comment says so, and each project-drawn file opens with a comment beginning "Delupad project artwork".
- Size-fitted editor drawings keep their fitted grids (12, 14, 16 or 48: code folds, the editor eye, equation-error, todo-check, reminders, triangles, file-type glyphs). They are drawn for one in-place size and are not interface glyphs. The guard allowlists them.
- Check a new icon at 12 px (block handle), 16 px (menus, toolbar) and 20 px (touch), in light and dark.

The icons live in `apps/delu-pad/assets/icons/` (interface) and `apps/delu-pad/assets/editor-icons/` (block types, editor controls, file-type glyphs). The sidebar library tile is `assets/branding/delu-pad-symbol-small.svg`, the Delupad logo symbol, which is not an interface icon. All logo files are listed in `design/logo/INVENTORY.md`.

## The Delu mark

`delu-mark` is the logo kit's one-colour small symbol (`design/logo/svg/delu-pad-symbol-small-black.svg`: the dreaming pad with shut eyes, a round mouth and the turned corner), filled with `currentColor` and given 8 units of air so it sits with the 16 px set. It stands for Delu as an agent in the settings nav, the reader status, the palette, margin card headers, the graph panels and the touch layouts, tinted with the ink of the text beside it.

`delu-mark-error` is the same mark with the kit's worried mouth (`...-worried-black.svg`). `scripts/brand-assets.sh` cuts both from the kit, so do not edit them by hand. Code never names either file: `delu_face::mark(troubled)` picks one, and `troubled` is true while the line beside the mark says that something Delu tried went wrong (`delu_reader::state::State::troubled`). The mark is ink like the others, never red. The live coloured face is used only for the sidebar's library tile and the phone's library header, which are the app's logo.
