# Dropping words in a very long note

Status: design, 26 December 2026. Not built.

Words dropped in another paragraph, or the caret leaving a paragraph you edited, stop the app for more
than a frame (8.3 ms at 120 Hz) in a note of 3,000 paragraphs. Comments make it much worse.

**Verdict: worth building.** Slices 1 to 3 remove wasted work and change no file and no result.
Slice 4 moves the rest out of the drop's frame.

## Where the time goes

When the caret changes paragraph, `reader_caret_moved` (`delu_reader/glue.rs:2063`) brings the reader's copy of
the note (the "mirror") up to date before the frame is drawn. The same work runs after every 350 ms
pause in typing. The mirror is in memory: the note is not written to disk here, and comments are
appended to their log, not saved whole. The time goes into working things out again for the whole note.

Measured on an M-series Mac in use (load 8 to 23), optimised build, median of 9 far drops, steps timed
one by one outside the app. "Short" is 3,000 paragraphs of 25 characters (75 KB), "long" 3,000 of
about 540 (1.6 MB, some 270,000 words). "After" is a trial of slices 1 and 2, since taken out.

| Step, ms | Short, before | Short, after | Long, before | Long, after |
|---|---|---|---|---|
| Match paragraphs to the ones known before | 13 to 19 | 2.2 | 10 to 22 | 3.7 |
| Write the note out as Markdown | 1.3 to 1.8 | same | 3 to 6 | same |
| Index the mirror (tags, links, title, words) | 1.2 to 1.7 | same | 5 to 10 | same |
| Read the mirror twice more to find the paragraph left | 1.1 to 1.7 | same | 2 to 4 | same |
| **Total, no comments** | **16 to 24** | **about 6** | **20 to 42** | **about 18** |
| Place 10 comments again, index included | 11 to 16 | 2.5 | 378 | 13 |
| Place 100 comments again, index included | 84 to 88 | 3.4 | 2,955 | 15 |

Three causes, all more work than the change needs:

1. **Every paragraph is compared with every other.** For each paragraph the matcher looks through all
   old ones for the same text (`pick`, `delu-reader/src/blocks.rs:494`, called from `:640`): 9 million looks
   at 3,000. This is most of the cost in a note without comments.
2. **Each comment rebuilds the whole note.** `reanchor_all` (`delu-annot/src/anchor.rs:654`) compares the
   texts once, but then `rebuild_found`, `stored_old_start` and `structural_rewrap` (`:537`, `:424`, `:347`)
   each split the whole note again, for every comment, moved or not.
3. **A word drop saves every comment one at a time.** `reader_sync_edit` (`glue.rs:2283`) adds all of the
   note's comments to the list the drop moves, and each goes through `reattach_annotation`
   (`delu-core/src/annotations.rs:549`): the log read and folded twice, two events appended, the file
   read back. In memory alone: about 4 ms for 10 comments and 365 ms for 100 (short note). The disk
   comes on top and was not measured.

## The design

**1. Look paragraphs up by their text.** Replace the "same text" pass with a map from text to the old
paragraphs that have it. Among equals take the nearest unclaimed one, the earlier on a tie, as
`pick` does today. The "similar text" pass stays: it only sees the few paragraphs left over.

**2. Shift a comment that nothing touched.** The comparison of old and new text already gives the
unchanged stretches. A comment moves by its stretch's shift, with no search, when all of this holds:

- its quote stands at its stored place in the old text, and is not only spaces;
- its whole paragraph and 33 characters on each side lie in one unchanged stretch;
- its paragraph hash, if it has one, matches.

Its context and hash are taken fresh from that paragraph. Every other comment takes today's path,
unchanged. The trial gave the same result as today's code for all of 160,000 random comments, 92,551
of them by the short way. A note's start and end in common are not enough: a drop changes two places
far apart, and most comments lie between them.

**3. A drop moves only the comments it touched.** Delete the loop that adds the others, and
`moved_context`. The drop's own map already lists the comments in its paragraphs; slice 2 places the
rest exactly, a repeated quote included.

**4. The drop does not wait for the mirror.** When the caret leaves a paragraph and an edit is waiting,
remember the text of the paragraph left and return. The timer that is already running (350 ms after
the edit) then does today's steps in today's order: find the paragraph in the old mirror, sync, leave
it, evaluate. Three rules keep it safe:

- Whatever needs the mirror sooner still gets it at once. There are two ways in: `reader_sync_due`
  (Undo of a deletion, the window losing focus) and `reader_sync_now` (Check me, a new comment). Both
  must also finish the paragraph that waits; today the second only syncs.
- While a paragraph waits, new typing does not restart the timer, so writing without a pause cannot
  put the sync off for long.
- **A drop that touched a comment syncs at once, as today.** Its map is only right for the text as
  dropped, and a letter or an Undo must not come between.

An automatic read of the paragraph left can start up to 350 ms later. Opening another note inside that
time drops the waiting sync, as it does today after a letter (`reader_open`, `glue.rs`): the comments
catch up when the note is opened again, but the paragraph left is not read by itself.

## What this does not fix

- The pause itself. After slices 1 to 3 it still costs about 6 ms (short) or 18 ms (long) while nothing
  moves, where today it is up to 42 ms or, with comments, seconds.
- Finding comments on the page after a sync: 100 comments cost 16 ms (short) or 36 ms (long), and
  each comment whose words are gone 8 or 30 ms (`locate_multi`, `delu_reader/anchor.rs:56`). So a drop
  that touched a comment, in a note with many, stays over a frame.
- The drop's own frame. Dropping whole paragraphs, which does not sync, was 6 to 13 ms at 3,000 in an
  earlier run. If slice 4 ends above 8.3 ms, the rest is there and needs its own look.
- The log's growth. Every comment that shifts adds a line of about 350 bytes per sync, so 100 comments
  below the caret add up to 32 KB at each pause, and the log is never shortened. Writing fewer of
  these lines changes what other devices and older builds read. That is a separate decision.

Not chosen: a mirror that updates only the changed blocks. It needs a second Markdown writer and index
that must always agree with the whole-note ones, which is a lot of risk for a cost nobody sees once it
is out of the frame. Nor a background thread: the mirror is used from the main thread everywhere.

## If the app dies half-way

- **The note** is saved by its own path, which this does not touch.
- **During an append:** the events of a sync go to the log in one write at its end. A torn last line is
  skipped when read, and the next append starts on a new line. Earlier comments are never rewritten.
  As today, the log is not flushed to the drive, so a power cut can lose the last lines.
- **Between the drop and the sync (up to 350 ms):** no comment is lost. The log has the old places, and
  the next open finds each comment by its words and the words around it. A comment in the paragraph
  just edited may miss its "text changed" mark, and the paragraph left is not remembered as waiting
  for a read. Both are true today for the 350 ms after any letter.
- **A drop that touched a comment** has no new gap. It has fewer writes than today, so fewer places to
  stop between.

## Files from 0.3.0-beta.1

Nothing to convert. The events, their fields and the format epoch stay as they are. This build reads
beta.1 logs, and beta.1 reads what this build writes. An untouched comment gets the same line as
before; a drop only stops adding a second pair of lines for it.

## Build slices

Each is one commit and can ship alone, in this order.

| # | Change | Test |
|---|---|---|
| 1 | Map in `BlockTracker::sync` | Random lists with repeated, empty and `^id` paragraphs: same ids as the old pass, kept in the test as the reference. At 3,000 paragraphs, a counter of looks stays near 3,000. |
| 2 | Shift in `reanchor_all` | Random texts and edits (line breaks, quotes, CJK, all states, wrong offsets and hashes): same anchors and states as today's path, and the short way is taken in at least a third. A far move with 100 comments sends at most the touched ones down the long path. |
| 3 | Delete the loop and `moved_context` | Drop words in a note with 20 comments elsewhere, two on the same repeated words: each stays on its words, and `WorkCounts::append_writes` grows by the sync's one and the touched comments' only. `dragging_part_of_a_highlight_leaves_the_rest_and_undo_restores_it` still passes. |
| 4 | Wait for the pause | On the app clock: after a drop the mirror is unchanged in the next frame and right after 350 ms, and the paragraph left is read once. Check me inside the 350 ms sees the dropped text and finishes the paragraph left. Opening another note and coming back leaves every comment on its words. Typing on does not delay it. A drop that touched a comment syncs at once. |

After slice 4 run `DRAG_BENCH=3000 cargo test --release -p delu-pad drag_bench -- --ignored --nocapture` on an
idle Mac, before and after. The target is "drop, far" for held words under 8.3 ms, short and wrapped.
The bench has no comments: add an option for 100. Times are printed, never asserted. The release note
goes in with slice 3 or 4: "Dropping words in a very long note no longer stutters."
