# Key grids: a mutation run (18 Dec 2026)

The key grids (`apps/delu-pad/src/app/render_tests/keys_rule.rs`, `keys_table.rs`, `keys_frames.rs`) press every
point of a lattice, every key and every world event in every place, and say that the keys only move where the
design allows. They are the longest tests in the suite. Proposal 2 of the test audit asked to cut the cells that
catch nothing the others do not, and only after a mutation run showed which. This is that run and what it allows.

## How

`cargo mutants -p delu-pad --in-place --baseline skip --file <file> -F '<functions>' -- --bin delu-pad -- card_keys::table::`
([cargo-mutants](https://mutants.rs/)), with the grids as the only tests. Each mutant is one build (15-60 s
incremental) and one run of the 261 grid tests (about 4 minutes). A grid used to stop at the first failing cell;
`Failures` in `keys_rule.rs` now keeps going and names every cell that fails, which is what a mutation run has to
read (the cell list of a caught mutant is in its log under `mutants.out/log`).

## Results

62 mutants recorded: 10 caught, 50 missed, 2 unviable. Six more of the planned 35 in `menu.rs` were lost when a shell
timeout killed the first run (cargo-mutants was killed; the tree was clean afterwards).

Caught:

- `design/focus.rs:220 typing_in -> bool with true`
- `design/focus.rs:220 typing_in -> bool with false`
- `design/focus.rs:222 || with && in typing_in`
- `design/focus.rs:222 || with && in typing_in`
- `design/focus.rs:246 delete ! in HoldsFocus::holds_blank`
- `design/focus.rs:246 && with || in HoldsFocus::holds_blank`
- `design/focus.rs:273 || with && in root`
- `design/focus.rs:272 != with == in root`
- `design/menu.rs:614 delete ! in open_keys`
- `design/menu.rs:893 delete match arm "escape" in menu_key`

`typing_in` (4 mutants) fails 313 to 395 cells, 313 of them menu cells that start from a field. `holds_blank` (2) fails the presses
beside a field by touch (49 to 234 cells). `root` in `design/focus.rs` (2, the Tab filter) fails every key (about 850
cells), so it tells no cell from another. `menu_key`'s Escape arm fails 156 menu cells; `open_keys`' first
`!` fails the setup of the Reply place.

Missed by the grids (they are checked by other tests, or by none):

- `design/focus.rs:199 replace on_button -> bool with true`
- `design/focus.rs:199 replace on_button -> bool with false`
- `design/focus.rs:205 replace in_field -> bool with true`
- `design/focus.rs:205 replace in_field -> bool with false`
- `design/focus.rs:265 replace && with || in root`
- `design/focus.rs:275 replace || with && in root`
- `design/focus.rs:274 replace || with && in root`
- `design/focus.rs:281 delete ! in root`
- `design/focus.rs:289 replace eat_key_up with ()`
- `held_keys.rs:28 replace == with != in held`
- `design/menu.rs:550 replace dismisses -> bool with true`
- `design/menu.rs:647 replace || with && in open_keys`
- `design/menu.rs:647 replace || with && in open_keys`
- `design/menu.rs:650 replace && with || in open_keys`
- `design/menu.rs:650 delete ! in open_keys`
- `design/menu.rs:663 replace focus_first_later with ()`
- `design/menu.rs:665 delete ! in focus_first_later`
- `design/menu.rs:672 delete ! in focus_first_later`
- `design/menu.rs:832 replace == with != in menu_key`
- `design/menu.rs:835 replace && with || in menu_key`
- `design/menu.rs:835 delete ! in menu_key`
- `design/menu.rs:856 delete match arm "down" in menu_key`
- `design/menu.rs:860 delete match arm "up" in menu_key`
- `design/menu.rs:864 delete match arm "home" | "pageup" in menu_key`
- `design/menu.rs:868 delete match arm "end" | "pagedown" in menu_key`
- `design/menu.rs:874 delete match arm "right" | "enter" | "space" in menu_key`
- `design/menu.rs:889 replace match guard sub with true in menu_key`
- `design/menu.rs:889 replace match guard sub with false in menu_key`
- `design/menu.rs:862 delete - in menu_key`
- `design/menu.rs:875 replace && with || in menu_key`
- `design/menu.rs:899 replace && with || in menu_key`
- `design/menu.rs:899 replace == with != in menu_key`
- `design/menu.rs:899 delete ! in menu_key`
- `design/menu.rs:905 replace > with == in menu_key`
- `design/menu.rs:905 replace > with < in menu_key`
- `design/menu.rs:905 replace > with >= in menu_key`
- `app.rs:627:5: replace press_in_title -> bool with true`
- `app.rs:627:5: replace press_in_title -> bool with false`
- `app.rs:629:36: replace && with || in press_in_title`
- `app.rs:629:61: replace == with != in press_in_title`
- `app.rs:635:5: replace press_note -> Option<gpui::EntityId> with None`
- `app.rs:635:5: replace press_note -> Option<gpui::EntityId> with Some(Default::default())`
- `app.rs:656:5: replace press_opens_note with ()`
- `app.rs:690:5: replace press_took with ()`
- `app.rs:730:5: replace press_decision -> Option<crate::held_keys::Held> with None`
- `app.rs:840:5: replace press_begin with ()`
- `app.rs:848:25: replace != with == in press_begin`
- `app.rs:853:5: replace press_release with ()`
- `app.rs:861:29: replace != with == in press_release`
- `app.rs:2255:9: replace Workspace::focus_empty_default with ()`

Unviable (do not compile): `HoldsFocus::holds` and `holds_blank` replaced by `Default::default()`.

## What it allows

A cell is redundant if every mutant that fails it also fails another cell kept. With 10 caught mutants and at least
49 failing cells for each, almost any cell is redundant by that test alone, so it cannot rank them. What the rule
can still say is where two cells are twins: caught by exactly the same mutants in every place and every row.

- Press columns: x = 130 is a twin of 8, and 1250 of 1130 (0 differing rows in 119). Dropped. 420/700, 300/1000
  and 1000/1130 differ in 3 to 6 rows and stay; 300/420, 700/1000 and the rest differ in 20 to 90.
- Press rows: no twins (the closest, 60/200 and 400/560, differ in 5 and 7 rows).
- Keys, menus, close ways: the caught mutants are either too broad (Tab filter) or fail all cells of a family
  alike, so nothing separates one key or one close way from another. Nothing cut.

The grids catch 10 of the 60 mutants that compile in the code that routes the keys. The 14 missed mutants in the press tracking of
`app.rs` (`press_*`) and the 27 in `menu.rs`, `held_keys.rs` and `delu_mobile` say the grids check where the keys end up, not how a
press or a menu key is decided; those functions need their own tests, which is a better use of time than more
cells. A next run to cut more cells needs mutants that differ by region (the sidebar rows, the card column, the
margin), for example in the functions that build each of them.
