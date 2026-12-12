# xim-ctext (vendored)

**Provenance.** Upstream: https://github.com/Riey/xim-rs, path `xim-ctext`, commit `65f77e44524ba487285a63aac4080faf2c05b4ed` (the `.cargo_vcs_info.json` of the published 0.3.0 crate). The crates.io package `xim-ctext-0.3.0.crate` has SHA-256 `2ac61a7062c40f3c37b6e82eeeef835d5cc7824b632a72784a89b3963c33284c`. Re-sync cadence: check upstream for a new release when `zed-xim` changes in a GPUI sync (`vendor/PATCHES.md`), and at least once every six months; re-apply the changes below on top of it.

[xim-ctext](https://crates.io/crates/xim-ctext) 0.3.0 from [xim-rs](https://github.com/Riey/xim-rs), MIT (see `LICENSE`), which Zed republishes unchanged as [zed-xim-ctext](https://crates.io/crates/zed-xim-ctext) 0.3.0 (it adds only `CText::is_empty`). GPUI's X11 input method client (`zed-xim` 0.3.0) depends on `zed-xim-ctext` under the name `xim-ctext`, passes everything the input method sends through `compound_text_to_utf8` and unwraps the result with `.expect()`.

**Package name.** This crate is named `zed-xim-ctext` (library `xim_ctext`) so that the root `[patch.crates-io] zed-xim-ctext = { path = "vendor/xim-ctext" }` replaces what `zed-xim` links. Until 2026-12-11 it was named `xim-ctext`, a name nothing in the graph used since the GPUI v0.3.0 re-base, so the patch matched nothing and the registry decoder shipped (repo review V01-01). `tests/linked.rs` reads `Cargo.lock` and fails if `zed-xim` depends on any other compound-text crate or if the locked copy is the registry one.

Upstream decodes only text that is a single UTF-8 or JIS X 0208 segment. For anything else it returns an error, and that error crashes the app. IBus with Rime under a Chinese locale sends GB2312 segments (`ESC $ ) A`), which crashed Delu Pad as soon as a candidate was committed (issue #465, `zed-xim-0.4.0-zed/src/client.rs:190`).

Local changes, all in `src/lib.rs`:

- `compound_text_to_utf8` decodes COMPOUND_TEXT as the X11 spec defines it: ASCII/ISO 8859-1 by default, any number of segments, designations to GL and GR, the ISO 8859 96-character sets, GB2312, JIS X 0208, KS C 5601, JIS X 0201, UTF-8 segments (`ESC % G … ESC % @`), extended segments in any encoding `encoding_rs` knows, and direction markers (dropped).
- It never fails. Invalid or truncated bytes and unknown character sets become U+FFFD, and `DecodeError` is kept only for API compatibility.
- Text with no escape that is valid UTF-8 is returned unchanged, as before. Some input methods send raw UTF-8.
- Tests feed every case above plus truncated and invalid input.

`utf8_to_compound_text` and `CText`, the encoding side, are unchanged, plus `CText::is_empty` from zed-xim-ctext.
