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

The data format has its own number, the epoch in `.delu/format.json` (`crates/delu-annot/src/format.rs`). A build opens a vault whose epoch is above what it reads read-only, with a notice, and writes nothing. A pre-release build never advances an epoch. Each release's notes state the epoch (below).

## Channels

| Channel | Version | Key inside | Distribution |
| --- | --- | --- | --- |
| stable | `0.2.0` | none | the tag `v0.2.0`; a GitHub release is made by hand |
| alpha | `0.2.0-alpha.1` | the maintainer's | local only: built here, never uploaded, hosted or put in a feed |
| beta | `0.2.0-beta.1` | none, ever | the only hosted channel: macOS and Linux builds as one GitHub Release, installed with the [tester guide](../beta/tester-guide.md)'s one-line installer |
| nightly | `0.2.0-nightly.20261204` | none | `cicd/nightly.yaml` builds the web app and the macOS bundle; it publishes nothing |

Alpha and beta are numbered pre-releases of the next minor with separate counters, so `alpha.9` < `beta.1` < `0.2.0`. A build with the embedded key is alpha and stays off every host. Test builds that agents install on the Pixel are no channel: they keep the plain build stamp and no tag.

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
| Android `versionCode`, macOS `CFBundleVersion` | the build number: `1_000_000 + git rev-list --count HEAD` |

Android only compares the integer, so the code must grow with every build. The base is above every code an earlier scheme shipped (100099), and the commit count on top only grows whatever the version does. A tree with no git history cannot count and fails the build unless `DELU_BUILD_NUMBER` names it. A nightly is a separate app (`app.delu.pad.nightly`) with its own code space (`(YYYYMMDD - 20000000) * 100 + quarter-hour of the UTC day`), taken from `scripts/version.sh nightly-env`.

## Owner releases

```sh
just owner-release --dry-run          # print the plan, change nothing
just owner-release                    # alpha
just owner-release --beta             # beta
```

`scripts/release-internal.sh` refuses a checkout that is not on `main`, has tracked changes, has no commits since the last tag, or already has the tag. It then computes the next version on the channel from the `v*` tags, prepends the version's section to `CHANGELOG.md`, rewrites every copy of the version, commits those files as `chore(release): <version>` and makes the annotated local tag. It never pushes, publishes, uploads or deploys. Build from the tag afterwards (`scripts/release.sh`, `scripts/beta-mac.sh`, `VARIANT=release scripts/android-build.sh`): at the tag the stamp is `<version>+<build time>`.

A beta is published by `scripts/beta-upload.sh --go`, which the maintainer runs by hand (see `platforms/beta-host/README.md`). Hosting details are not repeated here.

## Stable releases

Two Dagu DAGs keep publishing a separate, deliberate act (`cicd/README.md`):

1. `cicd/release-prepare.yaml` computes the version (git-cliff's bumped version, or `VERSION=`), runs the gates (`ci.yaml`) and the release web build, collects the budgets, writes `CHANGELOG.md` and a draft of `docs/releases/<version>.md`, stops at `scripts/check-release-notes.sh` until a person has edited the draft, then makes the release commit. It publishes nothing.
2. `cicd/release-publish.yaml` checks the release commit, tags `vX.Y.Z` (annotated) and pushes `main` and the tag. The maintainer runs it after reading the commit. A stable tag is never moved; a mistake is fixed by the next patch.

GitHub Actions only checks (`.github/workflows/ci.yml`); nothing is built or signed there. A GitHub release, if one is made, is a manual `gh release create --draft --notes-file docs/releases/X.Y.Z.md` with artefacts built and checked locally. How release notes, commit footers and budgets work is in [releases/README.md](../releases/README.md).

## The checks

`cargo xtask guard version` (CI's `version-drift` step) fails when:

- a manifest, lock file, the Windows installer, Gradle or a bundle script disagrees with the root version;
- a build script does not take its version from `scripts/version.sh`, names an artefact by hand or reads a version out of `Cargo.toml`;
- the stamp, `build-time`, `build-id` or `build-number` is malformed or they disagree;
- the build number is at or below 100099 or at or over Google Play's 2,100,000,000 cap;
- an artefact name differs from the documented pattern, or the bundle scripts stop writing the version keys.

`scripts/android-build.sh` reads `versionCode` and `versionName` back from the finished APK with `aapt2 dump badging`, and the Linux scripts check the version in the packaged desktop entry. `scripts/test-version.sh` proves the stamp rules, the owner-release flow and both changelog generators in a throwaway repository; `scripts/check-shell.sh` runs shellcheck over the same scripts.
