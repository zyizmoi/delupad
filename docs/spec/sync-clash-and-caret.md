# A note that changes while you are in it, and a clash in it

Status: design, 24 December 2026. Slice 1 is built; slices 2 to 4 are not. Pictures: [the mockup](../../design/mockup-sync-clash.html), frames 1 to 10. The file format and the merge are in [the sync protocol](sync-protocol.md), section 3, and do not change.

Two ideas carry all of it:

1. **A clash is one thing.** The editor holds it as one block, as it holds a picture, instead of as text with three markers in it. A key cannot take half of it because there is no half to reach.
2. **An arrival is a list of edits.** The note is not swapped for a new one. The difference is worked out once, and the caret, the selection, the scroll position and the undo history all move through that same list.

## 1. What is wrong today

| What a person meets | Cause |
|---|---|
| One Backspace beside a clash removes both versions, on both devices | `backspace` and `delete_forward` in `editor/core.rs` treat the pair as one deletable unit |
| Backspace in *another sentence* of the paragraph does the same, and so does Backspace on a new empty line under a clash | For a pair inside a paragraph, the check is "is this block part of a pair", so the whole paragraph counts |
| Raw markers show when the caret is in the paragraph | `clash_sentence_el` in `editor/render.rs` gives up and draws the text as it is in the file |
| The closing marker shows | `second_range` in `editor/view.rs` includes the close token |
| "Review" does nothing on the device that pulled the merge | `open_clash_pick` in `history.rs` wants local snapshots that only the merging device writes |
| "From another device" over your own words | Only the merging device records whose version is whose |
| The caret keeps its number and lands in other words | `receive_markdown` finds the block by equal text, else by index, and reuses the offset. Scroll is kept as a row number |
| Undo is gone after a change arrives | `receive_document` replaces the whole editor core, history included |

## 2. What a person can rely on

1. No key removes a version unless that version is selected, or chosen away by name. What is removed comes back with one Undo.
2. A marker never shows. Not with the caret there, not when the file is damaged.
3. A clash can be settled from where the caret is, with the keyboard alone.
4. When a change arrives, you are still at the same words, at the same height on the screen.
5. Undo takes back what you did. It never takes back what the other device did.

### 2.1 Where the caret may stand

The caret stands **on** a clash, never in it. It is drawn as the keyboard focus ring round the whole clash (frame 2), and there is no text caret while it is there. Arrow keys step onto it and off again, one press each. ⇧ with an arrow selects it whole. On a desktop, a click on the clash puts the ring on it, as on a picture; its label, or ↵, opens the choices.

Neither version can be typed in. Settle first: ↵, then ↵ again keeps yours, and the caret is at the end of the kept words. Reasons:

- The decision of 13 December already says the pair is not edited in place.
- When one device types inside a version while the other settles the clash, the next merge used to write a clash inside a clash. It now writes one pair (sync-protocol.md §3), but that pair asks the settled question again, with both old versions on one side.

**Choose first** (decided by the owner, 24 December 2026). When only one sentence differs, the merge puts the pair inside the paragraph. The **whole paragraph** is then the one thing: your paragraph reads through without a break, and under it stands only the sentence that differs (frame 3). Its other sentences cannot be typed in until the clash is settled.

**A marker with no partner is no clash.** Only a hand edit or another tool makes one. The paragraph it is in stays ordinary text, to type in as any other, and the marker is shown as the words it is in the file. The editor has no hidden text to hold it in, and something unseen that a key removes would be a riddle.

### 2.2 Every key at every place

**Backspace never deletes the versions** (decided by the owner, 24 December 2026): the first press goes onto the clash, the next opens the choices.

"Ring" means the caret goes onto the clash and nothing is removed. "Choices" is the menu, or the sheet on a phone.

| Key | In the line after, at its start | In the line before, at its end | Empty line beside it | On the clash (ring) | Selection that covers it |
|---|---|---|---|---|---|
| Backspace | Ring | Deletes a letter of that line | After it: the empty line goes, ring. Before it: the empty line goes, caret to the line above | Choices | Removes what is selected, one undo step, message with Undo |
| Delete (forward) | Deletes a letter of that line | Ring | Before it: the empty line goes, ring. After it: the empty line goes, caret to the line below | Choices | As above |
| ⌥Backspace, ⌘Backspace, and forward | Ring. Never reaches past the line's own start | Same, forwards | As Backspace | Choices | As above |
| The key held down | Stops at the ring | Stops at the ring | Stops at the ring | A repeat does nothing. Only a new press opens the choices | Once |
| A letter, or paste | Ordinary | Ordinary | Ordinary | A new paragraph under the clash, as on a picture | Replaces what is selected, one undo step |
| ↵ | Ordinary | Ordinary | Ordinary | Choices | Ordinary replace |
| Tab | Ordinary | Ordinary | Ordinary | Choices, first row | Ordinary |
| Esc | Ordinary | Ordinary | Ordinary | Choices open: closes them, ring stays. Closed: selects the block | Ordinary |
| Cut | Nothing selected, nothing cut | Same | Same | Nothing. A caret is not a selection | Cuts. The clipboard has both versions, without markers |
| Copy | Same | Same | Same | Both versions, without markers | Both versions, without markers |
| Arrow | Up or left: ring | Down or right: ring | Ring | Off it, to the next line | Ordinary |

In the open choices, Backspace and Delete do nothing. So Backspace held or pressed any number of times never removes a version.

**Selections.** A selection cannot end inside a clash. Dragged or extended into it, it takes the whole clash and tints the whole clash. What is tinted is what goes, and nothing else. When a clash was in it, the message says "Both versions deleted · Undo", because they go on the other device too.

**Copy.** A clash is copied as "Keep both" would write it: of a sentence clash, the shared sentences once and then each differing one, in the order of the file.

**Before the labels know whose is whose** (slice 2), a clash with one version empty says "You deleted this paragraph." only where this device is known to be the one that did. Otherwise the line says "Deleted in this version".

**The phone's keyboard.** The field offered to the keyboard is the caret's own line and ends at the clash. A "delete the 20 letters before" from the keyboard is cut off at the line's start; if there were none to delete, it is one Backspace. On the ring the field is empty. A tap on the clash opens the sheet and puts the keyboard away.

**Other ways in.**

| Way | What happens |
|---|---|
| Merge with the paragraph above, when that is a clash | Ring. Words are never merged into a version |
| Drag text onto a clash | The drop goes before or after it, never in it |
| Drag the clash by its handle, or move it with the line commands | It moves whole |
| Turn into, colour, align, indent as a heading or list | Not offered with the ring. In a larger selection, the other blocks change and the clash stays |
| Duplicate | Not offered. Two of one clash would each need settling |
| Several carets | A caret beside a clash does what the table says. One on a clash is dropped once another types |
| Find | Looks in the whole clash, both versions. A match puts the ring on it and scrolls to it, one match for each clash |
| Replace | Leaves it alone and does not count it |
| Vim: `x`, `dd`, `dw`, `J` | On the ring: choices. `dw` stops at it, `J` does nothing. Visual line mode selects it whole |
| Pasted or typed marker text | Made harmless with a zero-width space, as today |
| Export and sharing | As today: export keeps the markers, a note with a clash is not shared |

### 2.3 The choices

| | Whose words are known | Not known | One version is empty |
|---|---|---|---|
| First | Keep mine | Keep the first | Leave it out |
| Second | Use this one | Keep the second | Use this one |
| Third | Keep both | Keep both | |
| Last | Review… | Review… | |

- When it was the *other* device that deleted the paragraph, "Use this one" would read oddly. The rows are then "Keep mine" and "Delete it", and the line under your words says "Deleted on Pixel".
- Under "Use this one" the line says whose version stays, by the device's name: "Pixel's version stays; yours goes to History" ("Pixel's stays" in the menu), and "The other version stays" when no name is known (24 December 2026).
- "Keep both" writes the versions in the order of the file, not the order on the screen. Two devices that both keep both then write the same bytes.
- After any choice the caret is at the end of the kept words. Settling is one undo step, and the message has Undo (frame 6).
- The word count is worked out again after a choice. Today it is not.

**Review works everywhere.** It needs two texts to pick from, and the clash itself holds both. Snapshots stay for History; Review stops asking for them. With one version empty there is nothing to review and it is not offered.

### 2.4 Whose version is whose

Nothing is added to the note or to the encrypted record.

A device that pulls a merge still has the bytes it is about to replace. For each new clash it looks for the two versions in those bytes:

| Found in this device's own earlier text | What it means | Label |
|---|---|---|
| Exactly one of the two | That one is yours | Yours has no label. The other: "Also from Pixel · 2 min ago" |
| Both, or neither | Not known | "Different versions", with no device and no "yours" |

- The name comes from the manifest that brought the merge. It already holds the writer's device name, encrypted. With two devices that is always the author of the other version.
- With three or more, a device that wrote neither version finds neither and says "Different versions".
- A device that wrote one version, where the merge was made by a third, would name the merging device wrongly. So the name is shown only when the library has two devices; otherwise the label is "Also from another device".
- What was found is kept in the local clash list (`clash-pairs.jsonl`), which only the merging device writes today. It is still never synced.
- A person's own edit after the last sync is in those bytes too, so a dirty note works the same way.
- The Git path does the same with the text it had before the merge.
- "Version A" and "Version B" go, everywhere.
- A deletion leaves no words to look for. A device whose earlier text does not hold the other version takes the deletion for its own ("You deleted this paragraph") only where the library has two devices and never had a third, a removed one counted. Otherwise it is not known: a wrong "you deleted" is worse than "Different versions" (24 December 2026).
- Git has no device list, and authors do not tell devices apart: one person may use one author on two computers, or two on one. The Git path says "Also from another device", and never takes a deletion for its own (24 December 2026).
- A clash left open from a beta, whose list holds only snapshot lines, reads "Different versions". Sync has never been switched on in a release (24 December 2026).
- Not known, the sheet on a phone is headed "Different versions" and quotes neither. Under "Keep the first" and "Keep the second", in the sheet and in the menu, stand the first words of that version, cut to one line (25 December 2026).
- Nobody chooses between versions they cannot see. A phone scrolls the pair up clear of its sheet as the sheet opens; a desktop menu opens below the pair where there is room, else under the label (25 December 2026).
- The list keeps fingerprints of the two versions, so a version edited since, or one in which a rename rewrote a link, reads "Different versions".

On the screen yours comes first, whatever the order in the file. If not known, the order is that of the file.

*Considered and not taken:* the merging device could write both fingerprints for each clash into the manifest's spare fields. That would name both versions on a third device. It adds a record every device must read before the next compaction drops it, for a case that settles just as well without names.

### 2.5 When a change arrives

| What arrived | Caret and selection |
|---|---|
| Words earlier in your line | Stay at the same words |
| A paragraph above | Stay in the same paragraph |
| Both at once | Both of the above |
| Words exactly at the caret | The caret stays before them, so what you type next joins what you typed last |
| Words exactly at the edge of a selection | Stay outside it |
| The words around the caret are removed | The caret goes to where they were |
| Your whole paragraph is removed | The end of the paragraph before, or the start of the next if there is none |
| Your paragraph becomes a clash | Ring on the clash, choices closed |
| The clash you are on is settled by the other device | The end of the kept words. Open choices close |
| The title | The same rules |

**An open pair.** A change elsewhere in the note may bring or settle another pair above this one. The ring, the open choices, a label that has the keys and the phone's sheet stay on their pair, and the sheet's pair stays in sight above it. A choice made as a change lands, before the screen shows it, settles the pair that was chosen, found by its two versions. A change to the pair itself closes its choices.

**Scroll.** The line with the caret keeps its height on the screen. If the caret is out of view, the first line in view keeps its height instead. Nothing glides.

**When it waits.** A change to the paragraph you are in waits while a word is being composed, or for one second after your last key, and for ten seconds at most (a composition is never cut). A change to other paragraphs does not wait. Your typing in that time is not lost or sent wrongly: a save meets the changed file, is refused, and is merged, as today. The wait covers that merge too.

**Phone keyboards** compose nearly every word, so on a phone the wait usually ends at the space after a word.

### 2.6 Undo

- Undo steps through your own edits, before and after the arrival, and leaves the other device's words alone. So does redo.
- Where your edit and the other device's touched the same words, the other device's stay, and that step does nothing. Steps that do nothing are removed, so Undo never seems dead.
- A paragraph you deleted and the other device changed comes back once, with their words.
- A paragraph the other device removed stays removed, also where you had moved it or typed in it; what you typed is in History. A paragraph the merge keeps because you typed in it, Undo keeps too.
- Where the other device split, joined or removed paragraphs you had moved, the move is not undone: their words are never doubled or lost to get it back.
- Undo does not unmake a clash. Undo after settling one does bring it back.
- "Merged changes made outside Delupad · Undo" keeps its own Undo. There the person asks for exactly that.

**The last five notes left.** `editor/closed.rs` gives undo back only if the file is the one that was left. That stays. While you are in a note you see the change land; a note that changed while you were away would undo into text you have not read yet. Dropping costs only the steps, and each version is in History.

## 3. How others do it

| | What they do | What we take |
|---|---|---|
| Zed | A file changed on disk is compared with the buffer and applied as edits; parts that touch newer typing are left out ([`Buffer::reload` and `apply_diff`](https://github.com/zed-industries/zed/blob/main/crates/language/src/buffer.rs)). In shared editing "you expect to undo text that you yourself typed", so each person has their own undo ([blog](https://zed.dev/blog/crdts)) | The arrival as edits; undo of your own only |
| CodeMirror 6 | A change is a value; [positions and selections are mapped](https://codemirror.net/docs/ref/#state.SelectionRange.map) through it with a side to stick to. Changes kept out of history are [mapped into it](https://github.com/codemirror/commands/blob/main/src/history.ts) | One list for caret, selection and history; the side rule |
| ProseMirror | [Mapping with a bias, and rebasing](https://prosemirror.net/docs/guide/) of steps over someone else's | The same. We rebase snapshots, not steps, because our history is snapshots |
| Bear | [Shows every version](https://bear.app/faq/how-bear-pro-handles-conflicted-notes/) for the person to pick, so as not to throw anything out by accident | No version goes unless picked |
| Obsidian | [Merges by itself](https://obsidian.md/help/sync/troubleshoot) by default, or writes a second file if set to; says a merge "may sometimes create duplicate text or formatting problems" | Not this: the clash stays in the note, in one place |
| Apple Notes | Apple does not document how it merges, so nothing is claimed here | |

No CRDT: the merge works on files, and other tools write those files too.

## 4. The code

### 4.1 One block for a clash

In `crates/delu-doc/src/model.rs`:

```rust
BlockKind::Clash(Box<Clash>)

pub struct Clash {
    raw: Box<str>,      // the bytes in the file; written back as they are
    parts: Vec<Part>,   // ranges into raw, in order; one Pair or more
    property: bool,     // a frontmatter pair, drawn in the properties area
}

enum Part {
    Shared(Range<usize>),                              // the rest of the paragraph
    Pair { first: Range<usize>, second: Range<usize> },
}
```

- The Markdown reader makes it. It looks for whole pairs in the source, in order, outside code, and widens each to whole blocks at one level. An inline pair, a block pair, and an open marker stuck to the end of a paragraph all come out as one block. Two pairs in one paragraph are one block with two `Pair` parts: each other version has its own label, and ↵ on the ring opens the first one left.
- The writer puts `raw` back byte for byte.
- It has no text of its own, so every rule for pictures applies: it is never split, joined or typed in.
- `raw` is the only copy of the text. The versions are read into blocks when drawn, and kept with the drawn row as other rows are.
- A lone marker with no partner is left as the words it is: no block is made of it. A clash inside a clash is one block; its choices act on the outer pair, and the kept text is read again.
- A pair with no divider is a property's only in the form the merge writes it: both marks, directly under the front matter (nothing but blank lines and other such pairs between), and right under the open mark a `key:` line or a comment. Anywhere else, or holding other words, it is left as words: a choice on it could delete them. One function says this for the reader, the save's check and the merge (`delu_sync::is_property_shaped`). A hand-damaged pair whose words look like a property ("Recipe: two eggs") can come to stand under the front matter by an edit; the save then writes it with a blank line inside its marks, so it still reads as words (24 December 2026).
- A pair between two list items (the merge writes one when both sides changed an item) is a block between the items. In a numbered list the items after it take the numbers written in the file.
- What walks a note's blocks reads the versions out of `raw`: links and pictures still follow a rename or move, and only the link's own name or path is rewritten in the bytes: no version is written again. Words are counted as before.
- The XML form of a note (recovery copies, older libraries) holds the block as its bytes in one element.

**Deleted:** in `core.rs` the token scan and its cache (`clash_cache`, `clash_maybe`), `in_clash_pair_block`, `inline_pair_ranges`, `clash_expand_range`, `clash_clamp_pos_dir`, `expand_over_inline_tokens` and their calls in about 20 edit paths; in `view.rs` the pair maps and `SentenceSeg`; in `render.rs` `clash_sentence_el` and `clash_token_plain_div`.

**Kept:** making pasted and typed markers harmless, copy without markers, Replace skipping a clash. The per-pair lists in `ClashInfo`, looked up by a pair's position in the note, stay until slice 2 changes how a version is told.

**Added:** the clash arm in `backspace`, `delete_forward` and Enter (ring, or tell the view to open the choices); one drawing function for all forms, used by the page and the phone.

### 4.2 One change, mapped through

`crates/delu-doc/src/editor/arrive.rs`, no UI and no clock:

```rust
pub struct Arrival { doc, moved }   // the note as it is to stand, and where the changed blocks' places went

impl Arrival {
    pub fn between(live: &Document, new: Document) -> Arrival;
    pub fn map(&self, pos: Pos, side: Side) -> Pos;
    pub fn map_range(&self, block: BlockId, range: Range<usize>) -> Option<(BlockId, Range<usize>)>;
    pub fn touches(&self, block: BlockId) -> bool;
}

impl Core {
    pub fn arrive(&mut self, a: &Arrival);
}
```

Empty lines at the end of a note are not in its file, so no reading of the file has them. They are the writer's and stay after the line they followed.

A write Delupad makes beside an open note (the `delu-id` line, links after a rename, a save through a nested folder) moves the save baseline only over a text the open note holds, so a change that waits is still found by the next save.

The editor takes the arrived document whole, with the live ids on the blocks that are the same ones. It does not rebuild it from a list of operations: what it then holds is what arrived whatever the comparison makes of it, and the comparison only decides ids and places.

`between`:

1. Lists every block of each note in reading order, containers and table cells included, and pairs the equal ones: in order, then those that moved.
2. Compares the rest by words (`similar`, as the merge does), so a place follows its words through an edit, a paragraph split in two or two joined. A lone word that two rewrites share does not carry a place across. A large stretch is compared a pair of blocks at a time, and a block of thousands of words sentence by sentence.
3. A block that is paired keeps its id. Untouched blocks keep their positions as they were.

`arrive` maps the selection, extra carets and block selection, and carries the history across (4.3). The view maps the composed range and the scroll anchor, a block id and the distance from the top of the view, instead of a row number.

**Several windows.** `Arrival` is worked out once and given to each window that shows the note, new block ids included. A window that has drifted has its own worked out, after a version is kept, as today.

**Replaces** the matching in `receive_markdown`. `receive_document` stays for showing a version from History.

### 4.3 The history

History is a list of whole-note snapshots that share block ids with the live note: each is the note one edit back. A change that arrives is carried down them one step at a time. A step is merged, three ways, with the step above it as that one was before the change (`editor/rebase.rs`), and where both touch the same words the arrived ones win. So a merge only ever spans one edit, and Undo takes back that edit and nothing else. Merging each step with the live note was tried and dropped: an old step is many edits away, and one of yours could fall into the same splice as one of theirs and take their words with it.

A step is brought up to date when it is reached, not when the change arrives: the change is kept beside the history until then. So an arrival costs the same however long the history is, and no step is dropped for being slow. Redo is the same.

| In the step | Do |
|---|---|
| The block is as it was | Take the new block |
| The block differs | Merge word by word. Where both touch, the other device's words stay. Heading level, colour, alignment, marks and table cells follow the same rule, each by itself |
| The block is not there: you added it later | Nothing |
| The block is only there: you deleted it since | Nothing, or their words if they changed it. Undo still brings it back |
| Inserted by the arrival | After the nearest earlier neighbour the step has |
| Removed by the arrival | Removed |
| Moved, by you or by them | Merged by itself, and put where the one who moved it has it |
| Words went from one block to another: a split, a join | That stretch is merged as one |

Then the step's selection is mapped. A step with nothing left to do is dropped, on Undo and on Redo. Kept changes count toward the 32 MiB limit, and only that limit drops the oldest steps.

For this a block keeps its id wherever it is the same block: `replace_document` (settling a clash, restoring a version) keeps the ids of the blocks that stay, and a history given back to a note opened again takes the new ids.

### 4.4 The app

- `app.rs`: `adopt_external` calls `arrive`. One gate, `Editor::wait_for`, holds the wait of 2.5 for `refresh_external` and `merge_refused_save` alike, with one timer that exists only while something waits. A change that waits leaves the save baseline where it is, so no save can write over it; leaving the note, ⌘S and quitting merge at once.
- `history.rs`: `open_clash_pick` takes its two sides from the clash.
- `delu_sync/dsync.rs` and `delu_sync/engine.rs`: on a pull that brings a clash, compare with the old bytes and add the line to the local list.
- `editor/overlays.rs`: the rows of 2.3.

### 4.5 Found on the way, fixed

The merge could write a badly formed pair: with two paragraphs changed on one device and one on the other, it glued the open marker to the end of a paragraph and left one version's words outside the pair. The merge now writes only whole pairs, and `check_clash_pairs` says what one is (sync-protocol.md §3).

## 5. What it costs

| | Cost |
|---|---|
| Per key | Nothing added. The clash checks that run in edit paths today go |
| Memory at rest | None in a note without a clash. With one, its bytes once, instead of three marker blocks and the versions' blocks |
| When a change arrives | One comparison over the note. The history is brought up to date a step at a time, as Undo reaches it, so its length adds nothing. On 10,000 words with a full history (about 230 steps in 32 MiB), release build, 25 December 2026: one paragraph changed 0.5 ms, every paragraph 3 ms, 50 paragraphs removed 3 ms |
| Undo after a change | The merge of one step: 0.2 to 3 ms in the same note. If the change left many steps with nothing to do (it removed or rewrote a paragraph typed in for a long while), the first Undo goes through them all, once: 0.3 to 1.2 s measured with about 230 such steps on a loaded Mac |
| Battery | One timer, only while a change waits |
| Network, tokens | None |

The numbers are targets. The arrival of a change and the Undo after it have been measured (`benches/arrive_bench.rs`).

## 6. Slices

Each is one branch that can ship alone. In each, the tests are written first and must fail on main.

### Slice 1: no key loses a version, no marker shows

4.1, 2.1 and 2.2. It is the data loss, so it goes first.

Tests that must fail first, in `crates/delu-doc/tests/clash_block.rs`:
- `backspace_after_a_clash_keeps_both_versions`, also 50 times in a row, and for Delete before it
- `backspace_on_an_empty_line_under_a_clash_removes_only_the_line`
- `word_and_line_delete_stop_at_a_clash`
- `backspace_in_another_sentence_never_removes_the_clash`
- `no_key_leaves_half_a_clash`: random keys from the table at random places; after each, both versions are whole or both are gone, and gone only if a selection covered them
- `a_clash_is_written_back_byte_for_byte`: paragraph, sentence, list item, heading, quote, table, property, empty version, two in one paragraph, marker stuck to a paragraph, CRLF
- `no_marker_is_ever_drawn` in the app's render tests: caret before, on and after, each form
- `a_lone_marker_is_ordinary_words`

Tests that change, because they pin the deletion: in `clash_token_protection.rs`, `backspace_at_other_start_deletes_the_whole_pair`, `delete_forward_at_mine_end_deletes_the_whole_pair`, `backspace_right_after_an_open_token_deletes_the_whole_pair`, `multi_caret_backspace_deletes_the_whole_pair` and the stale-cache tests. `hot_path_alloc.rs` must not go up.

Accept: the table of 2.2 by hand in the web build at 1352 wide, light and dark, and on a phone with its own keyboard; frames 1, 2, 3, 4, 7 and 9 match.

### Slice 2: settle it anywhere

2.3 and 2.4.

Tests that must fail first:
- `review_opens_from_the_pair_alone`: no snapshots in the library
- `the_pulling_device_knows_its_own_words`: two devices on a loopback server, in both name orders
- `a_third_device_names_nobody` and `with_three_devices_no_name_is_guessed`
- `both_devices_keep_both_and_the_files_match`
- `settling_puts_the_caret_after_the_kept_words` and `the_word_count_follows_a_choice`

Accept: on both devices of a two-device run, yours is first and unlabelled, the other is named, and Review opens; frames 5, 6 and 8, and "not known" in frame 7.

### Slice 3: the caret stays with its words

4.2 without the history, and 2.5.

Tests that must fail first, in `crates/delu-doc/tests/arrive.rs`:
- one for each row of the first table in 2.5
- `arriving_gives_the_same_note`: for random pairs of notes, applying `between(a, b)` to `a` writes the same bytes as `b`
- `untouched_blocks_keep_their_ids`
- in the app: `the_caret_line_keeps_its_height`, `a_composition_is_not_cut`, `a_change_waits_for_a_pause`, `two_windows_get_the_same_block_ids`
- a benchmark for the target in section 5

Accept: type on one device while the other adds a paragraph above and a word in the same line. No letter lands in the wrong place and the line does not jump. The same on a phone, in the middle of a word.

### Slice 4: undo is yours

4.3 and 2.6. Needs slice 3.

Tests that must fail first:
- `undo_after_an_arrival_takes_back_only_mine`, and redo
- `undo_all_then_redo_all_keeps_the_other_devices_words`: random edits and arrivals
- `a_step_that_does_nothing_is_dropped`
- `undo_does_not_unmake_a_clash` and `undo_after_settling_brings_it_back`
- `history_stays_within_its_limit_after_an_arrival`

Accept: frame 10 by hand, on two devices.
