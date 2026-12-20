# Key grids: mutation runs (18 and 20 Dec 2026)

The key grids (`apps/delu-pad/src/app/render_tests/keys_rule.rs`, `keys_table.rs`, `keys_frames.rs`) pressed every
point of a lattice, every key and every world event in every place, and said that the keys only move where the
design allows. They were the longest tests in the suite: 107 tests and 1233 test-seconds for the rule grid alone.
Proposals 2 and 10 of the test audit asked to cut the cells that catch nothing the others do not, and only after a
mutation run showed which. This is that run and what it allowed.

## How

```sh
MUTANTS_IN_PLACE=1 MUTANTS_TIMEOUT=2400 MUTANTS_THREADS=8 MUTANTS_OUT=target/mutants-pass2 \
  MUTANTS_RE='<the mutants, as cargo mutants --list names them>' scripts/queue.sh zsh scripts/mutants.sh module key-grid
```

`scripts/mutants.sh module key-grid` is [cargo-mutants](https://mutants.rs/) over `design/focus.rs`, `design/menu.rs`,
`held_keys.rs`, `tree_keys.rs` and `shortcuts.rs`, with only the rule grid as the tests
(`card_keys::table::rule::`). It runs in place (one build per mutant, 1 to 3 minutes when the machine is idle;
a copy of the tree builds cold) and one mutant at a time, so the tree must not be edited while it runs. The whole
run goes through the queue as one heavy task, and `MUTANTS_RE` keeps the mutants one pass tests (the file has
about 1600 of them; `--re` matches the name with its path, and a file with struct literals such as `app.rs` brings
its "delete field" mutants whatever the regex says, so `app.rs` is not in the file list).
`Failures` in `keys_rule.rs` keeps going after a failed cell and names every one that failed; the log of each mutant
(`mutants.out/log/`) is read for the cells. A place that cannot be entered fails its whole test with no cell
list: that counts as every cell of the place.

## The run of 20 Dec: 52 mutants

67 were chosen (the functions where the keys are decided: `typing`, `typing_in`, `holds_blank`, `root`,
`layer_open`, `Scope::sync`, `borrow`, `give_back`, `holder`, `took`, `restore`, `trap`, `menu_has_focus`,
`dismisses`, `open_keys`, `menu_key`'s Escape arm, `held`, `tree_key`, `is_global`). The machine was loaded (load
average 30 to 240 for much of the run), so 52 ran in three passes: **24 caught, 21 missed, 7 do not
compile**. 15 did not run (the other 7 of `layer_open`, 6 of `Scope::sync`, 2 of `dismisses`: the neighbours of
each in the missed list below were missed).

Caught by the full rule grid, with the cells that fail for each (a place's setup counts as every cell of it):

- `design/focus.rs:215 replace typing -> bool with false`: 86 cells
- `design/focus.rs:220 replace typing_in -> bool with false`: 225 cells and the setup of 17 places (and the two single tests)
- `design/focus.rs:220 replace typing_in -> bool with true`: 296 cells and the setup of 5 places (and the two single tests)
- `design/focus.rs:222 replace || with && in typing_in`: 225 cells and the setup of 17 places (and the two single tests)
- `design/focus.rs:222 replace || with && in typing_in`: 225 cells and the setup of 17 places (and the two single tests)
- `design/focus.rs:246 delete ! in HoldsFocus::holds_blank`: 162 cells (and the two single tests)
- `design/focus.rs:246 replace && with || in HoldsFocus::holds_blank`: 42 cells
- `design/focus.rs:272 replace != with == in root`: 720 cells and the setup of 2 places
- `design/focus.rs:273 replace || with && in root`: 711 cells and the setup of 2 places
- `design/focus.rs:515 replace borrow -> Option<FocusHandle> with None`: 209 cells
- `design/focus.rs:520 replace != with == in borrow`: 203 cells
- `design/focus.rs:537 replace give_back with ()`: 58 cells
- `design/focus.rs:539 replace != with == in give_back`: 2 cells
- `design/focus.rs:552 replace holder -> Option<FocusHandle> with None`: 207 cells and the setup of 1 places
- `design/focus.rs:567 replace took with ()`: 97 cells
- `design/focus.rs:573 replace || with && in took`: 2 cells
- `design/focus.rs:584 replace restore -> bool with false`: 22 cells
- `design/focus.rs:584 replace restore -> bool with true`: 49 cells
- `design/focus.rs:587 delete ! in restore`: 22 cells
- `design/focus.rs:606 replace != with == in trap`: 23 cells
- `design/focus.rs:607 replace || with && in trap`: 23 cells
- `design/menu.rs:661 replace menu_has_focus -> bool with false`: 215 cells
- `design/menu.rs:661 replace menu_has_focus -> bool with true`: 215 cells
- `design/menu.rs:896 delete match arm "escape" in menu_key`: 98 cells

Most of what the grid catches is caught by entering a place, not by pressing in it: `typing_in` (4 mutants) and
the Tab filter `root` (2) fail at the setup of 17 and 2 places, `holds_blank`'s second mutant fails only the
presses on blank space beside the shortcuts filter (and one palette cell), the menus' borrow of the keys (`borrow`, `give_back`, `took`,
`restore`, `menu_has_focus`, the Escape arm; 9 mutants) fails 2 to 215 menu cells, and the dialog trap (`trap`, 2)
fails `⌘K` in every place and the palette's own cells.

## What was cut

A smallest set of cells that fails the same 24 (greedy set cover over the table above, kept to the place and the
action that name what the mutant breaks): every place entered and probed (17 cells, one real window each), a press at
(300, 560) beside a caption's field and beside the shortcuts filter (2), and the document's menu and the block's "+"
menu over a caption shut with Esc (2). Everything else is gone: 63 presses, 33 keys, 9 world events and 11 menus
by 17 places become 21 cells, the two single tests (`a_tap_on_empty_space_…`, `a_touch_on_a_button_…`) stay, and the
code only the cut cells used (`Act`'s other kinds, `Part`, the `Shuts` ways, the pickers' and the keyboard's menu
paths) is deleted with them. `kept()` in `keys_rule.rs` is the list.

| | Before | After |
| --- | --- | --- |
| Tests of the rule grid | 107 | 19 |
| Sum of their test times | 1233 s | 21 s |
| Wall time of the rule grid (nextest, six threads, one run each) | 329 s | 6.8 s |
| Mutants of the 52 it fails | 24 | 24 (a second mutation run, same mutants, 4461 s) |
| Full `cargo nextest run -p delu-pad` | 2994 tests, 404 s | 2906 tests, 273 s |
| Tests over 5 s | 101 | 39 |

The machine was shared with other builds in all four runs (load 6 to 240), so the wall times carry that noise; the
sum of the test times is the steadier figure.

## What the grid misses

Found by the run, not tested for here (a finding is a missing test, or a mutant no test can tell from the
original): the rule grid does not fail

- `held_keys.rs:26:5: replace held -> Option<Held> with None`
- `held_keys.rs:28:33: replace == with != in held`
- `tree_keys.rs:119:9: replace Workspace::tree_key -> bool with true`
- `tree_keys.rs:119:9: replace Workspace::tree_key -> bool with false`
- `tree_keys.rs:119:12: delete ! in Workspace::tree_key`
- `shortcuts.rs:31:5: replace is_global -> bool with true`
- `shortcuts.rs:31:5: replace is_global -> bool with false`
- `shortcuts.rs:31:20: replace || with && in is_global`
- `shortcuts.rs:31:8: replace == with != in is_global`
- `shortcuts.rs:31:26: replace == with != in is_global`
- `design/focus.rs:215 replace typing -> bool with true`
- `design/focus.rs:438 replace layer_open -> bool with true`
- `design/focus.rs:438 replace layer_open -> bool with false`
- `design/focus.rs:475 replace Scope::sync with ()`
- `design/menu.rs:614 delete ! in open_keys`
- `design/focus.rs:572 replace && with || in took`
- `design/focus.rs:573 delete ! in took`
- `design/focus.rs:588 replace && with || in restore`
- `design/focus.rs:609 replace || with && in trap`
- `design/focus.rs:608 replace || with && in trap`
- `design/focus.rs:615 delete ! in trap`

and these do not compile: `held_keys.rs:26:5: replace held -> Option<Held> with Some(Default::default())`, `design/focus.rs:515 replace borrow -> Option<FocusHandle> with Some(Default::default())`, `design/focus.rs:552 replace holder -> Option<FocusHandle> with Some(Default::default())`, `design/focus.rs:604 replace trap -> E with Default::default()`, `design/focus.rs:543 replace && with || in give_back`, `design/focus.rs:542 replace && with || in give_back`, `design/focus.rs:557 replace && with || in holder`.

`menu.rs` `delete ! in open_keys` (line 614) was caught on 18 Dec by the whole `card_keys::table::` family (it fails
the Reply place's setup) and is missed by the rule grid alone: `keys_frames.rs` or `field_kept.rs` catches it.

Carried over from the 18 Dec run, which used `card_keys::table::` (the rule grid, the frames, the table and the kept-open
cells) as its tests and found 50 missed; they were not run again (the grid has only shrunk since):

- `app.rs:627 replace press_in_title -> bool with true / false, 629 && with ||, 629 == with !=`
- `app.rs:635 replace press_note -> Option<EntityId> with None / Some(Default::default())`
- `app.rs:656 replace press_opens_note with ()`
- `app.rs:690 replace press_took with ()`
- `app.rs:730 replace press_decision -> Option<Held> with None`
- `app.rs:840 replace press_begin with (), 848 != with ==`
- `app.rs:853 replace press_release with (), 861 != with ==`
- `app.rs:2255 replace Workspace::focus_empty_default with ()`
- `design/focus.rs:199 on_button -> bool with true / false; 205 in_field -> bool with true / false`
- `design/focus.rs:265 && with || in root; 274 and 275 || with && in root; 281 delete ! in root; 289 eat_key_up with ()`
- `design/menu.rs:550 dismisses -> bool with true; 647 and 650 in open_keys; 663-672 focus_first_later; 832-905 menu_key (Up, Down, Home, End, Right arms, sub guard and the rest)`

The 14 `press_*` mutants of `app.rs` and the 27 in `menu.rs`, `held_keys.rs` and `delu_mobile` say the grids check where the
keys end up, not how a press or a menu key is decided; those functions need their own tests, which is a better use
of time than more cells.

## What the cut does not prove

The kept set fails exactly the mutants the whole grid failed, and nothing more is known: 24 mutants of 52 in six
functions are the evidence. A regression in the code of a cut cell that none of these mutants resembles (a key that
moves the keys only in the sidebar, a press in the card column, a menu over a rename) is no longer caught by this
grid. If a regression of that kind turns up, write the mutant first (the function that broke, run as above), see
which cell fails it, and add that cell to `kept()`; the grid grows by evidence the way it was cut.
