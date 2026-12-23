# accesskit_macos, vendored

`vendor/accesskit_macos` is crates.io `accesskit_macos` 0.27.3
([AccessKit](https://github.com/AccessKit/accesskit) commit `6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8`,
`adapters/macos`) with the changes below. Patched sites carry a `delu:` comment. The licence
files are the ones at the root of that repository; the crate as published holds none. Its
integration tests and their dev-dependency are left out.

## The changes

The heading part of [AccessKit PR 830](https://github.com/AccessKit/accesskit/pull/830) (open on
23 December 2026), in `src/node.rs`:

- a heading's role is `AXHeading`, not `Heading`, so VoiceOver's heading rotor finds it;
- its level is its value and `AXHeadingLevel`, counted from 1. The pull request passes
  AccessKit's level on unchanged, which counts from 0, so ours adds 1.

The tables part of that pull request is not taken.

Announcements last, in `src/event.rs`: the events of one update that ask for an announcement (a
live region's new words) are raised after the rest. Added nodes are handled before changed ones,
so the announcement went out before "the cursor moved" and VoiceOver could talk over it.

Test: `cargo test -p accesskit_macos --lib`.

## Re-sync

On a GPUI sync that moves `accesskit_macos`, copy the new release here and apply the change
again, or drop this directory and its line in the root `Cargo.toml` once a release has it.
