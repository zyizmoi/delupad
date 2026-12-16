# android-activity, vendored

`vendor/android-activity` is crates.io `android-activity` 0.6.1 (the version GPUI's
`gpui_platform_android` requires) with one change, needed to fix typed text repeating
or being lost on Android. Upstream files are unchanged except as listed here; `src/` and
`android-games-sdk/` are otherwise the published crate.

## The change

Every push of editor state to the keyboard (`set_text_input_state` →
`GameTextInput_setState`) is numbered, and every state the library reads back carries
the number of the push its buffer was built on:

- `android-games-sdk/game-text-input/.../gametextinput.h`: `GameTextInputState` gains a
  trailing `uint64_t generation` (0 before the first push).
- `.../gametextinput.cpp`: `GameTextInput` gains an atomic `generation_`.
  `setState` increments it and stamps the pushed state; `processEvent` stamps the Java
  state it reads with the generation current at the read. Both run on the UI thread (the
  looper work callback and the JNI listener), so no lock is taken: Java `setState` can
  re-enter `processEvent` synchronously via `stateUpdated`, and a mutex held across the
  Java call self-deadlocks (observed as an ANR on the Pixel 7 during development).
  Round 3 adds a pending-snapshot queue: when a push overwrites the store
  while it still holds an unread snapshot, that snapshot (owned text,
  generation, selection, composing) is queued first and `getState` delivers
  queued snapshots FIFO before the store state, so an edit that crossed a
  push still reaches the app thread instead of being clobbered silently.
  Same-generation queue entries merge (only the newest counts). Round 5
  removes the 64-entry cap (dropping the oldest past the cap lost typed
  text permanently): the queue is uncapped, and the app drains it before
  every push/clear so it holds at most the pushes in flight.
  `GameTextInput_clearPendingTextInputStates` drops the queue on focus
  change / keyboard restart (GPUI calls it only after draining; a fresh
  input connection first delivers every queued snapshot through the event
  callback — drain before clear — then swaps the connection).
- `GameActivity.cpp`: the push generation is assigned in
  `GameActivity_setTextInputState` at slot-copy time (not at CMD apply
  time), so a slot overwritten by a second push before the work item runs
  carries the second push's number; `GameTextInput::setState` adopts
  slot generations monotonically.
- `src/game_activity/ffi_{aarch64,x86_64,arm,i686}.rs`: the bindgen `GameTextInputState`
  mirrors gain the trailing `generation: u64` (and their size assertions).
- `src/input.rs`: `TextInputState` gains `pub generation: u64`.
- `src/game_activity/mod.rs`: the state-read callback copies `generation` out; push
  literals pass 0 (assigned in C++).

## Why

GPUI's Android dispatch diffs each IME snapshot against the last baseline. A snapshot
taken before a push but delivered after it (the finish-composing echo at Enter) then
re-inserts the old block's whole text; the round-1 fix suppressed that by remembered
text equality, which also drops a genuine later edit that restores the superseded text
(undo a letter, retype it, stop: the letter was lost). Text alone cannot distinguish an
old echo from a new edit; order can. Flutter's Android plugin suppresses echoes by
comparing the editable with the last framework-sent state
(https://raw.githubusercontent.com/flutter/engine/main/shell/platform/android/io/flutter/plugin/editing/TextInputPlugin.java),
which has the same equality blind spot when the two sides race. Chromium instead queues
`TextInputState` updates FIFO through `ThreadedInputConnection` and flushes them
synchronously on IME-requested reads
(https://chromium.googlesource.com/chromium/src/+/refs/heads/main/content/public/android/java/src/org/chromium/content/browser/input/ThreadedInputConnection.java).
Generation stamps give GPUI the same ordering guarantee at the snapshot store both
threads already share.

## Re-sync

Delete this directory and the `android-activity` line in the root `Cargo.toml`'s
`[patch.crates-io]` once upstream `android-activity` carries a push generation (or an
equivalent ordering guarantee) in `TextInputState`. Then delete the GPUI-side dispatch
generation handling if upstream GPUI learns to consume it.
