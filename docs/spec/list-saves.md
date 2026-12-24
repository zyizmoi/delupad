# How a save keeps the lines of a list

Status: design, 24 December 2026. Nothing here is built. A trial was measured; its numbers are below.

Typing in one list item must not change the spacing, indents or markers of the items around it.
Today it does: a save keeps or rewrites a top-level block with everything under it, so one word in
a nested item writes that whole item again with 4 spaces and "-".

## The rule

1. **Words or a tick changed:** the new words go into that item's own line. Every other line keeps
   its bytes.
2. **One plain item came, went, or moved a level:** it takes the indent, marker and spacing of the
   nearest item of its kind at its new level. Later numbers count on. No such item: rule 3.
3. **Anything else:** the block is saved as today. Old and new indents never mix in one list.

"Plain" means one line with nothing under it. Moving an item past others, Backspace on an item with
sub-items, "turn into" and pasting several items fall under rule 3.

Two blank lines are part of rules 1 and 2, because Markdown needs them. An item left empty right
under its parent's words gets a blank line above it (without one, other apps read a heading). An
item left empty loses the blank line between it and what it holds.

## How

Work on lines, not on a map of the file. For the list that changed, take three texts: the file's
lines, the list as the writer gives it before the edit, and the same after it.

1. Pair the file's non-blank lines with the "before" lines, one to one. A different count, kind of
   marker or quote depth: rule 3.
2. Compare "before" with "after" from both ends. What is left is the edit. If it is not new words,
   a tick or one plain item: rule 3.
3. Write the file's lines with only that edit in them. Two spaces at a line's end stay.
4. **Accept only if both readings agree.** Delupad reads the whole file as the note. And a strict
   CommonMark reading of the list has the same items, quotes, headings, code and words as the list
   written fresh, with a blank line where CommonMark needs one. If not: rule 3.

Step 4 is what makes the rule safe. Without the strict reading, 45 test notes in 100,000 are saved
wrong while open and 147 after a reopen; with it, none. It uses `pulldown-cmark`, which `delu-doc`
already has. Rule 3 is the code of today, unchanged, so the rule cannot make that path worse.

The code is one new module, `list_lines.rs`, called once in `write_file_with_layout` before the
present forms are tried. The reader (`paste.rs`) does not change. Parse the file once and hand the
result to both paths; the trial parsed it twice.

Other editors that keep a file's text do the same two things: reuse the source of what did not
change ([GitLab's rich text editor](https://gitlab.com/gitlab-org/gitlab/-/issues/338338)) and give
new values a default form ([toml_edit](https://docs.rs/toml_edit/latest/toml_edit/)). Keeping only
each item's bullet, as [Lexical](https://lexical.dev/docs/packages/lexical-mdast) does, is by its
own words "not exact".

## What it does not do

- Rule 3 edits still restyle the list, and it stays restyled.
- In a numbered list, Enter on an item with sub-items can still restyle, when the new item has no
  neighbour of its kind or the file's numbers do not count up.
- A list other apps already misread is often still rewritten, as today.
- Faults of today's writer stay: a numbered list from 2 or an empty item right under words, items
  under a number of three digits or more, and a list whose first item was set in under a paragraph.

## What goes from the earlier branch

It kept lines item by item after any edit, and trusted Delupad's own reader. Do not merge it.

- **Drop:** the item-by-item splice and its extra forms in `markdown.rs`, `md_places.rs`, the
  nested line map in `paste.rs`, and the conditions that guard them.
- **Keep, after this rule, one change each:** the fix for the panic on a `~~~` fence turned into a
  quote; a numbered item made a to-do keeps no number; the blank lines and wide indents other apps
  need in a list written fresh.
- **Keep with this rule:** its two judges as tests (`tests/save_meaning`).

The fresh writer's fixes matter most of these, but are not ready: tried with this rule, they cut
the saves other apps misread from about 8,300 to 1,000, and made 9 notes in 100,000 wrong that are
right today.

## Tests

In `list_lines.rs`:

- `typing_in_an_item_keeps_every_other_byte`: 2, 3 and 4 spaces and tabs; "-", "*", "+", "1.",
  "1)"; to-dos; tight and loose; in quotes and callouts; CRLF; no final newline
- `a_tick_changes_only_its_box`
- `enter_takes_the_shape_of_the_item_beside_it`
- `a_new_item_counts_the_numbers_on`, `a_list_of_only_ones_stays_so`
- `nine_to_ten_with_a_quote_inside_is_written_new`
- `an_emptied_item_keeps_what_it_holds`
- `an_empty_first_sub_item_is_no_heading`
- `an_item_moved_past_another_is_written_new`
- `a_list_right_above_other_text_gets_no_new_item`
- `a_two_space_break_stays`
- `a_list_other_apps_misread_is_written_new`

In `tests/save_meaning`:

- `no_save_is_wrong_where_the_fresh_writer_is_right`, note kept open and reopened after each save
- `only_the_edited_lines_change_where_the_list_is_kept`
- `named_examples_from_the_reviews`: Backspace then Undo in a quoted list; Tab, reopen, Tab; a
  quote line without its ">"; a to-do whose words start with "# "

## Acceptance

- 100,000 notes, open and reopened, both judges: 0 wrong where today's save is right, 0 words lost,
  0 other lines changed where today's save keeps them. A to-do emptied of its words is left out of
  the first judge: that judge misreads it.
- The 306 common files: typing and ticking change no other line (0 of 2,142 and 0 of 504). Enter
  changes another line in at most 158 of 2,142 (today 1,134).
- At most 450 lines of code outside tests, no new dependency, no change to the reader.
- A list of 5,000 items saves within 5 ms of today on the same machine.
- A `changes/` note: typing in a list keeps the rest of the list as you wrote it.
