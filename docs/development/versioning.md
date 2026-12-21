# Versioning and build artefacts

One number names every Delupad build: the version, the UTC build time, the commit and whether the
tree was clean. Every file name and every bundle manifest is derived from it by one helper, so
nothing is typed twice. The scheme itself (SemVer 0.x, lockstep crates, data-format epoch) is
[docs/spec/VERSIONING.md](../spec/VERSIONING.md); this page is the build side: the stamp, the names,
the numbers inside the app, and the check that keeps them equal.

## The source of truth

`[workspace.package].version` in the root `Cargo.toml` is the only version anyone types. The
workspace crates inherit it, and the two files that cannot (the web test crate's manifest, the two
lock files, the Windows installer) are rewritten together by:

```sh
just version                   # show the build time, the stamp, the versionCode and three example names
just version set 0.1.1         # rewrite every copy, then run the drift check
just version check             # cargo xtask guard version
```

## The build stamp

`scripts/version.sh stamp` is the string a build is named after. Every stamp carries the UTC build
time, and every build but a release tag's also carries the commit:

| Checkout | Stamp |
| --- | --- |
| a clean checkout at the tag `v0.1.0` | `0.1.0+20261207T0412Z` |
| any other commit | `0.1.0+20261207T0412Z.befd573` |
| a tree with changes to tracked files | `0.1.0+20261207T0412Z.befd573-dirty` |
| a nightly (`scripts/version.sh nightly-env`) | `0.1.0-nightly.20261204+20261207T0412Z.befd573` |

The metadata is `<YYYYMMDD>T<HHMM>Z[.<sha7>[-dirty]]`: minutes in UTC, no colons, so it is SemVer
build metadata and sorts as text. A **release is the tree with no tracked change at its own tag**:
the stamp drops the commit and the dirty flag, but keeps the time, so two builds of the release tag
are still told apart. Anywhere else the commit is part of the name, because two builds of `0.1.0`
from different commits are different builds.

The nightly keeps the full timestamp even though `nightly.20261204` already names the day: one shape
for every stamp means every reader (the guard, `build-id`, the artefact names, About) parses one
pattern, and two nightlies of one day still compare by their time.

### The one build time

`scripts/version.sh build-time` prints the one time of a build. It is taken in this order:

1. the time in `DELU_STAMP`, when a caller names the whole stamp (the Linux container gets it from
   the host);
2. `DELU_BUILD_TIME` (`YYYYMMDDTHHMMZ`), an explicit override;
3. `SOURCE_DATE_EPOCH`, in whole unix seconds, for a reproducible build (GNU and BSD `date`);
4. otherwise the build host's UTC clock.

Take it once per build and export `DELU_STAMP` before the first artefact, so every later
`version.sh` call, file name and bundle read one string. `scripts/release.sh`, `scripts/mac-app.sh`,
`scripts/mac-dev.sh`, `scripts/mac-hot.sh`, `scripts/android-build.sh`, `scripts/linux-build.sh`,
`scripts/linux-personal.sh` and the Linux packaging scripts do. `cicd/nightly.yaml` takes it once in
its `version` step, writes `target/nightly-env`, and the build steps source that file: the web page
and the macOS bundle of one nightly DAG run name one time. A watcher (`just web`) takes a new stamp
on each rebuild, so each served page names its own time.

`-dirty` means a **tracked** file has changed (`git status --porcelain --untracked-files=no`).
Untracked files and ignored ones (`target/`, `dist-release.*`) do not count: a scratch folder or a
downloaded file beside the checkout must not rename every artefact, and an untracked folder at the
release tag must not stop the release. `scripts/test-version.sh` proves both (CI's `version-stamp`
step). A nightly has no dirty flag: its name comes from `DELU_BUILD_ID` and `DELU_STAMP` instead of
the tree.

Scripts that build from a checkout they do not own pass the stamp in and `scripts/version.sh` reads
it back: `DELU_STAMP` (the whole stamp: version, time and commit), `DELU_BUILD_TIME` (the time alone,
printed by `nightly-env`), `DELU_BUILD_ID` (the commit) and `DELU_BUILD_NUMBER` (the versionCode).
`scripts/linux-personal.sh` does this for the Docker container, which builds the host's bind-mounted
tree as root and must not ask git or its own clock about it.

The cost is build time only. Measured on the owner's Mac (7 Dec 2026, a busy machine, medians of 60
runs): `scripts/version.sh stamp` takes about 145 ms before and 160 ms after the time was added, and
one `artifact` name about 113 ms before and 121 ms after. The added work is one `date` process (about
6 ms); `git rev-parse`, `git status` and `git rev-list` dominate. A build script asks for the stamp
once, exports it, and the rest are lookups of the exported value. Nothing reads git, the clock or the
network at run time, and no timer or resident structure is added.

## Watching the web dev build

`just web` rebuilds on every change and writes a new stamp into `version.json` and the page's
`<meta name="delu-version">` on each rebuild. The stamp is written after cargo and is not passed to
it, and the wasm reads the meta at startup, so a rebuild with nothing new to compile compiles
nothing extra: the watcher's cost stays the same as before the time was added. A QA check of a served
page greps `<meta name="delu-version" content="0\.1\.0\+[0-9]{8}T[0-9]{4}Z` and the `.sha7` after it
(or reads `version.json`); the old `0\.1\.0\+[0-9a-f]*` pattern now matches only the leading hex digits
of the time, not the commit, so a QA brief must not use it to name the build.

## Artefact names

Everything is named `delu-pad-<stamp>[-personal-]<platform>-<variant>.<ext>`; `scripts/version.sh
artifact <kind>` prints the exact file name (no directory), and every build script uses it.

| Build | Name (a local build of `0.1.0` at `befd573`, built at `2026-12-07 04:12 UTC`) |
| --- | --- |
| Android debug APK | `delu-pad-0.1.0+20261207T0412Z.befd573-arm64-debug.apk` |
| Android release APK | `delu-pad-0.1.0+20261207T0412Z.befd573-arm64-release.apk` (or `…-release-unsigned.apk`) |
| Android release bundle | `delu-pad-0.1.0+20261207T0412Z.befd573-arm64-release.aab` |
| Android personal APK | `delu-pad-0.1.0+20261207T0412Z.befd573-personal-arm64-debug.apk` |
| Linux tarball | `delu-pad-0.1.0+20261207T0412Z.befd573-x86_64.tar.gz` (aarch64: `…-aarch64.tar.gz`; personal: `…-personal-x86_64.tar.gz`) |
| Linux AppImage | `delu-pad-0.1.0+20261207T0412Z.befd573-x86_64.AppImage` (aarch64: `…-aarch64.AppImage`; personal: `…-personal-x86_64.AppImage`) |
| macOS zip / dmg | `delu-pad-0.1.0+20261207T0412Z.befd573-macos-arm64.zip` (`.dmg`, `-unsigned` for the CI package) |
| macOS debug symbols | `dSYM-delu-pad-0.1.0+20261207T0412Z.befd573-macos-arm64.zip` |

At the tag `v0.1.0` the same names drop the commit but keep the time: for a build at
`2026-12-07 04:12 UTC` they are `delu-pad-0.1.0+20261207T0412Z-arm64-release.apk`,
`delu-pad-0.1.0+20261207T0412Z-macos-arm64.dmg`, and so on.

`-personal-` is the personal Linux and Android builds' marker: those files contain the owner's key
and are never published ([personal builds](personal-builds.md)). `-unsigned` marks the macOS CI
package and the unsigned Android APK, neither of which is installable or publishable.

The macOS **bundle** keeps the stable folder name `Delupad.app` (Finder, the DMG drag target, the
updater and notarization all expect it); its `Info.plist` carries the stamp instead. The zip, the
DMG and the dSYM zip beside it carry it in the file name.

### The stable links

Because the stamp changes with every commit (and with the time of every build),
`scripts/android-build.sh` also points a stable symlink at what it just wrote, and scripts and docs
use those:

| Link in `target/android/` | Points at |
| --- | --- |
| `delu-pad-latest.apk` | the debug APK |
| `delu-pad-personal-latest.apk` | the personal debug APK |
| `delu-pad-release-latest.apk` | the release APK (unsigned in CI: `delu-pad-release-unsigned-latest.apk`) |
| `delu-pad-release-latest.aab` | the release bundle |

A failed build removes its link with the file, so the link never names a broken artefact.

## The numbers inside the app

| Where | Value |
| --- | --- |
| Android `versionName` | the stamp: `0.1.0+20261207T0412Z.befd573` (`0.1.0+20261207T0412Z` at the tag) |
| Android `versionCode` | the build number: `1_010_000 + git rev-list --count HEAD`, e.g. `1001381` |
| macOS `CFBundleShortVersionString` | the numeric core, `0.1.0` (Apple wants up to three integers) |
| macOS `CFBundleVersion` | the build number (the same integer as Android's `versionCode`) |
| macOS `DeluVersion` | the stamp, time included, for About and any cask or launcher |
| Linux `.desktop` | `X-Delu-Version=<stamp>` in the tarball's entry |
| Linux AppImage | `X-AppImage-Version=<stamp>` (linuxdeploy's `VERSION`) |
| Web page | `<meta name="delu-version" content="<stamp>">`, `version.json`, and one console line `Delupad <stamp>` |
| Settings › About | `buildinfo::display()`: the raw stamp, copyable; beneath it `Built 2026-12-07 04:12 UTC` |
| `delu version` | `delu <stamp>` in a packaged build; `delu 0.1.0` from a plain `cargo run` |

**Why a base plus the commit count for `versionCode`.** Android and Google Play only compare the
integer: every build must carry a larger one than the last, or the install fails with
`INSTALL_FAILED_VERSION_DOWNGRADE`. The retired version-derived scheme
(`major*1e8 + minor*1e5 + patch*100 + slot`) gave 0.1.0 the code **100099**, and that build is
installed on the owner's phone and the emulator. The commit count alone (about 1,381) is far below
it, and uninstalling to upgrade would lose data, so the code is

```text
versionCode = 1_000_000 + git rev-list --count HEAD
```

The base is above every code the old scheme ever shipped; the count on top makes it grow with every
commit, and the version does not enter the number at all, so no future version bump can move it
backwards. Google Play caps the integer at 2,100,000,000, which leaves about 2.1 billion commits of
headroom. A nightly is a separate app (`app.delu.pad.nightly`) with a code space of its own,
`(YYYYMMDD-20000000)*100 + quarter-hour`, so it never competes with stable; a nightly build must
carry `DELU_BUILD_NUMBER` from `scripts/version.sh nightly-env`. A tree with no git history cannot
count commits and fails the build (`DELU_BUILD_NUMBER` names it instead).

Build scripts export `DELU_STAMP` (the whole stamp) before cargo, so About, the `delu` tool and the
log show the same version, time and commit. The web build passes no stamp to cargo: the page's own
stamp has it, and `buildinfo` reads it at startup. The `delu` tool falls back to its crate version
when it was built by a plain `cargo run`.

## No build-machine paths in a package

A package must not carry the path of the machine that built it (a home folder, the checkout, the cargo registry). `scripts/lib/build-paths.sh` is the one place that sets this up, and every packaging script (`release.sh`, `mac-app.sh`, `linux-build.sh` and its container, `linux-flatpak.sh`, `android-build.sh`, `platforms/web/build.sh`) calls it before it builds. It remaps the workspace to `/delupad`, CARGO_HOME to `/cargo`, the Rust sysroot to `/sysroot`, the target directory to `/target` and the home folder to `/build-home`, for rustc (`--remap-path-prefix` in CARGO_ENCODED_RUSTFLAGS, because Cargo's `trim-paths` option is nightly-only) and for the C dependencies (`-ffile-prefix-map` in CFLAGS; for the Android build, which compiles OpenSSL from source and whose library records its compiler line, in clang's own environment instead, with a fixed neutral build folder `/tmp/delupad-android-build` for the install paths OpenSSL writes into itself). The Metal shaders compile in a neutral scratch folder (vendor patch 0181). A panic still names a file and a line (for example `/cargo/registry/src/index.crates.io-…/hashbrown-0.17.1/src/raw.rs:36:40`), and the dSYM resolves the raw addresses it logs, as before.

Then `cargo xtask guard build-paths <files or folders>` reads what is about to be handed out: every file inside the .app, the mounted disk image, the updater zip, the tarball, the unpacked AppImage and Flatpak, the APK and AAB, and the web folder, as UTF-8 and UTF-16. A `.dmg` is mounted read-only and an `.AppImage` is unpacked with `unsquashfs`; plain text (appcast, feed, notes, install.sh) is read as it is. It fails on the builder's home folder, the checkout, CARGO_HOME, the target directory, the user name in a path, and any `/Users/<name>/` or `/home/<name>/`. With nothing to scan, an unreadable file, or a format it cannot open (an AppImage or a disk image as a single file), it fails too. `scripts/test-packaging.sh` checks the wiring and the guard's own unit tests cover the scan. A debug-symbols zip is kept on the builder and never handed out, so it is not scanned (the `dsymutil` map inside it names the builder's target folder). The one allowlist is `UPSTREAM_ALLOWED` in `xtask/src/guard/build_paths.rs`, for a string an upstream prebuilt file carries; it is empty.

## Release builds

A release is built from the tag: the tag alone drops the commit from the stamp (untracked files
beside the checkout do not matter), while the UTC build time stays:

```sh
git checkout v0.1.0        # no tracked change, tag at HEAD
scripts/release.sh         # -> delu-pad-0.1.0+20261207T0412Z-macos-arm64.dmg / .zip, CFBundleVersion = build number
VARIANT=release scripts/android-build.sh   # -> delu-pad-0.1.0+20261207T0412Z-arm64-release.apk, versionName 0.1.0+20261207T0412Z
```

Any commit after the tag, or any uncommitted change, adds `.sha7[-dirty]` again, so a release
artefact can never be confused with a development build; two release builds of one tag differ by
their time. Nightlies are never releases: their stamp is
`X.Y.Z-nightly.YYYYMMDD+YYYYMMDDTHHMMZ.sha`.

## Owner releases

Two channels, both numbered pre-releases of the next minor, with **separate counters** on the
same minor line:

| Channel | Who | Key inside | Distribution | Example |
| --- | --- | --- | --- | --- |
| `alpha` (default) | the owner, on their own devices (Mac, Pixel, Surface) | embedded | **Local only**: built here, delivered over the tailnet, never uploaded or hosted anywhere, never in a feed | `0.2.0-alpha.1`, `0.2.0-alpha.2`, ... |
| `beta` | closed-beta testers | none, ever | the only hosted channel: macOS builds at beta.example.com with the one-line installer in [docs/beta/hosting.md](../beta/hosting.md), Linux builds sent by the beta runner | `0.2.0-beta.1`, `0.2.0-beta.2`, ... |

The counters do not reset each other: after `v0.2.0-alpha.1` the next alpha is `alpha.2` and
the next beta is still `beta.1`, on the same `0.2.0` line. [Semantic Versioning
2.0.0](https://semver.org/spec/v2.0.0.html) orders them (section 11: identifiers compare
lexically, then numerically), so `alpha.9` < `beta.1` < `0.2.0`, and within a channel
`beta.10` is above `beta.2`. `update::newer` already follows this. The channel is decided by
the audience and the key, not by maturity alone: anything carrying the embedded key is alpha
and stays off every host; anything for testers is beta and carries no key.

The Pixel test APKs agents install while testing are **neither** channel: they keep the plain
build stamp (version, build time, commit) with no tag and no version bump. Their `versionCode`
still grows with every commit, so they install over each other, and a tag per test build would
say nothing and flood the tag list. Nightlies are unchanged too.

### Cutting one

```sh
just owner-release --dry-run          # alpha plan, nothing changes
just owner-release                    # alpha: the owner's own devices
just owner-release --beta             # closed beta for testers
just owner-release --beta --dry-run
```

The script refuses a checkout that is not on `main`, a tree with tracked changes (untracked
and ignored files do not block, the build stamp's rule), an existing tag, or a tree with no
commits since the last tag. It then, in order:

1. computes the next version on the channel from the `v*` tags
   (`scripts/version.sh owner-next [--alpha|--beta]`; a pre-release line whose core already
   has its stable tag is finished and never reused);
2. prepends that version's section to `CHANGELOG.md`, in
   [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) shape (`Added`, `Changed`,
   `Fixed`, newest version first). It is generated from the Conventional Commits since the
   last tag by [git-cliff](https://git-cliff.org/docs/usage/examples/)
   (`--unreleased --tag`, with `cicd/cliff-owner.toml`) when git-cliff is installed, else by a
   small built-in parser with the same rules. Both prefer a commit's `Release-Note:` footer
   (VERSIONING.md section 8) over the stripped subject, and both hide internal commits
   (`chore`, `ci`, `docs`, `style`, `test`, `refactor`, merges). Set `GIT_CLIFF` to a missing
   path to force the built-in parser. A section already written by hand for that version is
   left as it is, and none is added;
3. rewrites every copy of the version (`scripts/version.sh set`, which runs the drift check);
4. commits only those files as `chore(release): 0.2.0-alpha.1` (or `-beta.1` on the beta
   channel), with a `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` trailer;
5. makes the annotated local tag `v0.2.0-alpha.1` ("Delupad 0.2.0-alpha.1").

It never pushes, publishes, uploads or deploys. That is the whole distribution rule for
alpha: local tag, local build, tailnet delivery, nothing hosted. A beta is likewise only
tagged locally here. Uploading a beta to the host is a separate step through
`scripts/beta-upload.sh` (see [docs/beta/hosting.md](../beta/hosting.md)), and an alpha
artefact must never be attached to a feed, a release or a host. If the script fails partway the changes stay
uncommitted for inspection (`git status`); the preflight refuses to run again until the tree
is clean.

### Building from the tag

```sh
git checkout v0.2.0-alpha.1
scripts/release.sh   # -> delu-pad-0.2.0-alpha.1+20261213T0412Z-macos-arm64.dmg
```

At the tag the stamp drops the commit as for any release (`0.2.0-alpha.1+<build time>`), so
artefact names, About and `delu version` carry the full channel version; the Linux names do
the same (`delu-pad-0.2.0-alpha.1+<build time>-x86_64.AppImage`), and a beta tag reads
`0.2.0-beta.1+<build time>` the same way. The bundle and Android numbers are untouched by the
suffix: `CFBundleShortVersionString` is the numeric core (`0.2.0`, Apple's three-integer
rule), and `CFBundleVersion` and the Android `versionCode` stay `1_000_000 + commit count`,
strictly increasing, so any of these builds installs over the previous one with no downgrade
refusal.

Promoting to stable is the existing flow, not this script: `scripts/version.sh set 0.2.0`,
a stable changelog section, and the annotated `v0.2.0` tag (VERSIONING.md section 9). The
promotion ends both channels' `0.2.0` line; the next pre-releases are `0.3.0-alpha.1` and
`0.3.0-beta.1`.

Sources: [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html) (pre-release
identifiers and precedence), [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/),
[git-cliff usage](https://git-cliff.org/docs/usage/examples/) (`--unreleased --tag`),
[Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/); the local
decisions are in [VERSIONING.md](../spec/VERSIONING.md) sections 5, 7 and 8.

## The check

`cargo xtask guard version` (CI's `version-drift` step; `scripts/version.sh check`) fails when:

- a manifest, lock file, the Windows installer, Gradle or the bundle scripts disagree with the root
  version (the original drift checks, unchanged);
- a build script does not take its version from `scripts/version.sh`, or still names an artefact by
  hand, or reads a version out of `Cargo.toml` itself;
- the stamp is malformed (including a missing or malformed UTC build time), or `build-time`,
  `build-id` and `build-number` disagree with it;
- a caller's `DELU_STAMP` is ignored, or its time and commit are not read back; a release stamp
  still names a commit; `DELU_BUILD_TIME` is ignored;
- the build number is at or below the retired scheme's 100099 (`LEGACY_VERSION_CODE_FLOOR`, the code
  installed on the owner's phone) or at or over Google Play's 2,100,000,000 cap;
- `gradle-args` does not print `-PdeluVersionName=<stamp>` and `-PdeluVersionCode=<build number>`;
- any `artifact` name (APK, AAB, tarball, AppImage, zip, DMG, dSYM, the stable links) differs from
  the documented pattern;
- the macOS bundle scripts stop writing the version keys into `Info.plist`;
- `nightly-env` stops printing the nightly pre-release, time, commit, code and one shared
  `DELU_STAMP`, or prints a version and a stamp that differ.

The build reads the numbers back where the platform allows it: `scripts/android-build.sh` runs `aapt2
dump badging` on the finished APK and fails when its `versionCode` and `versionName` differ from the
build number and the stamp, and the Linux scripts check `X-Delu-Version` / `X-AppImage-Version` in
the packaged desktop entry. `scripts/test-version.sh` (CI's `version-stamp` step), in a throwaway git
repository, proves the clock default and the `DELU_BUILD_TIME` / `SOURCE_DATE_EPOCH` overrides, the
dirty and untracked rules, the release tag's time-without-commit stamp, the nightly's stamp and
`nightly-env` lines, the container's `DELU_STAMP` read-back, and that the versionCode stays above the
floor and grows by one per commit. It also proves the owner-release flow in a throwaway
repository: the next-N computation from tags, the dirty-tree and non-`main` refusals, the
dry run, the beta tag's clean stamp and artefact names, and both changelog generators
(git-cliff and the built-in fallback). `scripts/check-shell.sh` runs shellcheck over the same scripts in
CI.
