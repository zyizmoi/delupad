# How a save keeps the lines of a list

Status: built, 24 December 2026, in `crates/delu-doc/src/list_lines.rs`.

Typing in one list item must not change the spacing, indents or markers of the items around it.
Without this rule it does: a save keeps or rewrites a top-level block with everything under it, so one word in
a nested item writes that whole item again with 4 spaces and "-".

## The rule

1. **Words or a tick changed:** the new characters go into that item's own line. The rest of that
   line, and every other line, keeps its bytes. A new character gets a backslash only where Delupad
   would read it as something else without one.
2. **One plain item came, went, or moved a level:** it takes the indent, marker and spacing of the
   nearest item of its kind at its new level. Later numbers count on. No such item: rule 3.
3. **Anything else:** the block is saved as today. Old and new indents never mix in one list.

"Plain" means one line with nothing under it. Moving an item past others, Backspace on an item with
sub-items, and pasting several items fall under rule 3. So does "turn into", but for a bullet made
a to-do or back: that is a change in its own line.

Two blank lines are part of rules 1 and 2, because Markdown needs them. An item left empty under a
paragraph of its parent gets a blank line above it, as the writer gives it one (without it, other
apps read no item there). Right under its parent's first words it gets none, as before this rule:
Undo could not tell that line from the author's. An item left empty loses the blank line between it
and what it holds.

## How

Work on lines, not on a map of the file. For the list that changed, take three texts: the file's
lines, the list as the writer gives it before the edit, and the same after it.

1. Pair the file's non-blank lines with the "before" lines, one to one. A different count, kind of
   marker or quote depth: rule 3.
2. Compare "before" with "after" from both ends. What is left is the edit. If it is not new words,
   a tick or one plain item: rule 3.
3. Write the file's lines with only that edit in them. In the edited line, what "before" and
   "after" have in common stays as the file spells it. Two spaces at a line's end stay.
4. **Accept only if both readings agree.** Delupad reads the whole file as the note. And a strict
   CommonMark reading of the list finds each line's words in the same item, quote or code as it does
   when those same words stand in the writer's markers, indents and spacing, with a blank line where
   CommonMark needs one. If not: rule 3.

The strict reading judges where words are, never what they say. The writer puts a backslash before
all that could be markup, because Delupad shows it as words: `<http://x.y>`, `# ` in an item,
`~x~`. To other apps the file's own `<http://x.y>` is a link. The first build compared the file's
line with the writer's escaped words, so the file as it was looked wrong and the line with new
backslashes looked right: links and headings in an edited line died.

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
- Undo after a save that joined two lists, changed bullets to numbers or emptied the note's first
  item can leave a blank line or a space at a line's end different. The words are the same.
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
- `an_emptied_sub_item_gets_a_blank_line_only_under_a_paragraph`,
  `an_emptied_item_given_its_words_back_is_as_it_was`
- `an_item_moved_past_another_is_written_new`
- `a_list_right_above_other_text_gets_no_new_item`
- `a_two_space_break_stays`
- `a_list_other_apps_misread_is_written_new`
- `a_list_under_other_text_gains_no_backslash`, `a_heading_in_an_item_stays_a_heading`,
  `a_ticked_item_keeps_its_link`, `an_edited_line_keeps_its_own_characters`,
  `new_words_take_only_the_escapes_they_need`, `a_moved_line_keeps_the_escape_the_file_gave_it`
- `undo_after_a_save_gives_the_bytes_back`, `an_item_made_a_to_do_and_back_keeps_its_bullet`
- `a_list_counts_on_beside_a_list_of_only_ones`

In `tests/save_meaning`:

- `no_save_is_wrong_where_the_fresh_writer_is_right`, note kept open and reopened after each save
- `only_the_edited_lines_change_where_the_list_is_kept`
- `named_examples_from_the_reviews`: Backspace then Undo in a quoted list; Tab, reopen, Tab; a
  quote line without its ">"; a to-do whose words start with "# "
- `a_save_adds_no_escape_and_undo_gives_the_bytes_back`: words full of `<url>`, `[x][ref]`, `\*`,
  `~x~` and `# `, in every file and not only those both readers read alike. A save has no more
  backslashes than the file or the save without the rule; Undo gives the old bytes back wherever the
  save without the rule does, and always after typing or a tick that changed one line

## Acceptance

- 100,000 notes, open and reopened, both judges: 0 wrong where today's save is right, 0 words lost,
  0 other lines changed where today's save keeps them. A to-do emptied of its words is left out of
  the first judge: that judge misreads it.
- The 306 common files: typing and ticking change no other line (0 of 2,142 and 0 of 504). Enter
  changes another line in at most 158 of 2,142 (today 1,134).
- At most 530 lines of code outside tests (comments not counted), no new dependency, no change to the
  reader. Keeping an edited line's own characters took about 150 of them.
- A list of 5,000 items saves within 5 ms of today on the same machine.
- A `changes/` note: typing in a list keeps the rest of the list as you wrote it.
