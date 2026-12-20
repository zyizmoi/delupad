# Versioning: a proposal

Status: accepted by the owner on 4 Dec 2026 and implemented (see "Implementation notes" at the end). Decisions: SemVer 0.x from 0.1.0; lockstep versions for the app and every crate; stable and nightly channels now (beta later); 0.1.0 is an internal "Foundation" tag and is not published. Written 4 Dec 2026. The research, the sources and the five decisions that need the owner are in research/research-versioning.md. **Updated 13 Dec 2026: an `alpha` channel (the owner's own devices, embedded key, local only) and an active `beta` channel (beta, no key, the only hosted channel) were added; see sections 7 and 9.**

Reading order: the facts today (section 1), the rules (2 to 8), the release machinery (9 to 11), what 0.1.0 and 1.0 mean (12), and the work this implies (13).

[CONSTITUTION.md](../../CONSTITUTION.md) comes first. Memory footprint, power use, token efficiency and latency are the four core values. This proposal adds no runtime work: no timer, no network call, no resident structure, no telemetry. It adds about 150 bytes to the web build (the stamp, section 3). The one thing it does in the four areas is make every release record the budget numbers in its notes (section 11).

## 1. What exists today

Superseded snapshot, 4 Dec 2026. Section 14 records what was built instead, including the 0.1.0 lockstep reset, the `delu-pad-*` artefact names, and the removed updater and cask. Read this table as the starting point, not the current state.

| Where | Version today | Notes |
|---|---|---|
| Root workspace `Cargo.toml` | `0.1.0` in `[workspace.package]` | All 13 crates in `crates/` use `version.workspace = true`. Already lockstep. `delu-dev-proxy` and `delu-llm` have `publish = false`; none is on a registry. |
| `apps/delu-pad/Cargo.toml` (its own workspace, excluded from the root) | `0.2.1` | Inherited from upstream Quiet. `crates/delu-doc` (`delu-doc`) and `apps/delu-cli` carry the same `0.2.1`, typed by hand. Cargo cannot inherit across two workspaces. |
| About box | `Version {CARGO_PKG_VERSION}` (`apps/delu-pad/src/settings.rs`) | Shows 0.2.1 today. Also read by `logging.rs`, `selftest.rs` and `update.rs`. |
| macOS bundle | `scripts/release.sh` writes `CFBundleShortVersionString` and `CFBundleVersion` from the first `version =` line of `apps/delu-pad/Cargo.toml` | One source, good. But both keys hold the same string, so a beta has no distinct build number. Artifacts are still named `quiet-md-$version-macos-<arch>`. |
| Homebrew cask | `scripts/update-cask.sh <version>` | Rewrites `version` and two sha256 lines from `s1dashu/quiet-md` releases (upstream's URL). Accepts only dotted integers, so it rejects `0.2.0-beta.1`. Fixed 14 Dec 2026: strict-SemVer versions (pre-releases included), a beta defaults to the separate `delupad@beta.rb` cask, artefacts come from `DELU_RELEASE_BASE_URL`; see section 14. |
| Android | `platforms/android/app/build.gradle.kts`: `versionCode = 1`, `versionName = "0.2.1"`, `applicationId = "app.delu.pad"` | Hand-typed. |
| Web | `platforms/web/manifest.webmanifest` has no version. `platforms/web/build.sh` stamps nothing. | A bug report from a browser cannot say which build it is. |
| User agent to providers | `delu-pad/{CARGO_PKG_VERSION}` in `crates/delu-llm/src/factory.rs`, only for OpenCode Go (its terms ask for one) | Reads the `delu-llm` crate's own version, not the app's. Equal today only because nothing differs yet. The fork's GitHub remote sends a bare `Quiet`. |
| Updater, usage ping | Both hard-off (`update::NETWORK_ENABLED = false`) | `update::newer` orders `-rc.1` before a release but treats `0.2.0-beta.1` and `0.2.0-beta.2` as equal. Fixed 14 Dec 2026: `update::newer` compares via the `semver` crate with a section-11 precedence table (section 14); the updater itself stays off. |
| "What's new" card | `apps/delu-pad/src/changelog.rs`: compiled-in Chinese and English notes keyed by version | Keyed 0.1.5 to 0.2.0, so **Delu 0.1.5 to 0.1.14 would show Quiet's upstream notes.** Empty it before 0.1.5. |
| Tags | None. 268 commits in Conventional Commits (feat 81, chore 77, docs 51, fix 27, ci 7, style 3, test 2, plus merges). | Clean enough to drive a generator. |
| Release machinery | `scripts/release.sh` (build, sign, notarize, dmg), `cicd/ci.yaml` and `cicd/release-web.yaml` (Dagu) | No release workflow, no changelog generator, no `cliff.toml`. |

On-disk formats found:

| Artifact | Marker today | Behaviour on a newer version |
|---|---|---|
| `.quiet/format.json` (the fork's library layout, `store::FORMAT = 6`) | `{"format": 6}` | A build that knows only 5 refuses 6. Moves 4 to 5 to 6 on open, but a library in a synced folder stays at its format. Per-device meta shards carry `{"v": 1}`. |
| Databases (`table/sqlite.rs`) | `FORMAT = 2` | Due to be cut (BRIEF: no databases in v1). |
| `.delu/annotations/<note-id>.jsonl` | None. Each line has `type`, `event_id`, `at` | The sync protocol says unknown types and fields are ignored. **The code does not do that safely** (6.2). |
| `.delu/graph/relations.jsonl` | Specified in `docs/spec/specs/idea-visualisation.md`, not built. No marker. | New sidecar; an older app never opens it. |
| Graph cache (`graph/<vault>/manifest.json` in app data or OPFS) | "format version" in the manifest (spec) | Derived and rebuildable. |
| Conflict callout (`> [!conflict] Edited on two devices`) and copy names (`Note (conflict 2026-12-04 laptop).md`) | Text convention parsed by `delu-sync/src/resolve.rs` | Lives inside users' notes for good. |
| Frontmatter `id:` (ULID) and the relation keys Confirm will write | None | In the user's files; other tools read them. |
| Eval cassettes (`CASSETTE_VERSION = 1`) and reports (`version: 1`) | An integer field | Replay refuses another version (a test feeds it `version: 2`). Dev only. |
| Secrets file fallback (`delu-native/src/file_secrets.rs`) | `VERSION = 1` | Local only. |

## 2. The scheme: SemVer 2.0, in 0.x, with data formats kept apart

One app version, `MAJOR.MINOR.PATCH`, following [Semantic Versioning 2.0.0](https://semver.org/). Item 4 of the spec says that in 0.y.z "anything MAY change at any time". We choose to be stricter, because users sync files between devices (section 6). Cargo's own rule for 0.x helps: only the left-most non-zero component marks an incompatible change, so in 0.y.z a bump of y is "breaking" and a bump of z is "compatible" ([Cargo SemVer reference](https://doc.rust-lang.org/cargo/reference/semver.html)).

We start at 0.1.0 and make the patch release the normal release. git-cliff can be set to exactly this reading of 0.x (`features_always_bump_minor = false` and `breaking_always_bump_major = false`: a feature bumps the patch and a breaking change bumps the minor while the major is 0), so the generator agrees with Cargo and with us.

Two numbers, never mixed:

- the **app version** (this section), what a person reads in About;
- the **data format epoch** (section 6), what decides whether two devices can share a vault.

Calendar versioning was considered and not chosen: CalVer "does not signal breaking changes" (calver.org says so), and signalling an incompatible data change is the one job our version must do. See the research note.

### Forms of the version string

| Channel | Example | Where the suffix comes from |
|---|---|---|
| stable | `0.1.3` | the tagged commit's `Cargo.toml` |
| beta | `0.2.0-beta.1` | the tagged commit's `Cargo.toml` (cut on a release branch, section 7) |
| nightly | `0.2.0-nightly.20261204` | `scripts/version.sh nightly-env` sets `DELU_PRERELEASE`. The base is the *next* version from `git cliff --bumped-version`, so it sorts above the last stable and below the coming release |
| local build | `0.1.0` | the checkout's `Cargo.toml`; its stamp adds the build time and commit |

Build metadata is `<YYYYMMDD>T<HHMM>Z[.<sha7>[-dirty]]`: the UTC time of the build, then the commit (none at a release tag). It appears in About, `delu version`, every artefact name, the web stamp and bug reports. SemVer ignores it for ordering, and it never goes into a User-Agent.

## 3. One source of truth

**The root `Cargo.toml` `[workspace.package].version` is the source.** It exists, every release tool understands it, the 13 crates already inherit it, and Cargo fails loudly when it is wrong. A plain `VERSION` file would be a second place Cargo does not read.

Scripts (written; section 14 lists them, [docs/development/versioning.md](../development/versioning.md) the build side):

- `scripts/version.sh print` prints the version. `scripts/version.sh set X.Y.Z[-pre]` rewrites it everywhere in one pass. `scripts/version.sh stamp` prints the build stamp (`X.Y.Z+<YYYYMMDD>T<HHMM>Z.<sha7>[-dirty]`, and `X.Y.Z+<YYYYMMDD>T<HHMM>Z` at the release tag), `build-time` the UTC time, `build-number` the Android code, and `artifact` every artefact file name.
- `scripts/version.sh check` fails if any copy differs from the root, or an artefact name or bundle manifest drifts; CI runs it as `version-drift` (`cargo xtask guard version`).
- Everything else reads the version and never types it.

| Consumer | Mechanism |
|---|---|
| Root crates | `version.workspace = true` (unchanged) |
| `apps/delu-pad/Cargo.toml`, `crates/delu-doc`, `apps/delu-cli`, both `Cargo.lock` files | `version.sh set` rewrites them; `check-version.sh` guards them |
| About box, log line, self-test | Go through one `BuildInfo` in the app (version, channel, stamp). The version and channel come from `env!("CARGO_PKG_VERSION")` and `option_env!("DELU_PRERELEASE")`; the whole stamp from `option_env!("DELU_STAMP")`, which the build scripts export. About shows the raw stamp with a Copy button and the build time beneath it in UTC (`Built 2026-12-07 04:12 UTC`). The web build exports nothing: `buildinfo` reads the page's meta stamp once at startup. No `git` or clock in `build.rs`: builds stay hermetic and fast. |
| macOS `Info.plist` (written by `release.sh` and `mac-app.sh`) | `CFBundleShortVersionString` = the numeric core `X.Y.Z` (Apple wants up to three integers, so no `-beta.1`). `CFBundleVersion` = the build number, the same integer as the Android code. `DeluVersion` = the full build stamp, for About and the cask. |
| Android | `build.gradle.kts` takes `-PdeluVersionName` and `-PdeluVersionCode` from `scripts/android-build.sh` and fails when they are missing. No literals in the file. |
| Web | `platforms/web/build.sh` writes `version.json` (`{"version","channel","commit","commit_date"}`, about 120 bytes) and `<meta name="delu-version">` to `index.html`, and the page logs one `Delupad <stamp>` line in the console; the debug API gains `__delu.version()`. The stamp carries the UTC build time, so `SOURCE_DATE_EPOCH` makes the output reproducible. The PWA manifest has no version field and gets none. |
| User agent to providers | The app builds one string `delu-pad/<version>` (full SemVer; no build id, OS or device) and passes it into `delu-llm`'s factory as an argument; the crate stops reading its own `CARGO_PKG_VERSION`. This fits the rule that core crates take inputs and do not look around. Browsers forbid setting `User-Agent`, so the web build sends none. Sending it to every provider rather than only OpenCode Go is a privacy call; recommended: keep today's behaviour (BRIEF: no telemetry). |
| Release notes, tag, GitHub release, cask | Derived from what `version.sh print` gives. |

### Android versionCode: a strictly increasing build number

Android blocks downgrades by comparing the integer `versionCode`, so it must only grow, and Google Play documents a cap of 2,100,000,000. A scheme derived from the version (the original `major*1e8 + minor*1e5 + patch*100 + slot`) repeats for two builds of the same version, so `adb install -r` of a newer commit could be refused. The code is therefore the commit count:

```text
code = 1_000_000 + git rev-list --count HEAD
```

The base is above every code the old scheme ever shipped (0.1.0 was 100099, and a build with that code is already installed on the owner's phone; Android refuses a lower one as a downgrade). The count on top grows with every commit, the version never enters it, and the result stays far under the cap; the same integer is the macOS `CFBundleVersion`. A tree with no git history cannot count commits and fails the build instead of issuing a code that may go backwards. **Nightly** is a separate Android app id (`app.delu.pad.nightly`) with its own code space (the quarter hour of the UTC day, section 14), so it installs beside stable and never competes with it. The full names and metadata are in [docs/development/versioning.md](../development/versioning.md).

## 4. Do the crates share the app version?

**Yes: lockstep, one version for the workspace and the app.** The crates are unpublished, so no consumer needs a crate-level promise; the interface users depend on is the file formats, versioned separately. One number answers "what build is this" in a bug report. The cost is that a release touches 13 manifests and the lock file, which `version.sh` does in one pass.

The per-crate view is kept by commit scopes (`feat(delu-ai): …`), which git-cliff can filter.

Revisit if a crate is ever published (`delu-md` or `delu-annot` as libraries for other tools). That crate then gets its own version and tag prefix, and release-plz becomes worth adopting for it.

## 5. What counts as patch, minor and major in 0.x

Rule of thumb: **a patch is anything a user can safely install over the last one on any device; a minor is anything that asks the user, or their other devices, to do something; there is no major until 1.0.**

| Level in 0.x | Means | Commit |
|---|---|---|
| Patch (0.1.0 to 0.1.1) | New features, fixes, performance work, copy, prompts, additive data changes that older versions ignore without loss | `feat`, `fix`, `perf` |
| Minor (0.1.x to 0.2.0) | A breaking change to a data-format promise (an epoch bump, 6.3), a removed or renamed shortcut or setting, a reset of user preferences, a dropped platform, or a milestone the owner names (a phase of the BRIEF roadmap) | `feat!` or `fix!`, or a `BREAKING CHANGE:` footer |
| Major (0.x to 1.0.0) | The 1.0 decision (section 12) and nothing else | owner only |

After 1.0 the usual meaning applies (feature is minor, breaking is major), which is git-cliff's behaviour once the major is above 0.

Delu cases:

| Change | In 0.x | After 1.0 | Why, and what travels with it |
|---|---|---|---|
| A reader **prompt** change | Patch | Minor | Touches token efficiency. Put before and after numbers from `cargo run -p delu-evals` (precision, cost per run, cache read share) in the commit body and the release notes. A prompt or JSON-schema change makes the prompt cache cold once: say so. Never a major, because it cannot reach a note (Article 5). |
| A **sidecar format** change, additive (new optional field or event type) | Patch | Minor | Only after the lossless-merge fix (6.2) has shipped. No epoch bump. |
| A sidecar change old versions cannot read safely (a field's meaning changes, a field goes, the fold changes, a path moves) | **Minor** and an epoch bump | Major | The two-release rollout in 6.3. |
| A **new provider** | Patch | Minor | Needs an eval run and a price in `cost.rs` (a model with no price is refused). Key storage unchanged. |
| The **graph v2 AI relations** (proposals, the `relations.jsonl` sidecar, Confirm writing a frontmatter key) | **Minor** | Minor | A milestone. A new sidecar older versions ignore (forward-safe), and the first AI-prompted write near a note, which Article 5 confines to one user-confirmed key. After release the frontmatter key names are a promise to other tools: renaming one is a breaking change. |
| A shortcut or setting renamed or removed | Minor | Major | Muscle memory and saved preferences. |
| An internal crate API change | Nothing | Nothing | Lockstep and unpublished. |
| A change that regresses a CONSTITUTION budget | Written justification and sign-off in the PR before it merges | same | Not a version question; the release notes show it (section 11). |

## 6. Data formats: versioned apart from the app

Users sync vaults between a laptop, a phone and a browser tab that may run different versions, because Syncthing, iCloud and git do not wait for anyone to update. The app version tells people what they run. The format epoch decides whether two devices can safely touch the same files.

### 6.1 The classes of data

| Class | Examples | Versioning rule |
|---|---|---|
| A. The user's notes | `*.md`, frontmatter, the `id:` line, relation keys | **No version.** Delu is a guest. Saves splice only the edited block. Any Delu version reads any note. |
| B. Synced sidecars | `.delu/annotations/*.jsonl`, `.delu/graph/relations.jsonl`, `.delu/graph/views.jsonl` | An **epoch** integer (6.3). Open schema inside an epoch (6.2). |
| C. Derived caches | graph vectors, kNN, layout, search and embedding indexes (app data or OPFS) | A version in each manifest. A mismatch means **drop and rebuild**. Never synced, no promise. |
| D. App-private state in the library | `.quiet/` (`store::FORMAT = 6`), device meta shards | Keeps its own counter and rules in `docs/architecture/FORMAT.md`: older builds refuse a newer format; a synced library stays at its format until asked. It does not reset to 1 and is not tied to the app version. Folding it under the epoch is a later clean-up, not a 0.1.0 task. |
| E. Test and tool files | eval cassettes, eval reports, the dev secrets file | An integer in the file. Bump it when the shape changes and regenerate the baseline in the same commit. No user promise. |
| Text conventions | the `> [!conflict]` callout, `Note (conflict DATE device).md` | The parser accepts every form ever written, for good. The writer may change. |

### 6.2 Open schema inside an epoch, and a bug to fix first

Inside one epoch, changes are **additive only**: a new optional field, a new event `type`, a new file. Readers ignore what they do not know and **keep it byte for byte when they rewrite the file**. [sync-protocol.md](sync-protocol.md) already promises the first half.

**The code does not keep the second half.** In `crates/delu-annot/src/log.rs`, `Event` is a closed enum (`#[serde(tag = "type")]`). A line with an unknown `type` fails to parse. `merge_logs` then drops it (its doc says "malformed lines dropped") and re-encodes the rest through the typed struct, which also loses unknown fields. So if a newer device writes a new event type and an older device runs the in-app merge, **the older device deletes the newer device's events**. Git's `merge=union` is line-based and safe; the in-app merge is not.

Fix, before any additive format change and before the 0.1.0 tag: parse each line to a `serde_json::Value` first, key it by `event_id`, keep the raw line for anything the typed `Event` cannot read, and make `fold` skip it. Add a test: a log with an unknown event and an unknown field survives `merge_logs` unchanged. `relations.jsonl` follows the same rule from day one. The cost is one extra parse per line on merge, which runs on sync and not on the typing path; measure it with the annotation merge test or bench when it is done and record the number in the commit.

### 6.3 The epoch

A vault gets `.delu/format.json` with `{"epoch": 1}`. A missing file means epoch 1, so every vault made today is already valid. The file merges by taking the larger number (one more rule in `delu-sync`'s `classify`).

Each build knows `READS_UP_TO` (the highest epoch it can read) and `WRITES` (the epoch it writes). Promises:

1. **Backward: a newer app opens every older vault.** It migrates only when the migration is lossless and safe to repeat after a crash. Before its first write it copies what it will change into local app data (not into the vault, where sync would spread the copy), kept 30 days, as the fork does with `before-folders-4/`.
2. **Forward: an older app meeting a newer vault never damages it.** If the vault's epoch is within `READS_UP_TO` it works normally and keeps unknown content (6.2). If higher, it opens the vault **read-only** with one calm banner ("This vault was updated by a newer Delupad. Update this device to edit it."). It writes no sidecar, deletes nothing, re-anchors nothing. No refusal screen: the user can still read their notes.
3. **Expand, then contract.** Epoch N+1 arrives in two releases. Release X *reads* N+1 and still *writes* N. A later release, at least 30 days after X, *writes* N+1. Devices get a window to catch up.
4. **Raising the epoch is a prompt in a synced vault.** The app asks once ("Other devices need Delupad 0.4 or later") and shows the minimum version. It never bumps silently; this is the lesson of the fork's "a library in a synced folder stays at its format".
5. **Pre-releases never advance an epoch.** A beta or nightly writes the epoch of the latest stable. Only the stable release that finalises a format may move a vault. A real vault is not a test bed.
6. **A support window.** Devices up to two minor versions or 90 days apart share a vault without loss. Beyond that the older device may be read-only. Every minor's notes say so.
7. **Release notes always carry the format line**: "Data format: epoch 1 (unchanged)" or "epoch 2 (new; older versions open this vault read-only; minimum app 0.4.0)".

What bumps an epoch: a changed meaning of an existing field, a removed field, a changed fold, a required new file, a moved path. Everything additive does not.

### 6.4 Writes into notes are a public interface

Frontmatter keys Delu writes (the `id:` line, the relation keys from Confirm) are read by Obsidian plugins, Dataview and scripts. Treat their names and shapes as a public API: after release, changing one is a minor in 0.x with a migration offered and a major after 1.0. Article 5 stays the outer wall: no format may carry model-written text into a note.

## 7. Channels and pre-release tags

| Channel | Who | Built from | Tag | Notes |
|---|---|---|---|---|
| **stable** | everyone, the default | the release commit | `v0.1.3` | Signed later. The only channel that may move a vault's epoch. |
| **alpha** | the owner only, on their own devices (Mac, Pixel, Surface) | `main` | `v0.2.0-alpha.1` | Carries the embedded key. **Local only** (added 13 Dec 2026): built here, delivered over the tailnet, never uploaded or hosted anywhere and never in a feed. |
| **beta** | opt-in testers | `main` via `just owner-release --beta` (a `release/X.Y` branch only if a public beta later needs freezing) | `v0.2.0-beta.1` | Only for minors (milestones, epoch bumps). Patch releases go from main with no beta. **Active now for the beta (13 Dec 2026): never carries a key, and the only hosted channel (through the release feed; see [release-feed.md](specs/release-feed.md)).** |
| **nightly** | the owner and agents | main, when CI is green and there are commits since the last build | rolling tag `nightly` | Desktop and web only. Own bundle id (`app.delu.pad.nightly`) and data folder. Web on its own subdomain: OPFS is scoped to the origin, so a sub-path would share data with stable. |

Zed (stable, preview, nightly), Ghostty (stable plus a rolling `tip` build) and Lapce (releases plus a rolling `nightly` pre-release) use this pattern. Stable and nightly as before; `alpha` and `beta` (13 Dec 2026) are pre-release channels on the next minor's line, with separate counters (`alpha.N` < `beta.N` < the stable core), cut from `main` by `just owner-release` (`scripts/release-internal.sh`): alpha by default for the owner's own devices, beta for the beta. The Pixel test APKs agents install while testing are neither channel and keep the plain build stamp. Details and sources: [docs/development/versioning.md](../development/versioning.md#owner-releases).

## 8. Changelog and release notes

Two documents for two readers.

1. **`CHANGELOG.md`**, for developers and agents: generated by git-cliff from Conventional Commits, grouped by type, then scope. `chore`, `ci`, `style` and merges are hidden; `docs` and `test` shown collapsed. Non-conventional commits are filtered out (`filter_unconventional = true`; the history has a few `Merge branch …` lines and one `Squashed 'app/' …`).
2. **`docs/releases/X.Y.Z.md`**, for users, in plain English: short, past tense, no crate names; what you can do now, what got better, what you need to know. It is the body of the GitHub release when the owner makes one by hand (section 9.2), and the text of the app's "What's new" card (the app is English-only, so this replaces the compiled-in Quiet notes in `changelog.rs`). A person writes it, or an agent drafts it and the owner reads it. It is never auto-published.

To make the second cheap without a file per change (the changesets idea), a commit with a user-visible effect carries a footer:

```text
feat(delu-reader): margin notes fade in over 160 ms

Release-Note: Margin notes now fade in softly instead of appearing at once.
```

git-cliff reads footers, so the DAG drafts the user section from `Release-Note:` lines; commits without one stay out of the user notes. Two more footers: `Data-Format: epoch 2` (puts the commit under "Your files" and triggers the minor-bump check) and `Budget-Waiver: <link>` (section 11).

Each `docs/releases/X.Y.Z.md` has fixed sections: *What's new*, *Fixed*, *Your files* (the data-format line, always present), *Budgets* (section 11), *Known issues*.

## 9. Tags and the release flow

Tag: `vX.Y.Z`, annotated (signed once a key exists). One tag per release for the whole repo, matching the lockstep decision. A stable tag is never moved; a mistake is fixed by the next patch.

Release commit: `chore(release): v0.1.1`, holding only the version bump (every file in section 3), `Cargo.lock`, `CHANGELOG.md` and `docs/releases/0.1.1.md`.

Owner releases (alpha and beta alike) use the same shape with two differences: the subject is `chore(release): 0.2.0-alpha.1` or `chore(release): 0.2.0-beta.1` (no `v` prefix, plus a `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` trailer), and the annotated tag stays local - the script never pushes, publishes, uploads or deploys (alpha is local-only by construction; a beta reaches its feed only through the separate feed step), so section 9.2's manual publishing is untouched.

### 9.1 Two Dagu DAGs, so publishing is a separate, deliberate act

The repo already runs CI and the web release through Dagu (`cicd/`). Sketch in the style of the existing files. The step syntax follows `cicd/ci.yaml`; the `params` and `output` keys were read in Dagu's docs but **not run**, so validate on first use:

```yaml
# cicd/release-prepare.yaml: everything up to a reviewed release commit. Publishes nothing.
description: Compute the version, run every gate, collect budgets, draft notes, make the release commit.
working_dir: ..
shell: /bin/bash -eo pipefail
params:
  - CHANNEL=stable          # stable | beta
  - VERSION=                # empty: use git-cliff's bumped version
steps:
  - name: preflight
    run: 'test -z "$(git status --porcelain)" && scripts/check-version.sh'
  - name: version
    depends: preflight
    output: NEXT
    run: 'v="${VERSION:-$(git cliff --config cicd/cliff.toml --bumped-version | sed s/^v//)}"; echo "$v"'
  - name: gates
    depends: version
    run: scripts/ci-local.sh          # fmt, clippy, tests, wasm32, evals, app gates
  - name: web
    depends: gates
    run: 'dagu start cicd/release-web.yaml'   # size report
  - name: budgets
    depends: web
    run: 'scripts/release-budgets.sh "${NEXT}"'   # docs/releases/budgets/<version>.json and the table
  - name: notes
    depends: budgets
    run: 'git cliff --config cicd/cliff.toml --unreleased --tag "v${NEXT}" -o CHANGELOG.md && scripts/draft-release-notes.sh "${NEXT}"'
  - name: review-gate
    depends: notes
    # Fails until a human edited the draft: no DRAFT marker, a Budgets table with no blank cell.
    run: 'scripts/check-release-notes.sh "${NEXT}"'
  - name: bump
    depends: review-gate
    run: 'scripts/version.sh set "${NEXT}" && cargo update -w && git commit -am "chore(release): v${NEXT}"'
```

```yaml
# cicd/release-publish.yaml: run by the owner after reading the release commit.
description: Tag and push. Nothing else runs on GitHub.
params:
  - VERSION
steps:
  - name: tag
    run: 'git tag -a "v${VERSION}" -m "Delupad ${VERSION}" && git push origin HEAD "v${VERSION}"'
```

A nightly is a smaller DAG: compute the next version, run the gates, build, move the `nightly` tag. It does nothing when there is nothing new, and it runs on an event or a manual start, never on a polling timer on a laptop (power budget).

### 9.2 Publishing to GitHub: manual, not automated

Nothing is published from GitHub. The only GitHub Actions workflow is `.github/workflows/ci.yml`, which checks pull requests and `main` (no signing, no release build, no secrets, read-only token; root AGENTS.md), and no workflow that releases may be added. The tag that `cicd/release-publish.yaml` pushes is the whole automated publish.

If the owner wants a GitHub release for a tag, the owner makes it by hand, from artifacts already built and checked locally:

```sh
gh release create "vX.Y.Z" --draft --notes-file docs/releases/X.Y.Z.md <artifacts and their .sha256 files>
```

Add `--prerelease` when the tag contains a `-`, except for a numbered beta: the beta installer reads `releases/latest/download`, which GitHub serves only for the newest normal (non-prerelease) release, so a beta is published as a normal release marked latest. `scripts/beta-upload.sh --go` does that for a beta (draft with the files and a generated `SHA256SUMS`, a check that GitHub kept the file names, then publish; `platforms/beta-host/README.md`), and the owner runs it only after "go". The owner reviews the draft and presses Publish. The cask update and the web deploy are not automated either; each is a manual step when it exists.

### 9.3 Signing and notarisation: later, in this order

Nothing is signed for 0.1.0, and no secret enters the repo or the environment (CLAUDE.md). Later steps, each independent:

1. **macOS**: Developer ID signing and `notarytool` already exist in `release.sh`. Run it as a Dagu step on the owner's Mac with a keychain profile, then the manual `gh release upload` of section 9.2. No certificate in GitHub secrets. The staple and `spctl` checks stay.
2. **Windows**: Authenticode through the fork's `sign-windows-file.ps1`, with a certificate the owner picks (BRIEF risk table: sign from the first public build).
3. **Android**: a release keystore kept off the repo; Play upload after that.
4. **Updater signature**: a new minisign key for Delu (`packaging/update-key.pub` is upstream's). The updater stays off until the key exists (`update::newer` already orders `-beta.1` before `-beta.2`, via the `semver` crate; see section 14).
5. **Provenance**: signed tags, then artifact attestations.

## 10. Tool choice in one paragraph

git-cliff for the changelog and the next-version calculation. A small `version.sh` for the places Cargo cannot reach (the excluded `app/` workspace, Gradle, the plist). Dagu for the CI and the local release, with no GitHub Actions. Not release-plz, cargo-release or cargo-dist as the driver: they assume crates on a registry or plain binaries, and none of them sees a second workspace, Android or a plist. Details and runners-up are in the research note.

## 11. CONSTITUTION budgets in every release's notes

The preamble forbids a silent regression of the four core values. Releases are where slow drift shows, so each notes file has a **Budgets** table, filled by `scripts/release-budgets.sh` and a person, and checked by the DAG:

| Metric | Budget | Status | Where the number comes from |
|---|---|---|---|
| Web wasm, raw and brotli; web folder | under 30 MB | stated | `size-report` in `cicd/release-web.yaml` |
| Desktop installer, APK | 30 MB, 60 MB | proposed | size of the artifact |
| Idle memory, 5k notes | under 150 MB | stated | `tools/perf/idle_probe.py` (manual, reference Mac) |
| Idle CPU, timers and wake-ups | 0 % | stated | `idle_probe.py` (manual) |
| Typing latency P50, P95, max | under 8 ms | stated | frame harness, `docs/architecture/PERFORMANCE.md` (manual) |
| Cold start to typing | under 400 ms | stated | `tools/perf/launch` (manual) |
| Reader cost per run, Haiku and Sonnet, cache read share | 0.001 USD, 0.01 USD, 80 % | stated, proposed | `delu-evals` mock baseline now; a live run once keys exist |
| Data format | | | the epoch line (6.3) |

Columns in the release file: budget, status, this release, last release, verdict.

Rules:

- Every cell holds a number or the words "not measured". A blank fails the check. The previous release's cell is carried so the gap stays visible.
- A row is **worse** when it moved the wrong way beyond the metric's tolerance (the evals comparison already uses 0.02). A worse row needs a `Budget-Waiver:` footer on a commit in the release, pointing to the written justification and the owner's sign-off, as the preamble requires. A reviewer cannot waive it, and the DAG does not pass without it.
- The numbers also go to `docs/releases/budgets/X.Y.Z.json` so the next release compares data, not prose.
- The 0.1.0 table is the baseline, using the figures CONSTITUTION already records (148.9 MB idle on 2,001 notes, 28.5 MB web folder, P50 5.06 ms typing, 0.43 to 0.59 s first window). Where those are over budget today (cold start, idle memory headroom, 1.5 MB of web headroom) the notes say so plainly.

## 12. What 0.1.0 means, and what 1.0 needs

**0.1.0: "Foundation".** The first tagged build. Not public. The writing app, annotations and sync exist and are measured, and the reader runs on the mock.

In: the desktop app (macOS compiled) and the web build; opening a folder of Markdown with byte-faithful saves; wikilinks and backlinks; highlights and margin notes in sidecar logs that survive edits and re-anchor; folder sync with the three-way merge and conflict callouts; built-in git sync on desktop; Delu on the connected provider with its gates, budgets and caps (with none connected it makes no reads); the evals harness and baseline in CI; the CONSTITUTION baseline in the notes.

Out, and said so in the notes: live AI (deferred by the owner), the Android UI, the idea graph, the command palette and status bar still open in [spec-checklist.md](spec-checklist.md) (73 of 273 rows verified on 4 Dec 2026), Windows and Linux runs (deferred).

Exit checklist for tagging 0.1.0:

1. The 6.2 fix is merged and tested (no loss of unknown events).
2. `.delu/format.json` epoch 1 is written and read, and the read-only fallback is tested with a fake epoch 2.
3. App crates and Android are at 0.1.0 through `version.sh`; `changelog.rs` no longer holds Quiet's notes; About shows 0.1.0.
4. `scripts/ci-local.sh` is green, including the wasm32 builds.
5. `docs/releases/0.1.0.md` exists with a filled Budgets table.

**1.0.0** is the owner's call. The proposed bar:

- Live bring-your-own-key AI on at least two providers, meeting the BRIEF phase 3 exit (eval precision at least 70 %, dismissal under 50 % in the owner's use), with Article 5 intact.
- Every CONSTITUTION budget "stated" and met, or "measured" and not regressed, on the reference setups. Today cold start, idle memory headroom and web size headroom are not.
- No "missing" row in scope in the spec checklist; every row done-verified, or deferred with the owner's agreement.
- Desktop, web and Android shipped from signed builds, with the Windows and Linux plan the BRIEF promised (or an owner decision moving it).
- The epoch rules exercised by one real migration, with a mixed-version sync test in CI.
- No upstream Quiet text, URLs, bundle names or notes left in anything a user sees.

From 1.0 the table in section 5 shifts one column right.

## 13. Follow-up work this implies (none of it done)

Superseded by section 14. Every item below was done as recorded there, with the differences that section notes.

In order, one small commit each (all done, see section 14):

1. `scripts/version.sh`, `check-version.sh`, and a step in `cicd/ci.yaml`.
2. Empty Quiet's notes from `changelog.rs`, then reset the `app/` manifests and Android to 0.1.0 through `version.sh`.
3. `BuildInfo` in the app; the user agent passed into `delu-llm`'s factory as an argument.
4. The web stamp in `platforms/web/build.sh` and `__delu.version()`. Measure: bytes in the size report.
5. Lossless merge in `delu-annot` and `.delu/format.json`, with the read-only fallback test. Measure: merge time.
6. `cicd/cliff.toml`, the two release DAGs, `release-budgets.sh`.
7. Rename the `quiet-md-*` artifacts; make `update-cask.sh` accept pre-releases and Delu's URL.
8. `update::newer` ordering of numbered pre-releases, before any updater is turned on.

Each commit that touches build scripts runs `scripts/ci-local.sh`. None touches the typing path, so the frame benchmark is not needed. Items 4 and 5 are the only ones with a measurable cost; record their numbers in the commit message.

## 14. Implementation notes (4 Dec 2026)

What was built, and where it differs from the sketch above.

- **One script, `scripts/version.sh`** (also `just version`): `show`, `print`, `core`, `stamp`, `build-time`, `build-id`, `build-number`, `artifact`, `validate`, `set X.Y.Z[-beta.N]`, `check`, `gradle-args`, `nightly`, `nightly-env`. The proposed `check-version.sh` is `version.sh check`; CI runs it in `cicd/ci.yaml` (`version-drift`). It covers the root and app manifests, both lock files, the web test crate, the Windows installer script, Gradle, the bundle scripts and every artefact name. The app crates, `Cargo.lock` and Android were reset from the fork's 0.2.1 to 0.1.0.
- **Android:** `build.gradle.kts` has no version literal; it fails without `-PdeluVersionName` and `-PdeluVersionCode`, which `scripts/android-build.sh` passes. Since 6 Dec 2026 `versionName` is the build stamp and `versionCode` is `1_000_000 + git rev-list --count HEAD`: strictly increasing, and above the retired scheme's 100099 already installed, so an upgrade is never a downgrade. `cargo xtask guard version` fails a code at or below that floor. Since 7 Dec 2026 the stamp carries the UTC build time (`X.Y.Z+YYYYMMDDTHHMMZ.sha7[-dirty]`, `X.Y.Z+YYYYMMDDTHHMMZ` at the tag).
- **macOS:** `scripts/mac-app.sh` and `scripts/release.sh` write `CFBundleShortVersionString` = X.Y.Z, `CFBundleVersion` = the build number (the Android code), and `DeluVersion` = the stamp, time included. The zip, dmg and dSYM zip carry the stamp in their names; the bundle keeps the name `Delupad.app`.
- **Nightly:** `X.Y.Z-nightly.YYYYMMDD+YYYYMMDDTHHMMZ.sha`, where X.Y.Z is the version in Cargo.toml while it has no tag, else the next patch (so it sorts above the last stable and below the coming release). Its own app id (`app.delu.pad.nightly`, bundle id the same) and its own Android code space: `(YYYYMMDD - 20000000) * 100 + slot`, with the slot the quarter hour of the UTC day (0 to 95), so a later nightly has the larger code. `nightly-env` prints `DELU_PRERELEASE`, `DELU_BUILD_ID`, `DELU_BUILD_TIME`, `DELU_BUILD_NUMBER`, `DELU_STAMP` and `DELU_NIGHTLY_VERSION`; `cicd/nightly.yaml` takes them once and sources `target/nightly-env` into both build steps, so the web page and the bundle name one time. `DELU_PRERELEASE` and `DELU_STAMP` reach the app through `option_env!` (`apps/delu-pad/src/buildinfo.rs`); no `build.rs` calls git or the clock.
- **Where the version shows:** About (the raw stamp, a Copy button and `Built 2026-12-07 04:12 UTC`), `delu version`, the log's start line, the web stamp (`version.json`, `<meta name="delu-version">`, one console line, `__delu.version()`; about 85 bytes in the output folder, about 40 in index.html), and the provider user agent (`delu-pad/<version>`, passed into `delu_llm::client_for` as an argument).
- **What's new:** Quiet's notes are gone from `apps/delu-pad/src/changelog.rs`. The card reads a table of Delu's own "What's new" lines, one entry per release, and a test requires each entry to equal the same section of `docs/releases/X.Y.Z.md`. A version with no entry shows no card.
- **Epoch:** `delu_annot::format` (`Epoch`, `Support`, `Access`, `Channel`), `delu_core::{vault_access, stamp_vault}`, `delu-sync` classifies `.delu/format.json` as `EpochMax` and `delu-git` merges it. In the app, `SidecarVault` opens read-only when the epoch is newer (or the file is unreadable), writes nothing under `.delu/`, and the reader's status line says "This vault was updated by a newer Delupad. Update Delu to edit it." The file is created on the first sidecar write; it is never rewritten. A pre-release writes the stable epoch. The raise is built: `Support::raise_to` decides, the app prompts once per launch in a synced vault whose epoch is behind what this stable build writes (mockup `design/mockup-epoch-raise.html`, user-facing words say "format version"), and `raise_epoch` first copies the synced sidecars into app-data `format-backups/before-format-<n>-<ms>/` (kept 30 days; a failed backup raises nothing), then writes the new epoch. Nothing raises one at 0.1.0: `Support::CURRENT` still writes epoch 1, so the prompt is unreachable in a shipped build until a release ships an epoch-2 table (the render test drives it through a test-only override).
- **`update::newer`** follows SemVer precedence via the `semver` crate (already in the tree through `rustc_version`; MIT/Apache-2.0, so `cargo deny` passes): `-beta.2` above `-beta.1`, `-beta.10` above `-beta.2`, the section-7 channel order (`alpha.N` < `beta.N` < `nightly.YYYYMMDD` < `rc.N` < stable, a pre-release of the next core above the last stable) table-tested pairwise, build metadata ignored, and anything not strict SemVer never newer. It also treats `-rc.2` as newer than `-rc.1`, which the old code did not. The updater stays off; `newer` serves the What's new card.
- **Updater built, off until Developer ID + notarisation (14 Dec 2026).** The opt-in release feed (Sparkle 2 appcast on macOS, signed `beta.json` elsewhere; `docs/spec/specs/release-feed.md` §14 items 6–8) is implemented behind the `updater` cargo feature — Settings switch off by default, daily-at-most checks from launches, Ed25519-verified feed and artifacts — but compiled out of every shipped build: `cargo xtask guard no-updater` proves beta, release, web-release and personal graphs carry no check, no row and no Sparkle. Testers update by hand (new dmg / install script) until then. What flips it on: Developer ID signing + notarisation in `scripts/release.sh`'s signed path deliberately passing `--features updater` with the injected feed config, the guard updated in the same change, and a real-machine beta.N → beta.N+1 acceptance run. The feed URL and release public key are injected at build time from the untracked `.release-feed-local.sh`, never hard-coded in tracked files.
- **Changelog and notes:** `cicd/cliff.toml` (CHANGELOG.md, 0.x bump rules), `cicd/cliff-notes.toml` (footers only), `docs/releases/` (README with the footer and waiver rules, `TEMPLATE.md`, `0.1.0.md`, `budgets/0.1.0.json`), `scripts/draft-release-notes.sh`, `scripts/release-budgets.sh`, `scripts/check-release-notes.sh`. git-cliff was not installed where this was written, so `cliff*.toml` have not been run; the scripts were tested with a stub.
- **Release flow:** `cicd/release-prepare.yaml`, `cicd/release-publish.yaml`, `cicd/nightly.yaml`. The GitHub Actions workflows that first held the tag build (`release.yml`, `nightly.yml`, `ci.yml`) were removed on 4 Dec 2026: CI and releases run only through the Dagu DAGs, and nothing publishes to GitHub on its own (section 9.2). A new, check-only `.github/workflows/ci.yml` was added on 20 Dec 2026 before the repository goes public. Signing and notarisation stay the documented TODOs of section 9.3. The Dagu files pass `dagu validate` and `dagu dry`; none has run. No tag, release or push was made.
- **Still open from section 13:** nothing blocks the 0.1.0 tag. The lossless merge landed on main, the artifacts are named `delu-pad-*`, and the updater was removed (`update::newer` stays, with the pre-release ordering, for the What's new card and a future updater). The cask script returned 14 Dec 2026 as a manual tool (`scripts/update-cask.sh`: strict-SemVer versions including pre-releases, a beta defaults to the separate `@beta` cask per Homebrew's token convention, artefacts fetched from the `DELU_RELEASE_BASE_URL` variable, `--dry-run` prints the change offline; no tap file lives in this repo and nothing is published).
