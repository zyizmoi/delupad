# Versioning and releases

One number names every Delupad build: the version, the UTC build time, the commit and whether the tree was clean. Every file name and bundle manifest derives from it through `scripts/version.sh`, so nothing is typed twice.

## One source of truth

`[workspace.package].version` in the root `Cargo.toml` is the only version anyone types. Every crate and the app share it (lockstep). The copies Cargo cannot inherit (the web test crate's manifest, lock files, the Windows installer, Gradle, the bundle scripts) are rewritten together:

```sh
just version                   # the stamp, the versionCode and example artefact names
just version set 0.1.1         # rewrite every copy, then run the drift check
just version check             # cargo xtask guard version
```

## What a version number means

Semantic Versioning 2.0, in 0.x. A patch is anything a person can install over the last build on any device: features, fixes, performance, copy, prompts, and data changes that older versions ignore without loss. A minor asks something of the person or their other devices: a breaking change to a data-format promise (an epoch bump), a removed or renamed shortcut or setting, a dropped platform, or a milestone the maintainer names. There is no major before 1.0.

The data format has its own number, the epoch in `.delu/format.json` (`crates/delu-annot/src/format.rs`). A build opens a vault whose epoch is above what it reads read-only, with a notice, and writes nothing. A pre-release build never advances an epoch. A release that advances it says so in its [notes](../../changes/README.md).

## Channels

Every 0.x version is a beta. 1.0.0 is the first stable release, so a 0.x number carries no `-beta` (up to `0.3.0-beta.1` it did).

| Channel | Version | Key inside | Distribution |
| --- | --- | --- | --- |
| beta | `0.4.0` | none, ever | the only hosted channel: macOS, Linux and Android builds as one GitHub Release, installed with the [tester guide](../beta/tester-guide.md)'s one-line installer |
| alpha | `0.5.0-alpha.1` | a personal provider key | local only: never uploaded, hosted or put in a feed |
| nightly | `0.4.0-nightly.20261204` | none | a scheduled build of the web app and the macOS bundle; it publishes nothing |

The packaging scripts give every 0.x build the app's `beta` feature, which keeps unfinished parts off (`scripts/lib/channel.sh`). An alpha is a numbered pre-release of the next minor. A build with the embedded key is alpha and stays off every host. Test builds installed on a device are no channel: they keep the plain build stamp and no tag.

## The build stamp

`scripts/version.sh stamp` is the string a build is named after:

| Checkout | Stamp |
| --- | --- |
| clean, at the tag `v0.1.0` | `0.1.0+20261207T0412Z` |
| any other commit | `0.1.0+20261207T0412Z.befd573` |
| tracked files changed | `0.1.0+20261207T0412Z.befd573-dirty` |
| nightly | `0.1.0-nightly.20261204+20261207T0412Z.befd573` |

The metadata is the UTC build time (`YYYYMMDDTHHMMZ`), then the commit; a release tag drops the commit but keeps the time. `-dirty` means a tracked file changed: untracked and ignored files never rename a build.

The time is taken once per build, in this order: the time in `DELU_STAMP`, `DELU_BUILD_TIME`, `SOURCE_DATE_EPOCH`, the host's UTC clock. Build scripts export `DELU_STAMP` before the first artefact so every name and bundle reads one string. A caller that builds a checkout it does not own (the Linux container) passes `DELU_STAMP`, `DELU_BUILD_ID` and `DELU_BUILD_NUMBER` in. Nothing reads git, the clock or the network at run time.

### Artefact names

`delu-pad-<stamp>[-personal]-<platform>-<variant>.<ext>`; `scripts/version.sh artifact <kind>` prints the exact name and every build script uses it. `-personal` marks builds with the maintainer's key, which are never published. `-unsigned` marks the macOS CI package and the unsigned Android APK. The macOS bundle keeps the stable folder name `Delupad.app`; its `Info.plist` carries the stamp. `scripts/android-build.sh` also points stable links (`delu-pad-latest.apk` and friends in `target/android/`) at what it just wrote.

### Numbers inside the app

| Where | Value |
| --- | --- |
| Android `versionName`, macOS `DeluVersion`, web `<meta name="delu-version">` and `version.json`, Settings › About, `delu version` | the stamp |
| macOS `CFBundleShortVersionString` | the numeric core, `0.1.0` |
| Android `versionCode`, macOS `CFBundleVersion` | the build number: `1_010_000 + git rev-list --count HEAD` |

Android only compares the integer, so the code must grow with every build. The base is above every code an earlier scheme shipped (100099), and the commit count on top only grows whatever the version does. A tree with no git history cannot count and fails the build unless `DELU_BUILD_NUMBER` names it. A nightly is a separate app (`app.delu.pad.nightly`) with its own code space (`(YYYYMMDD - 20000000) * 100 + quarter-hour of the UTC day`), taken from `scripts/version.sh nightly-env`.

## Releases

Release channels beyond the version scheme above (cutting a release, publishing a beta, the release builds' signing and hosting) are the maintainer's work and are not documented here. A pull request never changes a version: `just version check` and `cargo xtask guard version` prove the copies agree.

## No build-machine paths in a package

A package must not carry the path of the machine that built it (a home folder, the checkout, the cargo registry). `scripts/lib/build-paths.sh` is the one place that sets this up, and every packaging script (`release.sh`, `mac-app.sh`, `linux-build.sh` and its container, `linux-flatpak.sh`, `android-build.sh`, `platforms/web/build.sh`) calls it before it builds. It remaps the workspace to `/delupad`, CARGO_HOME to `/cargo`, the Rust sysroot to `/sysroot`, the target directory to `/target` and the home folder to `/build-home`, for rustc (`--remap-path-prefix` in CARGO_ENCODED_RUSTFLAGS, because Cargo's `trim-paths` option is nightly-only) and for the C dependencies (`-ffile-prefix-map` in CFLAGS; for the Android build, which compiles OpenSSL from source and whose library records its compiler line, in clang's own environment instead). OpenSSL, built from source for macOS and Android, also compiles its own install folders (inside the build script's OUT_DIR) into the binary as C strings that no remap reaches, and `openssl-sys` cannot move them. So Cargo's build folder gets a neutral name for every packaging build: a link `/tmp/delupad-<user id>/<number>` to `build-dir` inside the target directory (`build.build-dir`; a `CARGO_BUILD_BUILD_DIR` you set is kept). The files stay in the target directory. The Metal shaders compile in a neutral scratch folder (vendor patch 0181). A panic still names a file and a line (for example `/cargo/registry/src/index.crates.io-…/hashbrown-0.17.1/src/raw.rs:36:40`), and the dSYM resolves the raw addresses it logs, as before.

Then `cargo xtask guard build-paths <files or folders>` reads what is about to be handed out: every file inside the .app, the mounted disk image, the updater zip, the tarball, the unpacked AppImage and Flatpak, the APK and AAB, and the web folder, as UTF-8 and UTF-16. A `.dmg` is mounted read-only and an `.AppImage` is unpacked with `unsquashfs`; plain text (appcast, feed, notes, install.sh) is read as it is. It fails on the builder's home folder, the checkout, CARGO_HOME, the target directory, the user name in a path, and any `/Users/<name>/` or `/home/<name>/`. With nothing to scan, an unreadable file, or a format it cannot open (an AppImage or a disk image as a single file), it fails too. `scripts/test-packaging.sh` checks the wiring and the guard's own unit tests cover the scan. A debug-symbols zip is kept on the builder and never handed out, so it is not scanned (the `dsymutil` map inside it names the builder's target folder). The one allowlist is `UPSTREAM_ALLOWED` in `xtask/src/guard/build_paths.rs`, for a string an upstream prebuilt file carries; it is empty.

## The checks

`cargo xtask guard version` (CI's `version-drift` step) fails when:

- a manifest, lock file, the Windows installer, Gradle or a bundle script disagrees with the root version;
- a build script does not take its version from `scripts/version.sh`, names an artefact by hand or reads a version out of `Cargo.toml`;
- the stamp, `build-time`, `build-id` or `build-number` is malformed or they disagree;
- the build number is at or below 100099 or at or over Google Play's 2,100,000,000 cap;
- an artefact name differs from the documented pattern, or the bundle scripts stop writing the version keys.

`scripts/android-build.sh` reads `versionCode` and `versionName` back from the finished APK with `aapt2 dump badging`, and the Linux scripts check the version in the packaged desktop entry. `scripts/test-version.sh` proves the stamp rules in a throwaway repository (`just test-version`); `scripts/check-shell.sh` runs shellcheck over the same scripts.
