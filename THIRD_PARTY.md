# Third-party components and assets

Delupad is a fork of [Quiet.md](https://github.com/s1dashu/quiet-md) by s1dashu (upstream commit 3b1f4a33), used under the MIT license: its text and copyright notice are kept in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The license does not cover the name "Quiet" or its icon; this fork uses its own name and a placeholder icon. Delupad is distributed under the [MIT license](LICENSE). The following third-party code and assets ship with the application.

## Fonts (SIL Open Font License 1.1)

Bundled in `assets/fonts/delu/`, with each licence text beside them. The files are static, Latin-subset instances (Bricolage Grotesque 500 / 650 / 750, Newsreader 400 / 400 italic / 600 / 600 italic) cut from the official variable fonts with fontTools; Geist Mono is unmodified.

- [Newsreader](https://github.com/productiontype/Newsreader) by the Newsreader Project Authors, from google/fonts `ofl/newsreader`.
- [Bricolage Grotesque](https://github.com/ateliertriay/bricolage) by the Bricolage Grotesque Project Authors, from google/fonts `ofl/bricolagegrotesque`.
- [Inter](https://github.com/rsms/inter) by the Inter Project Authors: `DeluSymbols.ttf` is a 3 KB subset (⌘ ⌥ ⌃ ⇧ ↩ ⎋ ⌫ ⌦ ⇥ and the arrows) of Inter Regular, for the key hints; the web build has no system fonts to supply them. Its key glyphs are compressed to a 0.43-em outline inside a 0.6-em advance, with a 1 px left bearing at 10 px, and share Geist Mono's line metrics (`python3 tools/fonts/recut-symbols.py`, from the original subset in `tools/fonts/data/`); the OFL notice stays in the font's name table and beside it in `OFL-Inter.txt`.
- [Geist Mono](https://github.com/vercel/geist-font) by the Geist Project Authors (Vercel).

The web build's `assets/fonts/script/` holds two more fallback faces, embedded for wasm only and registered when a note first shows the script: `DeluArabic.ttf` (127 KB) and `DeluHebrew.ttf` (15 KB), 400 weight static instances subset to the Arabic and Hebrew blocks (keeping GSUB/GPOS shaping, with the ZWNJ, ZWJ and directional marks) and renamed, per the OFL's modification terms.

- [Noto Sans Arabic](https://github.com/notofonts/arabic) by the Noto Project Authors, from google/fonts `ofl/notosansarabic`.
- [Noto Sans Hebrew](https://github.com/notofonts/hebrew) by the Noto Project Authors, from google/fonts `ofl/notosanshebrew`.

## Model catalogue data (MIT)

The model picker and the price table ship a trimmed snapshot of the [models.dev](https://models.dev) catalogue: `crates/delu-ai/src/models-dev-snapshot.json`, generated at dev time by `scripts/models-snapshot.py` from `https://models.dev/api.json` (the app itself never fetches it; see the model-list row in [docs/architecture/network.md](docs/architecture/network.md)). models.dev is the open-source model database from [anomalyco/models.dev](https://github.com/anomalyco/models.dev), used under the MIT license. Its notice:

> MIT License — Copyright (c) 2025 models.dev. Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions: The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software. THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## Rust dependencies

This table lists 868 packages from `cargo metadata` and their declared licenses, including MPL-2.0. Consult each component's license text for its terms.

Run `scripts/licences.sh` to regenerate the table from the full dependency list.

GPUI and its Zed dependencies (the `gpui*`, `collections`, `refineable`, `derive_refineable`, `sum_tree`, `scheduler`, `http_client`, `ztracing` and `ztracing_macro` packages at versions 0.1.0 / 0.2.2 in the table) come from [Zed](https://github.com/zed-industries/zed) under Apache-2.0. The pinned snapshot lives in `vendor/gpui/crates`, with the full license in `vendor/gpui/LICENSE-APACHE`. Local patches in `vendor/gpui/patches` mark changes with `delu:` comments. See [Vendored patches](vendor/PATCHES.md).

`xim-ctext` is vendored in `vendor/xim-ctext` with a rewritten decoder. It comes from [xim-rs](https://github.com/Riey/xim-rs) under MIT, and the license is in `vendor/xim-ctext/LICENSE`.

`pele-rs` is vendored unchanged in `vendor/pele-rs`; see [Mermaid renderer](#mermaid-renderer).

`accesskit_android` is vendored in `vendor/accesskit_android` with three changes for screen readers. It comes from [AccessKit](https://github.com/AccessKit/accesskit) under MIT or Apache-2.0, with parts derived from Chromium and Flutter under BSD terms; the licence texts (`LICENSE-MIT`, `LICENSE-APACHE`, `LICENSE.chromium`) are beside it.

`accesskit_macos` is vendored in `vendor/accesskit_macos` with one change for screen readers, from the same repository under the same licences, which are beside it.

Sparkle 2 (the macOS update framework, MIT) is vendored prebuilt in `vendor/sparkle/` at version 2.11.0-beta.2: `Sparkle.framework` plus the `generate_appcast`, `sign_update`, `generate_keys` and `BinaryDelta` tools, under Sparkle's own licence in `vendor/sparkle/LICENSE`. It is linked only behind the app's `updater` cargo feature, which is off in every shipped build until Delupad is signed with an Apple Developer ID; the pin, the tarball checksum, the sizes and the security review (including why the patched beta line is pinned over the affected 2.10.1 stable) are in `vendor/sparkle/README.md`.

| Package | Version | License |
|---|---|---|
| accesskit | 0.25.2 | MIT OR Apache-2.0 |
| accesskit_android | 0.10.0 | MIT OR Apache-2.0 |
| accesskit_atspi_common | 0.21.2 | MIT OR Apache-2.0 |
| accesskit_consumer | 0.39.3 | MIT OR Apache-2.0 |
| accesskit_macos | 0.27.3 | MIT OR Apache-2.0 |
| accesskit_unix | 0.24.2 | MIT OR Apache-2.0 |
| accesskit_windows | 0.35.3 | MIT OR Apache-2.0 |
| addr2line | 0.27.1 | Apache-2.0 OR MIT |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| aead | 0.6.1 | MIT OR Apache-2.0 |
| aes | 0.9.4 | MIT OR Apache-2.0 |
| ahash | 0.8.12 | MIT OR Apache-2.0 |
| aho-corasick | 1.1.5 | Unlicense OR MIT |
| aligned | 0.4.3 | MIT OR Apache-2.0 |
| aligned-vec | 0.6.4 | MIT |
| allocator-api2 | 0.2.21 | MIT OR Apache-2.0 |
| android-activity | 0.6.1 | MIT OR Apache-2.0 |
| android-native-keyring-store | 2.0.0 | MIT OR Apache-2.0 |
| android-properties | 0.2.2 | MIT |
| android_log-sys | 0.3.2 | MIT OR Apache-2.0 |
| android_logger | 0.14.1 | MIT OR Apache-2.0 |
| android_system_properties | 0.1.6 | MIT OR Apache-2.0 |
| anyhow | 1.0.104 | MIT OR Apache-2.0 |
| apple-native-keyring-store | 1.0.3 | MIT OR Apache-2.0 |
| arbitrary | 1.5.0 | MIT OR Apache-2.0 |
| arg_enum_proc_macro | 0.3.4 | MIT |
| argon2 | 0.6.0 | MIT OR Apache-2.0 |
| arrayref | 0.3.9 | BSD-2-Clause |
| arrayvec | 0.7.8 | MIT OR Apache-2.0 |
| as-raw-xcb-connection | 1.0.1 | MIT OR Apache-2.0 |
| as-slice | 0.2.1 | MIT OR Apache-2.0 |
| ash | 0.38.0+1.3.281 | MIT OR Apache-2.0 |
| ashpd | 0.13.13 | MIT |
| ashpd | 0.14.3 | MIT |
| async-broadcast | 0.7.2 | MIT OR Apache-2.0 |
| async-channel | 2.5.0 | Apache-2.0 OR MIT |
| async-executor | 1.14.1 | Apache-2.0 OR MIT |
| async-fs | 2.2.0 | Apache-2.0 OR MIT |
| async-io | 2.6.0 | Apache-2.0 OR MIT |
| async-lock | 3.4.2 | Apache-2.0 OR MIT |
| async-net | 2.0.0 | Apache-2.0 OR MIT |
| async-process | 2.5.0 | Apache-2.0 OR MIT |
| async-recursion | 1.2.0 | MIT OR Apache-2.0 |
| async-signal | 0.2.14 | Apache-2.0 OR MIT |
| async-stream | 0.3.6 | MIT |
| async-stream-impl | 0.3.6 | MIT |
| async-task | 4.8.0 | Apache-2.0 OR MIT |
| async-trait | 0.1.92 | MIT OR Apache-2.0 |
| atomic | 0.5.3 | Apache-2.0/MIT |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT |
| atspi | 0.29.0 | Apache-2.0 OR MIT |
| atspi-common | 0.13.0 | Apache-2.0 OR MIT |
| atspi-proxies | 0.13.0 | Apache-2.0 OR MIT |
| autocfg | 1.5.1 | Apache-2.0 OR MIT |
| av-scenechange | 0.14.1 | MIT |
| av1-grain | 0.2.5 | BSD-2-Clause |
| avif-serialize | 0.8.9 | BSD-3-Clause |
| axum | 0.8.9 | MIT |
| axum-core | 0.5.6 | MIT |
| backtrace | 0.3.77 | MIT OR Apache-2.0 |
| base64 | 0.22.1 | MIT OR Apache-2.0 |
| base64 | 0.23.1 | MIT OR Apache-2.0 |
| base64ct | 1.8.3 | Apache-2.0 OR MIT |
| bit-set | 0.11.1 | Apache-2.0 OR MIT |
| bit-vec | 0.10.2 | Apache-2.0 OR MIT |
| bit_field | 0.10.3 | Apache-2.0/MIT |
| bitflags | 1.3.2 | MIT/Apache-2.0 |
| bitflags | 2.13.2 | MIT OR Apache-2.0 |
| bitstream-io | 4.10.0 | MIT/Apache-2.0 |
| blake2 | 0.11.0 | MIT OR Apache-2.0 |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 |
| block-buffer | 0.12.1 | MIT OR Apache-2.0 |
| block-padding | 0.4.2 | MIT OR Apache-2.0 |
| block2 | 0.5.1 | MIT |
| block2 | 0.6.2 | MIT |
| blocking | 1.7.0 | Apache-2.0 OR MIT |
| bon | 3.10.2 | MIT OR Apache-2.0 |
| bon-macros | 3.10.2 | MIT OR Apache-2.0 |
| borsh | 1.8.1 | MIT OR Apache-2.0 |
| borsh-derive | 1.8.1 | Apache-2.0 |
| built | 0.8.1 | MIT |
| bumpalo | 3.20.3 | MIT OR Apache-2.0 |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT |
| bytemuck_derive | 1.12.1 | Zlib OR Apache-2.0 OR MIT |
| byteorder | 1.5.0 | Unlicense OR MIT |
| byteorder-lite | 0.1.0 | Unlicense OR MIT |
| bytes | 1.12.1 | MIT |
| calloop | 0.14.5 | MIT |
| calloop-wayland-source | 0.4.1 | MIT |
| cbc | 0.2.1 | MIT OR Apache-2.0 |
| cbindgen | 0.28.0 | MPL-2.0 |
| cc | 1.9.0 | MIT OR Apache-2.0 |
| cesu8 | 1.1.0 | Apache-2.0/MIT |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 |
| cfg_aliases | 0.2.2 | MIT |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 |
| chacha20poly1305 | 0.11.0 | Apache-2.0 OR MIT |
| cipher | 0.5.2 | MIT OR Apache-2.0 |
| cmov | 0.5.4 | Apache-2.0 OR MIT |
| codespan-reporting | 0.13.1 | Apache-2.0 |
| color_quant | 1.1.0 | MIT |
| combine | 4.6.9 | MIT |
| concurrent-queue | 2.5.0 | Apache-2.0 OR MIT |
| console_error_panic_hook | 0.1.7 | Apache-2.0/MIT |
| const-oid | 0.9.6 | Apache-2.0 OR MIT |
| const-oid | 0.10.3 | Apache-2.0 OR MIT |
| const-random | 0.1.18 | MIT OR Apache-2.0 |
| const-random-macro | 0.1.16 | MIT OR Apache-2.0 |
| convert_case | 0.10.0 | MIT |
| convert_case | 0.11.0 | MIT |
| core-foundation | 0.9.4 | MIT OR Apache-2.0 |
| core-foundation | 0.10.0 | MIT OR Apache-2.0 |
| core-foundation-sys | 0.8.7 | MIT OR Apache-2.0 |
| core-graphics | 0.24.0 | MIT OR Apache-2.0 |
| core-graphics-types | 0.2.0 | MIT OR Apache-2.0 |
| core-text | 21.0.0 | MIT OR Apache-2.0 |
| core_detect | 1.0.0 | MIT/Apache-2.0 |
| core_maths | 0.1.1 | MIT |
| cosmic-text | 0.19.0 | MIT OR Apache-2.0 |
| cpubits | 0.1.1 | MIT OR Apache-2.0 |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 |
| crc32fast | 1.5.2 | MIT OR Apache-2.0 |
| crossbeam-deque | 0.8.8 | MIT OR Apache-2.0 |
| crossbeam-epoch | 0.9.21 | MIT OR Apache-2.0 |
| crossbeam-queue | 0.3.14 | MIT OR Apache-2.0 |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 |
| crunchy | 0.2.4 | MIT |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 |
| ctor | 1.0.14 | Apache-2.0 OR MIT |
| ctutils | 0.4.8 | Apache-2.0 OR MIT |
| curve25519-dalek | 4.1.3 | BSD-3-Clause |
| curve25519-dalek-derive | 0.1.1 | MIT/Apache-2.0 |
| darling | 0.24.1 | MIT |
| darling_core | 0.24.1 | MIT |
| darling_macro | 0.24.1 | MIT |
| data-url | 0.3.2 | MIT OR Apache-2.0 |
| der | 0.7.10 | Apache-2.0 OR MIT |
| deranged | 0.5.9 | MIT OR Apache-2.0 |
| derive_more | 2.1.1 | MIT |
| derive_more-impl | 2.1.1 | MIT |
| dhat | 0.3.3 | MIT OR Apache-2.0 |
| digest | 0.10.7 | MIT OR Apache-2.0 |
| digest | 0.11.3 | MIT OR Apache-2.0 |
| dirs | 6.0.0 | MIT OR Apache-2.0 |
| dirs | 7.0.0 | MIT OR Apache-2.0 |
| dirs-sys | 0.5.0 | MIT OR Apache-2.0 |
| dispatch2 | 0.3.1 | Zlib OR Apache-2.0 OR MIT |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 |
| dlib | 0.5.3 | MIT |
| document-features | 0.2.12 | MIT OR Apache-2.0 |
| downcast-rs | 1.2.1 | MIT/Apache-2.0 |
| dunce | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 |
| dwrote | 0.11.5 | MPL-2.0 |
| dyn-clone | 1.0.20 | MIT OR Apache-2.0 |
| ed25519 | 2.2.3 | Apache-2.0 OR MIT |
| ed25519-dalek | 2.2.0 | BSD-3-Clause |
| either | 1.19.0 | MIT OR Apache-2.0 |
| embed-resource | 3.0.12 | MIT |
| encoding_rs | 0.8.42 | (Apache-2.0 OR MIT) AND BSD-3-Clause |
| endi | 1.1.1 | MIT |
| enumflags2 | 0.7.12 | MIT OR Apache-2.0 |
| enumflags2_derive | 0.7.12 | MIT OR Apache-2.0 |
| enumn | 0.1.14 | MIT OR Apache-2.0 |
| env_filter | 0.1.4 | MIT OR Apache-2.0 |
| equator | 0.4.2 | MIT |
| equator-macro | 0.4.2 | MIT |
| equivalent | 1.0.3 | Apache-2.0 OR MIT |
| errno | 0.3.14 | MIT OR Apache-2.0 |
| etagere | 0.2.15 | MIT/Apache-2.0 |
| euclid | 0.22.14 | MIT OR Apache-2.0 |
| event-listener | 5.4.2 | Apache-2.0 OR MIT |
| event-listener-strategy | 0.5.4 | Apache-2.0 OR MIT |
| exr | 1.74.2 | BSD-3-Clause |
| fallible-iterator | 0.3.0 | MIT/Apache-2.0 |
| fallible-streaming-iterator | 0.1.9 | MIT/Apache-2.0 |
| fastrand | 2.5.0 | Apache-2.0 OR MIT |
| fax | 0.2.7 | MIT |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 |
| fiat-crypto | 0.2.9 | MIT OR Apache-2.0 OR BSD-1-Clause |
| filedescriptor | 0.8.3 | MIT |
| find-msvc-tools | 0.1.15 | MIT OR Apache-2.0 |
| fixedbitset | 0.5.9 | MIT OR Apache-2.0 |
| flate2 | 1.1.10 | MIT OR Apache-2.0 |
| float-cmp | 0.9.0 | MIT |
| float-ord | 0.3.2 | MIT / Apache-2.0 |
| flume | 0.12.0 | Apache-2.0/MIT |
| fnv | 1.0.7 | Apache-2.0 / MIT |
| foldhash | 0.1.5 | Zlib |
| foldhash | 0.2.0 | Zlib |
| font-types | 0.11.3 | MIT OR Apache-2.0 |
| font-types | 0.12.7 | MIT OR Apache-2.0 |
| fontconfig-parser | 0.5.8 | MIT |
| fontdb | 0.23.0 | MIT |
| fontdb | 0.24.0 | MIT |
| foreign-types | 0.5.0 | MIT/Apache-2.0 |
| foreign-types-macros | 0.2.4 | MIT/Apache-2.0 |
| foreign-types-shared | 0.3.1 | MIT/Apache-2.0 |
| form_urlencoded | 1.2.3 | MIT OR Apache-2.0 |
| freetype-sys | 0.20.1 | MIT |
| futf | 0.1.5 | MIT / Apache-2.0 |
| futures | 0.3.34 | MIT OR Apache-2.0 |
| futures-channel | 0.3.34 | MIT OR Apache-2.0 |
| futures-concurrency | 7.7.1 | MIT OR Apache-2.0 |
| futures-core | 0.3.34 | MIT OR Apache-2.0 |
| futures-executor | 0.3.34 | MIT OR Apache-2.0 |
| futures-io | 0.3.34 | MIT OR Apache-2.0 |
| futures-lite | 2.6.1 | Apache-2.0 OR MIT |
| futures-macro | 0.3.34 | MIT OR Apache-2.0 |
| futures-sink | 0.3.34 | MIT OR Apache-2.0 |
| futures-task | 0.3.34 | MIT OR Apache-2.0 |
| futures-timer | 3.0.4 | MIT/Apache-2.0 |
| futures-util | 0.3.34 | MIT OR Apache-2.0 |
| generic-array | 0.14.7 | MIT |
| gethostname | 1.1.0 | Apache-2.0 |
| getrandom | 0.2.17 | MIT OR Apache-2.0 |
| getrandom | 0.3.4 | MIT OR Apache-2.0 |
| getrandom | 0.4.3 | MIT OR Apache-2.0 |
| gif | 0.14.2 | MIT OR Apache-2.0 |
| gimli | 0.34.0 | MIT OR Apache-2.0 |
| git2 | 0.21.0 | MIT OR Apache-2.0 |
| gl_generator | 0.14.0 | Apache-2.0 |
| glob | 0.3.4 | MIT OR Apache-2.0 |
| gloo-timers | 0.4.1 | MIT OR Apache-2.0 |
| glow | 0.18.0 | MIT OR Apache-2.0 OR Zlib |
| glutin_wgl_sys | 0.6.1 | Apache-2.0 |
| gpu-allocator | 0.28.0 | MIT OR Apache-2.0 |
| gpui | 0.3.0 | Apache-2.0 |
| gpui-macros | 0.3.0 | Apache-2.0 |
| gpui_derive_refineable | 0.3.0 | Apache-2.0 |
| gpui_http_client | 0.3.0 | Apache-2.0 |
| gpui_platform | 0.3.0 | Apache-2.0 |
| gpui_platform_android | 0.1.0 | Apache-2.0 |
| gpui_platform_apple | 0.3.0 | Apache-2.0 |
| gpui_platform_ios | 0.3.0 | Apache-2.0 |
| gpui_platform_linux | 0.3.0 | Apache-2.0 |
| gpui_platform_macos | 0.3.0 | Apache-2.0 |
| gpui_platform_web | 0.3.0 | Apache-2.0 |
| gpui_platform_windows | 0.3.0 | Apache-2.0 |
| gpui_refineable | 0.3.0 | Apache-2.0 |
| gpui_renderer_d3d11 | 0.3.0 | Apache-2.0 |
| gpui_renderer_wgpu | 0.3.0 | Apache-2.0 |
| gpui_scheduler | 0.3.0 | Apache-2.0 |
| gpui_shared_string | 0.3.0 | Apache-2.0 |
| gpui_sum_tree | 0.3.0 | Apache-2.0 |
| gpui_util | 0.3.0 | Apache-2.0 |
| h2 | 0.4.21 | MIT |
| half | 2.7.1 | MIT OR Apache-2.0 |
| harfrust | 0.5.2 | MIT |
| harfrust | 0.12.0 | MIT |
| hash32 | 0.3.1 | MIT OR Apache-2.0 |
| hashbrown | 0.14.5 | MIT OR Apache-2.0 |
| hashbrown | 0.15.5 | MIT OR Apache-2.0 |
| hashbrown | 0.16.1 | MIT OR Apache-2.0 |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 |
| hashlink | 0.12.2 | MIT OR Apache-2.0 |
| heapless | 0.9.4 | MIT OR Apache-2.0 |
| heck | 0.4.1 | MIT OR Apache-2.0 |
| heck | 0.5.0 | MIT OR Apache-2.0 |
| hermit-abi | 0.5.3 | MIT OR Apache-2.0 |
| hex | 0.4.3 | MIT OR Apache-2.0 |
| hkdf | 0.12.4 | MIT OR Apache-2.0 |
| hkdf | 0.13.0 | MIT OR Apache-2.0 |
| hmac | 0.12.1 | MIT OR Apache-2.0 |
| hmac | 0.13.0 | MIT OR Apache-2.0 |
| html5ever | 0.27.0 | MIT OR Apache-2.0 |
| http | 1.5.0 | MIT OR Apache-2.0 |
| http-body | 1.1.0 | MIT |
| http-body-util | 0.1.5 | MIT |
| httparse | 1.10.1 | MIT OR Apache-2.0 |
| httpdate | 1.0.3 | MIT OR Apache-2.0 |
| hybrid-array | 0.4.15 | MIT OR Apache-2.0 |
| hyper | 1.13.0 | MIT |
| hyper-rustls | 0.27.10 | Apache-2.0 OR ISC OR MIT |
| hyper-util | 0.1.21 | MIT |
| icu_collections | 2.4.0 | Unicode-3.0 |
| icu_locale_core | 2.4.0 | Unicode-3.0 |
| icu_locale_fallback | 2.4.0 | Unicode-3.0 |
| icu_locale_fallback_data | 2.4.0 | Unicode-3.0 |
| icu_normalizer | 2.4.0 | Unicode-3.0 |
| icu_normalizer_data | 2.4.0 | Unicode-3.0 |
| icu_properties | 2.4.0 | Unicode-3.0 |
| icu_properties_data | 2.4.0 | Unicode-3.0 |
| icu_provider | 2.4.0 | Unicode-3.0 |
| icu_segmenter | 2.4.0 | Unicode-3.0 |
| icu_segmenter_data | 2.4.0 | Unicode-3.0 |
| ident_case | 1.0.1 | MIT/Apache-2.0 |
| idna | 1.1.0 | MIT OR Apache-2.0 |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT |
| image | 0.25.10 | MIT OR Apache-2.0 |
| image-webp | 0.2.4 | MIT OR Apache-2.0 |
| imagesize | 0.13.0 | MIT |
| imagesize | 0.15.0 | MIT |
| imgref | 1.12.3 | CC0-1.0 OR Apache-2.0 |
| indexmap | 2.14.2 | Apache-2.0 OR MIT |
| inotify | 0.11.5 | ISC |
| inotify-sys | 0.1.8 | ISC |
| inout | 0.2.6 | MIT OR Apache-2.0 |
| interpolate_name | 0.2.4 | MIT |
| inventory | 0.3.25 | MIT OR Apache-2.0 |
| ipnet | 2.12.3 | MIT OR Apache-2.0 |
| is-docker | 0.2.0 | MIT |
| is-wsl | 0.4.0 | MIT |
| itertools | 0.14.0 | MIT OR Apache-2.0 |
| itoa | 1.0.18 | MIT OR Apache-2.0 |
| jiff | 0.2.46 | Unlicense OR MIT |
| jiff-core | 0.1.8 | Unlicense OR MIT |
| jiff-static | 0.2.46 | Unlicense OR MIT |
| jiff-tzdb | 0.1.10 | Unlicense OR MIT |
| jiff-tzdb-platform | 0.1.3 | Unlicense OR MIT |
| jni | 0.21.1 | MIT/Apache-2.0 |
| jni | 0.22.4 | MIT OR Apache-2.0 |
| jni-macros | 0.22.4 | MIT OR Apache-2.0 |
| jni-sys | 0.3.1 | MIT OR Apache-2.0 |
| jni-sys | 0.4.1 | MIT OR Apache-2.0 |
| jni-sys-macros | 0.4.1 | MIT OR Apache-2.0 |
| jobserver | 0.1.35 | MIT OR Apache-2.0 |
| jpeg-decoder | 0.3.2 | MIT OR Apache-2.0 |
| js-sys | 0.3.107 | MIT OR Apache-2.0 |
| katex-rs | 0.3.0 | MIT |
| keyring-core | 1.1.0 | MIT OR Apache-2.0 |
| khronos-egl | 6.0.0 | MIT/Apache-2.0 |
| khronos_api | 3.1.0 | Apache-2.0 |
| kqueue | 1.2.1 | MIT |
| kqueue-sys | 1.1.2 | MIT |
| kurbo | 0.11.3 | Apache-2.0 OR MIT |
| kurbo | 0.13.1 | Apache-2.0 OR MIT |
| lazy_static | 1.5.1 | MIT OR Apache-2.0 |
| lazycell | 1.3.0 | MIT/Apache-2.0 |
| lebe | 0.5.3 | BSD-3-Clause |
| libc | 0.2.191 | MIT OR Apache-2.0 |
| libfuzzer-sys | 0.4.13 | (MIT OR Apache-2.0) AND NCSA |
| libgit2-sys | 0.18.8+1.9.7 | MIT OR Apache-2.0 |
| libloading | 0.8.9 | ISC |
| libm | 0.2.16 | MIT |
| libredox | 0.1.25 | MIT |
| libsqlite3-sys | 0.40.0 | MIT |
| libssh2-sys | 0.3.4 | MIT OR Apache-2.0 |
| libz-sys | 1.1.33 | MIT OR Apache-2.0 |
| linebender_resource_handle | 0.1.1 | Apache-2.0 OR MIT |
| link-section | 0.19.4 | Apache-2.0 OR MIT |
| linktime-proc-macro | 0.2.3 | Apache-2.0 OR MIT |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| litemap | 0.8.3 | Unicode-3.0 |
| litrs | 1.0.1 | MIT OR Apache-2.0 |
| lock_api | 0.4.14 | MIT OR Apache-2.0 |
| log | 0.4.34 | MIT OR Apache-2.0 |
| loop9 | 0.1.5 | MIT |
| lyon_geom | 1.0.19 | MIT OR Apache-2.0 |
| lyon_path | 1.0.19 | MIT OR Apache-2.0 |
| mac | 0.1.1 | MIT/Apache-2.0 |
| mac-notification-sys | 0.6.15 | MIT/Apache-2.0 |
| mach2 | 0.6.0 | BSD-2-Clause OR MIT OR Apache-2.0 |
| mach2 | 0.7.0 | BSD-2-Clause OR MIT OR Apache-2.0 |
| macro_rules_attribute | 0.2.3 | Apache-2.0 OR MIT OR Zlib |
| macro_rules_attribute-proc_macro | 0.2.3 | Apache-2.0 OR MIT OR Zlib |
| malloc_buf | 0.0.6 | MIT |
| markup5ever | 0.12.1 | MIT OR Apache-2.0 |
| markup5ever_rcdom | 0.3.0 | MIT OR Apache-2.0 |
| matchit | 0.8.4 | MIT AND BSD-3-Clause |
| maybe-rayon | 0.1.1 | MIT |
| md-5 | 0.11.0 | MIT OR Apache-2.0 |
| memchr | 2.8.3 | Unlicense OR MIT |
| memmap2 | 0.9.11 | MIT OR Apache-2.0 |
| memoffset | 0.9.1 | MIT |
| mime | 0.3.18 | MIT OR Apache-2.0 |
| mime_guess | 2.0.5 | MIT |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 |
| mintex | 0.1.4 | Apache-2.0 |
| mio | 1.2.5 | MIT |
| moxcms | 0.8.1 | BSD-3-Clause OR Apache-2.0 |
| multiversion_no_op | 1.0.0 | Apache-2.0 OR MIT |
| naga | 31.0.1 | MIT OR Apache-2.0 |
| naga-types | 31.0.1 | MIT OR Apache-2.0 |
| ndk | 0.9.0 | MIT OR Apache-2.0 |
| ndk-context | 0.1.1 | MIT OR Apache-2.0 |
| ndk-sys | 0.6.0+11769913 | MIT OR Apache-2.0 |
| new_debug_unreachable | 1.0.6 | MIT |
| nix | 0.31.4 | MIT |
| no_std_io2 | 0.9.4 | Apache-2.0 OR MIT |
| nom | 8.0.0 | MIT |
| noop_proc_macro | 0.3.0 | MIT |
| notify | 9.0.0 | CC0-1.0 |
| notify-debouncer-mini | 0.8.0 | MIT OR Apache-2.0 |
| notify-rust | 4.19.0 | MIT OR Apache-2.0 |
| notify-types | 2.3.1 | MIT OR Apache-2.0 |
| ntapi | 0.4.3 | Apache-2.0 OR MIT |
| num | 0.4.3 | MIT OR Apache-2.0 |
| num-bigint | 0.4.8 | MIT OR Apache-2.0 |
| num-bigint-dig | 0.9.1 | MIT/Apache-2.0 |
| num-complex | 0.4.6 | MIT OR Apache-2.0 |
| num-conv | 0.2.2 | MIT OR Apache-2.0 |
| num-derive | 0.4.2 | MIT OR Apache-2.0 |
| num-integer | 0.1.47 | MIT OR Apache-2.0 |
| num-iter | 0.1.46 | MIT OR Apache-2.0 |
| num-rational | 0.4.2 | MIT OR Apache-2.0 |
| num-traits | 0.2.19 | MIT OR Apache-2.0 |
| num_cpus | 1.17.0 | MIT OR Apache-2.0 |
| num_enum | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 |
| num_enum_derive | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 |
| objc | 0.2.7 | MIT |
| objc-sys | 0.3.5 | MIT |
| objc2 | 0.5.3 | MIT |
| objc2 | 0.6.5 | MIT |
| objc2-app-kit | 0.2.2 | MIT |
| objc2-app-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-data | 0.2.2 | MIT |
| objc2-core-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-graphics | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-image | 0.2.2 | MIT |
| objc2-core-services | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-text | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-video | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-encode | 4.1.0 | MIT |
| objc2-foundation | 0.2.2 | MIT |
| objc2-foundation | 0.3.2 | MIT |
| objc2-io-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-io-surface | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-metal | 0.2.2 | MIT |
| objc2-metal | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-quartz-core | 0.2.2 | MIT |
| objc2-quartz-core | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-security | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-ui-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-uniform-type-identifiers | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-user-notifications | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| object | 0.40.0 | Apache-2.0 OR MIT |
| once_cell | 1.21.4 | MIT OR Apache-2.0 |
| oo7 | 0.7.3 | MIT |
| open | 5.4.4 | MIT |
| openssl-probe | 0.1.6 | MIT/Apache-2.0 |
| openssl-probe | 0.2.2 | MIT OR Apache-2.0 |
| openssl-src | 300.6.1+3.6.3 | MIT/Apache-2.0 |
| openssl-sys | 0.9.118 | MIT |
| option-ext | 0.2.0 | MPL-2.0 |
| ordered-float | 5.5.1 | MIT |
| ordered-stream | 0.2.0 | MIT OR Apache-2.0 |
| parking | 2.2.1 | Apache-2.0 OR MIT |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 |
| password-hash | 0.6.1 | MIT OR Apache-2.0 |
| paste | 1.0.15 | MIT OR Apache-2.0 |
| pastey | 0.1.1 | MIT OR Apache-2.0 |
| pastey | 0.2.3 | MIT OR Apache-2.0 |
| pathfinder_geometry | 0.5.1 | MIT/Apache-2.0 |
| pathfinder_simd | 0.5.6 | MIT OR Apache-2.0 |
| pbkdf2 | 0.13.0 | MIT OR Apache-2.0 |
| pele-rs | 0.6.0 | MIT OR Apache-2.0 OR BSD-3-Clause OR 0BSD |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 |
| petgraph | 0.8.3 | MIT OR Apache-2.0 |
| phc | 0.6.1 | Apache-2.0 OR MIT |
| phf | 0.11.3 | MIT |
| phf | 0.14.0 | MIT |
| phf_codegen | 0.11.3 | MIT |
| phf_codegen | 0.14.0 | MIT |
| phf_generator | 0.11.3 | MIT |
| phf_generator | 0.14.0 | MIT |
| phf_macros | 0.14.0 | MIT |
| phf_shared | 0.11.3 | MIT |
| phf_shared | 0.14.0 | MIT |
| pico-args | 0.5.0 | MIT |
| pin-project | 1.1.13 | Apache-2.0 OR MIT |
| pin-project-internal | 1.1.13 | Apache-2.0 OR MIT |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT |
| piper | 0.2.5 | MIT OR Apache-2.0 |
| pkcs8 | 0.10.2 | Apache-2.0 OR MIT |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 |
| plist | 1.10.5 | MIT |
| png | 0.17.16 | MIT OR Apache-2.0 |
| png | 0.18.1 | MIT OR Apache-2.0 |
| polling | 3.11.0 | Apache-2.0 OR MIT |
| pollster | 0.2.5 | Apache-2.0/MIT |
| pollster | 0.4.0 | Apache-2.0/MIT |
| poly1305 | 0.9.1 | Apache-2.0 OR MIT |
| polycool | 0.4.0 | MIT OR Apache-2.0 |
| portable-atomic | 1.15.0 | Apache-2.0 OR MIT |
| portable-atomic-util | 0.2.8 | Apache-2.0 OR MIT |
| postage | 0.5.0 | MIT |
| potential_utf | 0.1.6 | Unicode-3.0 |
| powerfmt | 0.2.1 | MIT OR Apache-2.0 |
| ppv-lite86 | 0.2.21 | MIT OR Apache-2.0 |
| precomputed-hash | 0.1.1 | MIT |
| presser | 0.3.1 | MIT OR Apache-2.0 |
| prettyplease | 0.3.0 | MIT OR Apache-2.0 |
| proc-macro-crate | 3.5.0 | MIT OR Apache-2.0 |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 |
| profiling | 1.0.18 | MIT OR Apache-2.0 |
| profiling-procmacros | 1.0.18 | MIT OR Apache-2.0 |
| proptest | 1.12.0 | MIT OR Apache-2.0 |
| proptest-macro | 0.6.0 | MIT OR Apache-2.0 |
| pulldown-cmark | 0.13.6 | MIT |
| pulp | 0.22.3 | MIT |
| pulp-wasm-simd-flag | 0.1.1 | MIT |
| pxfm | 0.1.30 | BSD-3-Clause OR Apache-2.0 |
| qoi | 0.4.1 | MIT/Apache-2.0 |
| quick-error | 1.2.3 | MIT/Apache-2.0 |
| quick-error | 2.0.1 | MIT/Apache-2.0 |
| quick-xml | 0.41.0 | MIT |
| quick-xml | 0.42.0 | MIT |
| quote | 1.0.47 | MIT OR Apache-2.0 |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| r-efi | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| rand | 0.8.8 | MIT OR Apache-2.0 |
| rand | 0.9.5 | MIT OR Apache-2.0 |
| rand | 0.10.4 | MIT OR Apache-2.0 |
| rand_chacha | 0.3.1 | MIT OR Apache-2.0 |
| rand_chacha | 0.9.0 | MIT OR Apache-2.0 |
| rand_core | 0.6.4 | MIT OR Apache-2.0 |
| rand_core | 0.9.5 | MIT OR Apache-2.0 |
| rand_core | 0.10.1 | MIT OR Apache-2.0 |
| rand_xorshift | 0.5.0 | MIT OR Apache-2.0 |
| range-alloc | 0.1.5 | MIT OR Apache-2.0 |
| rangemap | 1.8.0 | MIT/Apache-2.0 |
| rapidhash | 4.5.1 | MIT OR Apache-2.0 |
| rav1e | 0.8.1 | BSD-2-Clause |
| ravif | 0.13.0 | BSD-3-Clause |
| raw-cpuid | 11.6.0 | MIT |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib |
| raw-window-metal | 1.1.0 | MIT OR Apache-2.0 |
| rayon | 1.12.0 | MIT OR Apache-2.0 |
| rayon-core | 1.13.0 | MIT OR Apache-2.0 |
| read-fonts | 0.37.0 | MIT OR Apache-2.0 |
| read-fonts | 0.41.0 | MIT OR Apache-2.0 |
| reborrow | 0.5.5 | MIT |
| redox_syscall | 0.5.18 | MIT |
| redox_users | 0.5.3 | MIT |
| ref-cast | 1.0.27 | MIT OR Apache-2.0 |
| ref-cast-impl | 1.0.27 | MIT OR Apache-2.0 |
| regex | 1.13.1 | MIT OR Apache-2.0 |
| regex-automata | 0.4.18 | MIT OR Apache-2.0 |
| regex-syntax | 0.8.11 | MIT OR Apache-2.0 |
| relative-path | 2.0.3 | MIT OR Apache-2.0 |
| renderdoc-sys | 1.1.0 | MIT OR Apache-2.0 |
| reqwest | 0.13.5 | MIT OR Apache-2.0 |
| resvg | 0.45.1 | Apache-2.0 OR MIT |
| resvg | 0.49.0 | Apache-2.0 OR MIT |
| rgb | 0.8.53 | MIT |
| rig-core | 0.47.2 | MIT |
| rig-http | 0.47.2 | MIT |
| rig-reqwest | 0.47.2 | MIT |
| ring | 0.17.14 | Apache-2.0 AND ISC |
| roxmltree | 0.20.0 | MIT OR Apache-2.0 |
| roxmltree | 0.21.2 | MIT OR Apache-2.0 |
| rquickjs | 0.14.0 | MIT |
| rquickjs-core | 0.14.0 | MIT |
| rquickjs-sys | 0.14.0 | MIT |
| rsqlite-vfs | 0.2.0 | MIT |
| rusqlite | 0.43.0 | MIT |
| rustc-demangle | 0.1.28 | MIT/Apache-2.0 |
| rustc-hash | 1.1.0 | Apache-2.0/MIT |
| rustc-hash | 2.1.3 | Apache-2.0 OR MIT |
| rustc_version | 0.4.1 | MIT OR Apache-2.0 |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| rustls | 0.23.48 | Apache-2.0 OR ISC OR MIT |
| rustls-native-certs | 0.8.5 | Apache-2.0 OR ISC OR MIT |
| rustls-pki-types | 1.16.0 | MIT OR Apache-2.0 |
| rustls-platform-verifier | 0.7.1 | MIT OR Apache-2.0 |
| rustls-platform-verifier-android | 0.2.0 | MIT OR Apache-2.0 |
| rustls-webpki | 0.103.17 | ISC |
| rustversion | 1.0.23 | MIT OR Apache-2.0 |
| rusty-fork | 0.3.1 | MIT/Apache-2.0 |
| rustybuzz | 0.20.1 | MIT |
| ryu | 1.0.23 | Apache-2.0 OR BSL-1.0 |
| same-file | 1.0.6 | Unlicense/MIT |
| schannel | 0.1.30 | MIT |
| schemars | 1.2.3 | MIT |
| schemars_derive | 1.2.3 | MIT |
| scoped-tls | 1.0.1 | MIT/Apache-2.0 |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 |
| seahash | 4.1.0 | MIT |
| secrecy | 0.10.3 | Apache-2.0 OR MIT |
| secret-service | 5.2.0 | MIT OR Apache-2.0 |
| security-framework | 3.7.0 | MIT OR Apache-2.0 |
| security-framework-sys | 2.17.0 | MIT OR Apache-2.0 |
| self_cell | 1.3.0 | Apache-2.0 OR GPL-2.0-only |
| semver | 1.0.28 | MIT OR Apache-2.0 |
| send_wrapper | 0.6.0 | MIT/Apache-2.0 |
| serde | 1.0.229 | MIT OR Apache-2.0 |
| serde_bytes | 0.11.19 | MIT OR Apache-2.0 |
| serde_core | 1.0.229 | MIT OR Apache-2.0 |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 |
| serde_derive_internals | 0.30.0 | MIT OR Apache-2.0 |
| serde_json | 1.0.154 | MIT OR Apache-2.0 |
| serde_path_to_error | 0.1.20 | MIT OR Apache-2.0 |
| serde_repr | 0.1.21 | MIT OR Apache-2.0 |
| serde_spanned | 0.6.9 | MIT OR Apache-2.0 |
| serde_spanned | 1.1.2 | MIT OR Apache-2.0 |
| serde_urlencoded | 0.7.1 | MIT/Apache-2.0 |
| sha1_smol | 1.0.1 | BSD-3-Clause |
| sha2 | 0.10.9 | MIT OR Apache-2.0 |
| sha2 | 0.11.3 | MIT OR Apache-2.0 |
| shlex | 2.0.1 | MIT OR Apache-2.0 |
| signal-hook-registry | 1.4.8 | MIT OR Apache-2.0 |
| signature | 2.2.0 | Apache-2.0 OR MIT |
| simd-adler32 | 0.3.10 | MIT |
| simd_cesu8 | 1.2.0 | Apache-2.0 OR MIT |
| simd_helpers | 0.1.0 | MIT |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 |
| similar | 2.7.0 | Apache-2.0 |
| simplecss | 0.2.2 | Apache-2.0 OR MIT |
| siphasher | 1.0.4 | MIT OR Apache-2.0 |
| skrifa | 0.40.0 | MIT OR Apache-2.0 |
| skrifa | 0.44.0 | MIT OR Apache-2.0 |
| slab | 0.4.12 | MIT |
| slotmap | 1.1.1 | Zlib |
| smallvec | 1.16.3 | MIT OR Apache-2.0 |
| smol | 2.0.2 | Apache-2.0 OR MIT |
| smol_str | 0.3.7 | MIT OR Apache-2.0 |
| socket2 | 0.6.5 | MIT OR Apache-2.0 |
| spake2 | 0.4.0 | MIT OR Apache-2.0 |
| spin | 0.9.9 | MIT |
| spin | 0.10.1 | MIT |
| spirv | 0.4.0+sdk-1.4.341.0 | Apache-2.0 |
| spki | 0.7.3 | Apache-2.0 OR MIT |
| sqlite-wasm-rs | 0.6.3 | MIT |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 |
| starship-battery | 0.12.0 | ISC |
| static_assertions | 1.1.0 | MIT OR Apache-2.0 |
| strict-num | 0.1.1 | MIT |
| string_cache | 0.8.9 | MIT OR Apache-2.0 |
| string_cache_codegen | 0.5.4 | MIT OR Apache-2.0 |
| strsim | 0.11.1 | MIT |
| strum | 0.28.0 | MIT |
| strum_macros | 0.28.0 | MIT |
| subtle | 2.6.1 | BSD-3-Clause |
| svg_fmt | 0.4.5 | MIT/Apache-2.0 |
| svgtypes | 0.15.3 | Apache-2.0 OR MIT |
| svgtypes | 0.16.2 | Apache-2.0 OR MIT |
| swash | 0.2.10 | Apache-2.0 OR MIT |
| syn | 2.0.119 | MIT OR Apache-2.0 |
| syn | 3.0.9 | MIT OR Apache-2.0 |
| sync_wrapper | 1.0.2 | Apache-2.0 |
| synstructure | 0.14.0 | MIT |
| sys-locale | 0.3.2 | MIT OR Apache-2.0 |
| sysinfo | 0.31.4 | MIT |
| system-configuration | 0.7.0 | MIT OR Apache-2.0 |
| system-configuration-sys | 0.6.0 | MIT OR Apache-2.0 |
| taffy | 0.16.1 | MIT |
| tauri-winrt-notification | 0.8.1 | MIT OR Apache-2.0 |
| tempfile | 3.27.0 | MIT OR Apache-2.0 |
| tendril | 0.4.3 | MIT/Apache-2.0 |
| termcolor | 1.4.1 | Unlicense OR MIT |
| thiserror | 1.0.69 | MIT OR Apache-2.0 |
| thiserror | 2.0.21 | MIT OR Apache-2.0 |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 |
| thousands | 0.2.0 | MIT/Apache-2.0 |
| tiff | 0.11.3 | MIT |
| time | 0.3.55 | MIT OR Apache-2.0 |
| time-core | 0.1.9 | MIT OR Apache-2.0 |
| time-macros | 0.2.32 | MIT OR Apache-2.0 |
| tiny-keccak | 2.0.2 | CC0-1.0 |
| tiny-skia | 0.11.4 | BSD-3-Clause |
| tiny-skia | 0.12.0 | BSD-3-Clause |
| tiny-skia-path | 0.11.4 | BSD-3-Clause |
| tiny-skia-path | 0.12.0 | BSD-3-Clause |
| tinystr | 0.8.5 | Unicode-3.0 |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT |
| tokio | 1.53.3 | MIT |
| tokio-macros | 2.7.2 | MIT |
| tokio-rustls | 0.26.6 | MIT OR Apache-2.0 |
| tokio-util | 0.7.20 | MIT |
| toml | 0.8.23 | MIT OR Apache-2.0 |
| toml | 1.1.8+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_datetime | 0.6.11 | MIT OR Apache-2.0 |
| toml_datetime | 1.1.2+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_edit | 0.22.27 | MIT OR Apache-2.0 |
| toml_edit | 0.25.17+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_parser | 1.1.5+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_write | 0.1.2 | MIT OR Apache-2.0 |
| toml_writer | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 |
| tower | 0.5.3 | MIT |
| tower-http | 0.6.11 | MIT |
| tower-layer | 0.3.3 | MIT |
| tower-service | 0.3.3 | MIT |
| tracing | 0.1.44 | MIT |
| tracing-attributes | 0.1.31 | MIT |
| tracing-core | 0.1.36 | MIT |
| try-lock | 0.2.5 | MIT |
| ttf-parser | 0.25.1 | MIT OR Apache-2.0 |
| typenum | 1.20.1 | MIT OR Apache-2.0 |
| uds_windows | 1.2.1 | MIT |
| unarray | 0.1.4 | MIT OR Apache-2.0 |
| unicase | 2.10.0 | MIT OR Apache-2.0 |
| unicode-bidi | 0.3.18 | MIT OR Apache-2.0 |
| unicode-bidi-mirroring | 0.4.0 | MIT/Apache-2.0 |
| unicode-ccc | 0.4.0 | MIT/Apache-2.0 |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-linebreak | 0.1.5 | Apache-2.0 |
| unicode-normalization | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-properties | 0.1.3 | MIT/Apache-2.0 |
| unicode-script | 0.5.8 | MIT OR Apache-2.0 |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 |
| unicode-vo | 0.1.0 | MIT/Apache-2.0 |
| unicode-width | 0.2.3 | MIT OR Apache-2.0 |
| universal-hash | 0.6.1 | MIT OR Apache-2.0 |
| untrusted | 0.9.0 | ISC |
| uom | 0.38.0 | Apache-2.0 OR MIT |
| ureq | 3.5.2 | MIT OR Apache-2.0 |
| ureq-proto | 0.7.1 | MIT OR Apache-2.0 |
| url | 2.5.9 | MIT OR Apache-2.0 |
| usvg | 0.45.1 | Apache-2.0 OR MIT |
| usvg | 0.49.0 | Apache-2.0 OR MIT |
| utf-8 | 0.7.6 | MIT OR Apache-2.0 |
| utf8-zero | 0.8.1 | MIT OR Apache-2.0 |
| utf8_iter | 1.0.4 | Apache-2.0 OR MIT |
| uuid | 1.28.0 | Apache-2.0 OR MIT |
| v_frame | 0.3.9 | BSD-2-Clause |
| vcpkg | 0.2.15 | MIT/Apache-2.0 |
| version_check | 0.9.5 | MIT/Apache-2.0 |
| vswhom | 0.1.0 | MIT |
| vswhom-sys | 0.1.3 | MIT |
| wait-timeout | 0.2.1 | MIT/Apache-2.0 |
| waker-fn | 1.2.0 | Apache-2.0 OR MIT |
| walkdir | 2.5.0 | Unlicense/MIT |
| want | 0.3.2 | MIT |
| wasi | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| wasip2 | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| wasm-bindgen | 0.2.130 | MIT OR Apache-2.0 |
| wasm-bindgen-futures | 0.4.80 | MIT OR Apache-2.0 |
| wasm-bindgen-macro | 0.2.130 | MIT OR Apache-2.0 |
| wasm-bindgen-macro-support | 0.2.130 | MIT OR Apache-2.0 |
| wasm-bindgen-shared | 0.2.130 | MIT OR Apache-2.0 |
| wasm-streams | 0.5.0 | MIT OR Apache-2.0 |
| wasm_thread | 0.3.3 | Apache-2.0 OR MIT |
| wayland-backend | 0.3.17 | MIT |
| wayland-client | 0.31.15 | MIT |
| wayland-cursor | 0.31.14 | MIT |
| wayland-protocols | 0.32.13 | MIT |
| wayland-protocols-plasma | 0.3.12 | MIT |
| wayland-protocols-wlr | 0.3.12 | MIT |
| wayland-scanner | 0.31.11 | MIT |
| wayland-sys | 0.31.11 | MIT |
| web-sys | 0.3.107 | MIT OR Apache-2.0 |
| web-time | 1.1.0 | MIT OR Apache-2.0 |
| webpki-root-certs | 1.0.12 | CDLA-Permissive-2.0 |
| webpki-roots | 1.0.12 | CDLA-Permissive-2.0 |
| webview2-com | 0.38.2 | MIT |
| webview2-com-macros | 0.8.1 | MIT |
| webview2-com-sys | 0.38.2 | MIT |
| weezl | 0.1.12 | MIT OR Apache-2.0 |
| wgpu | 31.0.1 | MIT OR Apache-2.0 |
| wgpu-core | 31.0.1 | MIT OR Apache-2.0 |
| wgpu-core-deps-apple | 31.0.1 | MIT OR Apache-2.0 |
| wgpu-core-deps-emscripten | 31.0.1 | MIT OR Apache-2.0 |
| wgpu-core-deps-linux-android-bsd | 31.0.1 | MIT OR Apache-2.0 |
| wgpu-core-deps-wasm | 31.0.1 | MIT OR Apache-2.0 |
| wgpu-core-deps-windows | 31.0.1 | MIT OR Apache-2.0 |
| wgpu-hal | 31.0.1 | MIT OR Apache-2.0 |
| wgpu-naga-bridge | 31.0.1 | MIT OR Apache-2.0 |
| wgpu-sync | 31.0.1 | MIT OR Apache-2.0 |
| wgpu-types | 31.0.1 | MIT OR Apache-2.0 |
| which | 8.0.6 | MIT |
| winapi | 0.3.9 | MIT/Apache-2.0 |
| winapi-i686-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 |
| winapi-util | 0.1.11 | Unlicense OR MIT |
| winapi-x86_64-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 |
| windows | 0.57.0 | MIT OR Apache-2.0 |
| windows | 0.61.3 | MIT OR Apache-2.0 |
| windows | 0.62.2 | MIT OR Apache-2.0 |
| windows-capture | 1.5.0 | MIT |
| windows-collections | 0.2.0 | MIT OR Apache-2.0 |
| windows-collections | 0.3.2 | MIT OR Apache-2.0 |
| windows-core | 0.57.0 | MIT OR Apache-2.0 |
| windows-core | 0.61.2 | MIT OR Apache-2.0 |
| windows-core | 0.62.2 | MIT OR Apache-2.0 |
| windows-future | 0.2.1 | MIT OR Apache-2.0 |
| windows-future | 0.3.2 | MIT OR Apache-2.0 |
| windows-implement | 0.57.0 | MIT OR Apache-2.0 |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 |
| windows-interface | 0.57.0 | MIT OR Apache-2.0 |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 |
| windows-link | 0.1.3 | MIT OR Apache-2.0 |
| windows-link | 0.2.1 | MIT OR Apache-2.0 |
| windows-native-keyring-store | 1.1.0 | MIT OR Apache-2.0 |
| windows-numerics | 0.2.0 | MIT OR Apache-2.0 |
| windows-numerics | 0.3.1 | MIT OR Apache-2.0 |
| windows-registry | 0.5.3 | MIT OR Apache-2.0 |
| windows-registry | 0.6.1 | MIT OR Apache-2.0 |
| windows-result | 0.1.2 | MIT OR Apache-2.0 |
| windows-result | 0.3.4 | MIT OR Apache-2.0 |
| windows-result | 0.4.1 | MIT OR Apache-2.0 |
| windows-strings | 0.4.2 | MIT OR Apache-2.0 |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 |
| windows-sys | 0.45.0 | MIT OR Apache-2.0 |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 |
| windows-targets | 0.42.2 | MIT OR Apache-2.0 |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 |
| windows-threading | 0.1.0 | MIT OR Apache-2.0 |
| windows-threading | 0.2.1 | MIT OR Apache-2.0 |
| windows-version | 0.1.7 | MIT OR Apache-2.0 |
| windows_aarch64_gnullvm | 0.42.2 | MIT OR Apache-2.0 |
| windows_aarch64_gnullvm | 0.52.6 | MIT OR Apache-2.0 |
| windows_aarch64_msvc | 0.42.2 | MIT OR Apache-2.0 |
| windows_aarch64_msvc | 0.52.6 | MIT OR Apache-2.0 |
| windows_i686_gnu | 0.42.2 | MIT OR Apache-2.0 |
| windows_i686_gnu | 0.52.6 | MIT OR Apache-2.0 |
| windows_i686_gnullvm | 0.52.6 | MIT OR Apache-2.0 |
| windows_i686_msvc | 0.42.2 | MIT OR Apache-2.0 |
| windows_i686_msvc | 0.52.6 | MIT OR Apache-2.0 |
| windows_x86_64_gnu | 0.42.2 | MIT OR Apache-2.0 |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 |
| windows_x86_64_gnullvm | 0.42.2 | MIT OR Apache-2.0 |
| windows_x86_64_gnullvm | 0.52.6 | MIT OR Apache-2.0 |
| windows_x86_64_msvc | 0.42.2 | MIT OR Apache-2.0 |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 |
| winnow | 0.7.15 | MIT |
| winnow | 1.0.4 | MIT |
| winreg | 0.56.0 | MIT |
| wio | 0.2.2 | MIT/Apache-2.0 |
| wit-bindgen | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| writeable | 0.6.4 | Unicode-3.0 |
| x11 | 2.21.0 | MIT |
| x11rb | 0.13.2 | MIT OR Apache-2.0 |
| x11rb-protocol | 0.13.2 | MIT OR Apache-2.0 |
| x25519-dalek | 2.0.1 | BSD-3-Clause |
| xcb | 1.7.1 | MIT |
| xcursor | 0.3.11 | MIT |
| xkbcommon | 0.8.0 | MIT |
| xkeysym | 0.2.1 | MIT OR Apache-2.0 OR Zlib |
| xml-rs | 0.8.29 | MIT |
| xml5ever | 0.18.1 | MIT OR Apache-2.0 |
| xmlwriter | 0.1.0 | MIT |
| xxhash-rust | 0.8.21 | BSL-1.0 |
| y4m | 0.8.0 | MIT |
| yazi | 0.2.1 | Apache-2.0 OR MIT |
| yeslogic-fontconfig-sys | 6.0.1 | MIT |
| yoke | 0.8.4 | Unicode-3.0 |
| yoke-derive | 0.8.4 | Unicode-3.0 |
| zbus | 5.19.0 | MIT |
| zbus | 6.3.0 | MIT |
| zbus-lockstep | 0.5.2 | MIT |
| zbus-lockstep-macros | 0.5.2 | MIT |
| zbus-secret-service-keyring-store | 1.0.1 | MIT OR Apache-2.0 |
| zbus_macros | 5.19.0 | MIT |
| zbus_macros | 6.3.0 | MIT |
| zbus_names | 4.3.5 | MIT |
| zbus_utils | 6.1.0 | MIT |
| zbus_xml | 5.2.1 | MIT |
| zcheapstr | 1.1.0 | MIT |
| zed-font-kit | 0.3.0 | MIT OR Apache-2.0 |
| zed-scap | 0.3.0 | MIT |
| zed-xim | 0.3.0 | MIT |
| zed-xim-parser | 0.3.0 | MIT |
| zeno | 0.3.3 | Apache-2.0 OR MIT |
| zerocopy | 0.8.63 | BSD-2-Clause OR Apache-2.0 OR MIT |
| zerocopy-derive | 0.8.63 | BSD-2-Clause OR Apache-2.0 OR MIT |
| zerofrom | 0.1.8 | Unicode-3.0 |
| zerofrom-derive | 0.1.8 | Unicode-3.0 |
| zeroize | 1.9.1 | Apache-2.0 OR MIT |
| zeroize_derive | 1.5.0 | Apache-2.0 OR MIT |
| zerotrie | 0.2.5 | Unicode-3.0 |
| zerovec | 0.11.9 | Unicode-3.0 |
| zerovec-derive | 0.11.7 | Unicode-3.0 |
| zgvariant | 2.0.0 | MIT |
| zgvariant_derive | 2.0.0 | MIT |
| zlib-rs | 0.6.8 | Zlib |
| zmij | 1.0.23 | MIT |
| zruntime | 0.2.3 | MIT |
| zune-core | 0.5.3 | MIT OR Apache-2.0 OR Zlib |
| zune-inflate | 0.2.54 | MIT OR Apache-2.0 OR Zlib |
| zune-jpeg | 0.5.15 | MIT OR Apache-2.0 OR Zlib |
| zvariant | 5.15.1 | MIT |
| zvariant_derive | 5.15.1 | MIT |
| zvariant_utils | 4.2.0 | MIT |

## Ported source

`crates/delu-doc/src/fractional_index.rs` ports code from the project below to Rust, and identifies its upstream source.

| Project | Version | License | Port |
|---|---|---|---|
| [fractional-indexing](https://github.com/rocicorp/fractional-indexing) | — | CC0 | `fractional_index.rs` (the pins' order) |

## Chinese and Japanese word list

Double-click and the word keys find words in Chinese and Japanese with the word list in `icu_segmenter_data` 2.4.0, built from ICU's `cjdict.txt` (Google's list, libtabe for Chinese, IPADIC for Japanese). The crate is under Unicode-3.0; the list's own notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Only the Chinese and Japanese list is linked into the app.

## Android platform backend

`zed:crates/gpui_android/` is adapted from the Android support in [Zed pull request 61057](https://github.com/zed-industries/zed/pull/61057) (branch `feat-android-support` of monzeromer-lab/zed), Apache-2.0, ported to this snapshot's platform traits (patch 0061). The Gradle host in `platforms/android/` follows that PR's `android-host` example (`NativeBridge.java` is copied). The notice is in `gpui_android/NOTICE`. The AGPL ports (itsbalamurali/gpui-mobile, longbridge/gpui-mobile) were not read or copied.

## Mermaid renderer

Mermaid code blocks are drawn by [pele-rs](https://github.com/nexmoe/pele-rs) (commit `06674734`, version 0.6.0), vendored in `vendor/pele-rs` with 13 of its diagram types. It is a Rust port of [Pele](https://github.com/obsidianmd/pele) 1.13.0, Obsidian's Mermaid renderer, by [nexmoe](https://github.com/nexmoe), built on [fermaid](https://github.com/tenyi/fermaid) 0.5.1 by Teng-Yi Tseng ([tenyi](https://github.com/tenyi)). It follows the diagram syntax of [Mermaid](https://github.com/mermaid-js/mermaid). pele-rs is offered under MIT OR Apache-2.0 OR BSD-3-Clause OR 0BSD; Quiet uses it under MIT. Its license texts and `NOTICE` (provenance and the upstream notices) are in `vendor/pele-rs`.

```
MIT License

Copyright (c) 2026 The pele-rs Contributors
Copyright (c) 2026 The fermaid Authors
Changes Copyright (c) 2026 Nexmoe

pele: Copyright (c) 2026 kepano
Mermaid: Copyright (c) 2014-2022 Knut Sveidqvist
```

pele-rs, Pele and Mermaid use the MIT terms quoted above, with the copyright holders listed here.

## Windows runtime

The Windows installer includes an unmodified Microsoft Visual C++ Runtime, `vcruntime140.dll`, copied from the Visual Studio x64 Redistributable directory. Microsoft's redistribution terms govern this DLL separately from Quiet's MIT license. The source repository does not contain the binary. See [Visual Studio 2022 Redistribution](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution).

## Fonts

| Asset | License |
|---|---|
| `assets/fonts/katex/` (20 KaTeX fonts) | SIL Open Font License / MIT. See `LICENSE` in the same directory. Nine bold or italic faces have updated OS/2 `fsSelection` and `head.macStyle` bits. The originals were marked Regular, which caused Windows and Linux to select italics as upright faces. The glyphs are unchanged. |
| `assets/fonts/emoji/NotoColorEmoji.ttf` (Noto Color Emoji 2.057, CBDT bitmap, from googlefonts/noto-emoji `v2026-09-24-unicode18_0`, `2D/fonts/`, embedded on Linux only) | SIL Open Font License 1.1 (2022 Google Inc.). Unmodified. See adjacent `OFL.txt`. |
| 霞鹜文楷 LXGW WenKai 1.530 (Regular, Medium; github.com/lxgw/LxgwWenKai release `v1.530`), downloadable document font, not in the packages | SIL Open Font License 1.1 (2021-2026 LXGW). Unmodified. Not fetched by Delupad. |
| 朱雀仿宋 Zhuque Fangsong 0.212 (Regular; github.com/TrionesType/zhuque release `v0.212`, a technical-preview release), downloadable document font, not in the packages | SIL Open Font License 1.1 (2023 Zhejiang JadeFoci Technology Co., Ltd., TrionesType). Unmodified. Not fetched by Delupad. |


## Icons

| Asset | License |
|---|---|
| `assets/editor-icons/` (164 editor and document icons) | 79 are Lucide (ISC, pinned at `lucide-static` 0.544.0 and drawn at 0.83 geometry scale; see the adjacent `LICENSE-lucide`), including the 24 block-type icons (block handle, slash menu, 转换为 and the colour pickers' `palette`) swapped in December 2026 from the retired commercial icon set this project does not hold a licence for. 2 are filled variants on Lucide geometry drawn by the project (MIT): `pin-filled` (the tilted pin) and `pause-filled`. 4 were drawn by the project to the former 18-grid rules and redrawn to Lucide 24/2 rules (MIT): `callout`, `divider`, `catalogue-collapse`, `catalogue-list`. The other 79 were drawn by the project (MIT), most to Lucide's 24 px grid and 2 px stroke (now also drawn at 0.83 scale); size-fitted drawings (12/14/16/48-grid: code folds, editor eye, equation-error, todo-check, reminders, triangles, file-type glyphs) keep the grid fitted to their in-place size. Each icon's source is listed in [docs/architecture/ICONS.md](docs/architecture/ICONS.md). `cargo xtask guard no-nucleo` fails if any shipped asset again names or derives from the retired set. |
| `assets/icons/` (131 interface icons) | 63 are Lucide (ISC, pinned at `lucide-static` 0.544.0, drawn at 0.83 geometry scale inside the 24 box so span and stroke match the retired set's optical weight; see the adjacent `LICENSE-lucide`). 3 are filled or composite variants on Lucide geometry drawn by the project (MIT): `pin-filled` (tilted pin, filled), `tree-triangle` (filled caret from Lucide `play`) and `doc-md` (Lucide `file-text` with project MD lettering). `text-search` is a project-drawn A + sparkle (MIT) to Lucide rules. 62 are project artwork (MIT) redrawn to Lucide 24/2 rules: the 24 former 18-grid drawings (`folder`, `folder-open`, `disclosure`, `import`, `globe`, `doc-blocks`, `diamond`, the four `kind-*` margin glyphs, the eight `ft-*` field-type icons, `marker`, `note-bubble`, `arrow-up`, `arrow-down`, `clipboard`) and the 38 former 16 px set files (`dl-*` plus `today`, `inbox`, `link-chain`, `sliders`, `grip`, `dots`, `panel-left`, `pin-tack`, `delu-grip`, `delu-key`, `delu-tri`), each marked in its file. 2 are the Delu brand marks (`delu-mark`, `delu-mark-error`, project artwork, MIT, cut by `scripts/brand-assets.sh`). No icon in this folder derives from the retired commercial icon set; `cargo xtask guard no-nucleo` enforces it. Three former files with no call site (`circle-filled`, `info-mark`, `search-clear`) were deleted rather than replaced. |
| `assets/icons/marker.svg`, `note-bubble.svg`, `arrow-up.svg`, `arrow-down.svg`, `clipboard.svg` (the phone selection bar and keyboard toolbar; counted in the redrawn project artwork above), and the PWA and tab icons in `platforms/web/icons/` (drawn by `platforms/web/make-icons.py` and `scripts/brand-assets.sh`), the Android launcher icons and `drawable/ic_launcher_monochrome.xml`, and `platforms/windows/wizard-logo.bmp` | Drawn by the project and distributed under MIT; each SVG opens with a comment saying so. |
| `assets/branding/delu-pad-symbol-small.svg` (the sidebar library tile; the logo symbol for 24 px and below, from `design/logo/svg/`) | Project artwork, owned by the project and distributed under MIT. |
| `assets/branding/app-icon.png`, `assets/branding/app-icon-dev.png` | Owned by the project. The preview icon has a dev ribbon generated by `tools/branding/dev_icon.py`. |

## Illustrations

The project-drawn illustrations in `assets/illus/` (three empty-state illustrations, and under `kinds/` the five colored kind icons of the New menu) are distributed under MIT.

## Built-in theme values

`assets/themes/` contains four complete CSS themes (Craft, Feishu, Notion and Obsidian), each specifying the current value of every property. Individual color, font size and spacing values are not subject to copyright. The theme files are distributed under MIT. The names identify the styles and imply no affiliation with the respective companies.

The design system in `src/design/` takes its colour, radius and spacing values from [shadcn/ui](https://github.com/shadcn-ui/ui) (MIT, Copyright (c) 2023 shadcn): the Neutral theme and the Nova and Vega styles. No shadcn code is included; the components are written for GPUI. The edge of its popovers and cards takes its values from [affectUI](https://github.com/flohoeller/affectui)'s clean style (MIT, Copyright (c) 2026 Florian Höller (adfects)), read at commit `e627e5b`; no affectUI code is included either.

## Bundled documents

The project wrote the welcome notes in `apps/delu-pad/welcome/` and distributes them under MIT.
