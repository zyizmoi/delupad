# accesskit_android, vendored

`vendor/accesskit_android` is crates.io `accesskit_android` 0.10.0
([AccessKit](https://github.com/AccessKit/accesskit) commit `6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8`,
`adapters/android`) with the changes below. Patched sites carry a `delu:` comment. The licence
files are the ones at the root of that repository (tag `accesskit_android-v0.10.0`); the crate
as published holds none. The Java source and `classes.dex` are unchanged.

## The changes

- `src/node.rs`: a node's role description is passed on, in the extra
  `AccessibilityNodeInfo.roleDescription` that TalkBack and AndroidX read. Without it "heading
  level 2", "bullet, 2 of 5" and "code, rust" are never said.
- `src/node.rs`: a heading is marked with `setHeading` (API 28 and up), which is what
  TalkBack's heading jumps go by. Type-checked only: the adapter has no tests that run off a
  device.
- `src/node.rs`, `src/adapter.rs`, `src/util.rs`: a node that can be scrolled into view offers
  `ACTION_SHOW_ON_SCREEN`, and both that and accessibility focus ask the app to scroll to it.
  Without this a screen reader moves past the screen's edge and the page stays where it was.

## Re-sync

On a GPUI sync that moves `accesskit_android`, copy the new release here and apply the changes
again, or drop this directory and its line in the root `Cargo.toml` once upstream does both.
