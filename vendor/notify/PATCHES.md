# notify, vendored

`vendor/notify` is crates.io `notify` 9.0.0 with one upstream fix ported from
[notify-rs/notify#1120](https://github.com/notify-rs/notify/pull/1120) (merged as `ba202f05` on
2026-11-28, after the 9.0.0 release).

## The change

`src/fsevent.rs`: a watcher's **first** FSEvents stream starts from
`kFSEventStreamEventIdSinceNow`, as notify 8 and every mature client do (Zed's notify fork,
@parcel/watcher, Watchman). A stream that replaces a running one still resumes from a concrete
event id so it does not lose events queued during a rebuild, and `resume_id` falls back to the
earliest id the watcher registered at when the stopped stream never delivered a callback. The
upstream tests for both paths are included.

## Why

notify 9.0.0 starts every stream, including the first, from `FSEventsGetCurrentEventId()`. On
macOS 27 that makes fseventsd scan history for each new stream; on this machine it logs
`scan_old: bailing out ... dls 0x0` and the stream can then be slow to report, or deliver nothing
at all. Upstream measured a 136-356 ms median and up to ~750 ms for the first change after a
`watch()` that should take under 10 ms. Delu's vault watcher is long-lived and must not miss an
external edit, so it starts from now.

## Re-sync

Delete this directory and the `notify` line in the root `Cargo.toml`'s `[patch.crates-io]` once
the pinned notify release contains #1120. Then run the watcher tests on the released crate.
