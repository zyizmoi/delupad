# Versioning and build artefacts

One number names every Delu Pad build: the version, the commit and whether the tree was clean. Every
file name and every bundle manifest is derived from it by one helper, so nothing is typed twice. The
scheme itself (SemVer 0.x, lockstep crates, data-format epoch) is
[docs/spec/VERSIONING.md](../spec/VERSIONING.md); this page is the build side: the stamp, the names,
the numbers inside the app, and the check that keeps them equal.

## The source of truth

`[workspace.package].version` in the root `Cargo.toml` is the only version anyone types. The
workspace crates inherit it, and the two files that cannot (the web test crate's manifest, the two
lock files, the Windows installer) are rewritten together by:

```sh
just version                   # show the version, the stamp, the versionCode and three example names
just version set 0.1.1         # rewrite every copy, then run the drift check
just version check             # cargo xtask guard version
```

## The build stamp

`scripts/version.sh stamp` is the string a build is named after:

| Checkout | Stamp |
| --- | --- |
| a clean checkout at the tag `v0.1.0` | `0.1.0` |
| any other commit | `0.1.0+befd573` |
| a tree with changes to tracked files | `0.1.0+befd573-dirty` |
| a nightly (`scripts/version.sh nightly-env`) | `0.1.0-nightly.20261204+befd573` |

A **release is the tree with no tracked change at its own tag**: then the stamp is just the version,
with no commit and no dirty flag, and so is every file name below. Anywhere else the commit is part
of the name, because two builds of `0.1.0` from different commits are different builds.

`-dirty` means a **tracked** file has changed (`git status --porcelain --untracked-files=no`).
Untracked files and ignored ones (`target/`, `dist-release.*`) do not count: a scratch folder or a
downloaded file beside the checkout must not rename every artefact, and an untracked folder at the
release tag must not stop the release. `scripts/test-version.sh` proves both (CI's `version-stamp`
step). It never appears on a nightly, whose name comes from `DELU_BUILD_ID` instead of the tree.

Scripts that build from a checkout they do not own pass the stamp in and `scripts/version.sh` reads
it back: `DELU_STAMP` (the whole stamp), `DELU_BUILD_ID` (the commit, for About) and
`DELU_BUILD_NUMBER` (the versionCode). `scripts/linux-personal.sh` does this for the Docker
container, which builds the host's bind-mounted tree as root and must not ask git about it.

The cost is build time only. Measured on the owner's Mac (6 Dec 2026): `scripts/version.sh stamp`
takes about 86 ms and one `artifact` name about 115 ms, from `git rev-parse`, `git status` and
`git rev-list`. A build script asks for the stamp once, exports it, and the rest are lookups of the
exported values. Nothing reads git, the clock or the network at run time, and no timer or resident
structure is added.

## Artefact names

Everything is named `delu-pad-<stamp>[-personal-]<platform>-<variant>.<ext>`; `scripts/version.sh
artifact <kind>` prints the exact file name (no directory), and every build script uses it.

| Build | Name (a local build of `0.1.0` at `befd573`) |
| --- | --- |
| Android debug APK | `delu-pad-0.1.0+befd573-arm64-debug.apk` |
| Android release APK | `delu-pad-0.1.0+befd573-arm64-release.apk` (or `…-release-unsigned.apk`) |
| Android release bundle | `delu-pad-0.1.0+befd573-arm64-release.aab` |
| Android personal APK | `delu-pad-0.1.0+befd573-personal-arm64-debug.apk` |
| Linux tarball | `delu-pad-0.1.0+befd573-x86_64.tar.gz` (aarch64: `…-aarch64.tar.gz`; personal: `…-personal-x86_64.tar.gz`) |
| Linux AppImage | `delu-pad-0.1.0+befd573-x86_64.AppImage` (aarch64: `…-aarch64.AppImage`; personal: `…-personal-x86_64.AppImage`) |
| macOS zip / dmg | `delu-pad-0.1.0+befd573-macos-arm64.zip` (`.dmg`, `-unsigned` for the CI package) |
| macOS debug symbols | `dSYM-delu-pad-0.1.0+befd573-macos-arm64.zip` |

At the tag `v0.1.0` the same names drop the stamp: `delu-pad-0.1.0-arm64-release.apk`,
`delu-pad-0.1.0-macos-arm64.dmg`, and so on.

`-personal-` is the personal Linux and Android builds' marker: those files contain the owner's key
and are never published ([personal builds](personal-builds.md)). `-unsigned` marks the macOS CI
package and the unsigned Android APK, neither of which is installable or publishable.

The macOS **bundle** keeps the stable folder name `Delu Pad.app` (Finder, the DMG drag target, the
updater and notarization all expect it); its `Info.plist` carries the stamp instead. The zip, the
DMG and the dSYM zip beside it carry it in the file name.

### The stable links

Because the stamp changes with every commit, `scripts/android-build.sh` also points a stable
symlink at what it just wrote, and scripts and docs use those:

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
| Android `versionName` | the stamp: `0.1.0+befd573` (`0.1.0` at the tag) |
| Android `versionCode` | the build number: `1_000_000 + git rev-list --count HEAD`, e.g. `1001381` |
| macOS `CFBundleShortVersionString` | the numeric core, `0.1.0` (Apple wants up to three integers) |
| macOS `CFBundleVersion` | the build number (the same integer as Android's `versionCode`) |
| macOS `DeluVersion` | the stamp, for About and any cask or launcher |
| Linux `.desktop` | `X-Delu-Version=<stamp>` in the tarball's entry |
| Linux AppImage | `X-AppImage-Version=<stamp>` (linuxdeploy's `VERSION`) |
| Web page | `<meta name="delu-version" content="<stamp>">` and `version.json` |
| Settings › About | `buildinfo::display()`: the version plus the commit (`0.1.0+befd573`, `-dirty` included) |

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

Build scripts export `DELU_BUILD_ID` (the commit part of the stamp) before cargo, so the app's About
page and log name the commit. The web build needs no export: the page's own stamp has it, and
`buildinfo` reads it at startup.

## Release builds

A release is built from the tag, and the tag alone turns the stamp into the version (untracked files
beside the checkout do not matter):

```sh
git checkout v0.1.0        # no tracked change, tag at HEAD
scripts/release.sh         # -> delu-pad-0.1.0-macos-arm64.dmg / .zip, CFBundleVersion = build number
VARIANT=release scripts/android-build.sh   # -> delu-pad-0.1.0-arm64-release.apk, versionName 0.1.0
```

Any commit after the tag, or any uncommitted change, gives the `+sha7[-dirty]` form again, so a
release artefact can never be confused with a development build. Nightlies are never releases: their
stamp is `X.Y.Z-nightly.YYYYMMDD+sha`.

## The check

`cargo xtask guard version` (CI's `version-drift` step; `scripts/version.sh check`) fails when:

- a manifest, lock file, the Windows installer, Gradle or the bundle scripts disagree with the root
  version (the original drift checks, unchanged);
- a build script does not take its version from `scripts/version.sh`, or still names an artefact by
  hand, or reads a version out of `Cargo.toml` itself;
- the stamp is malformed, or `build-id` and `build-number` disagree with it;
- the build number is at or below the retired scheme's 100099 (`LEGACY_VERSION_CODE_FLOOR`, the code
  installed on the owner's phone) or at or over Google Play's 2,100,000,000 cap;
- `gradle-args` does not print `-PdeluVersionName=<stamp>` and `-PdeluVersionCode=<build number>`;
- any `artifact` name (APK, AAB, tarball, AppImage, zip, DMG, dSYM, the stable links) differs from
  the documented pattern;
- the macOS bundle scripts stop writing the version keys into `Info.plist`;
- `nightly-env` stops printing the nightly commit, code and version the DAG evaluates.

The build reads the numbers back where the platform allows it: `scripts/android-build.sh` runs `aapt2
dump badging` on the finished APK and fails when its `versionCode` and `versionName` differ from the
build number and the stamp, and the Linux scripts check `X-Delu-Version` / `X-AppImage-Version` in
the packaged desktop entry. `scripts/test-version.sh` (CI's `version-stamp` step) proves the dirty
rule and that the versionCode stays above the floor and grows by one per commit, in a throwaway git
repository. `scripts/check-shell.sh` runs shellcheck over the same scripts in CI.
