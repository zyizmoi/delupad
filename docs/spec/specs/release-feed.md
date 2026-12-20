# A release feed and an opt-in in-app updater

*Written 13 Dec 2026. Status: owner decisions in §14 (13 Dec 2026, domain answered 14 Dec 2026). Phase 1 is built but ships switched off until Developer ID signing (§14 item 7). Builds on [BRIEF.md](../BRIEF.md), [CONSTITUTION.md](../../../CONSTITUTION.md) (Articles 2, 5 and 6), [VERSIONING.md](../VERSIONING.md) (§7 channels, §9 release flow, §9.3 signing order), [network.md](../../architecture/network.md), and the hosting decision in [delu-sync-deploy.md](delu-sync-deploy.md) §1 (the owner's existing Cloudflare account). The removed updater and its TODO are in [update.rs](../../../apps/delu-pad/src/update.rs).*

The owner asked what a release feed would look like, following industry practice. This spec designs one that Delupad can ship for the beta (macOS and Linux), and says how it grows to Android and the web. No code is proposed beyond the shape: §12 lists the work in order.

---

## 1. The answer in brief

**One signed JSON manifest per channel, on one HTTPS host on Cloudflare, checked only when the user turns it on.**

- The feed is one small file now — `beta.json`, the only hosted channel — naming the current release: version, per-platform artifacts (URL, size, SHA-256, signature), release notes, and an expiry. There is no `minimum_version` and no `rollout_percent` (§9.2–9.3). Alpha is never published (§9.1): there is no `alpha.json`, and no alpha build is ever uploaded. This is the Tauri and Velopack shape (§4.2), not a server API: any static host serves it, and uploading is just putting files in order (§11).
- The same manifest is signed as a whole with Ed25519, and every artifact is signed too. The app carries the public key pinned in the binary and trusts nothing unsigned, however the file arrived. TLS is the transport; the signature is the authority (§7).
- macOS uses **Sparkle 2 from the first build that updates itself**: an EdDSA-signed appcast generated from the same release-manifest source, installed through Sparkle's sandbox installer XPC service (§4.1, §5.1). No custom macOS swap updater is written.
- A Flatpak install never self-updates. Flatpak apps update through their OSTree remote (`flatpak update`); an app that replaces itself inside the sandbox breaks that contract and fights the user's package manager. The updater detects Flatpak and stands down (§5.3). The AppImage is the opposite: it carries its own update information and a zsync file, and replaces itself atomically (§5.2).
- Everything is off by default. No check runs until the user flips a Settings switch, at most once a day, with no identifier in the request (§8, §10). That is the TODO in `update.rs` kept word for word: opt-in, one allowlisted host, signature check, row in `network.md`.

Phases: **beta now** (manual install page first, then the opt-in updater: Sparkle 2 on macOS + AppImage on Linux, our own Flatpak repo), **after Developer ID** (notarised macOS builds; Sparkle stays), **after Android and web** (store and service-worker mechanisms, §5.4–5.5), **Flathub at 1.0** (§5.3), **Windows later** (§13). Detail in §13.

---

## 2. What exists today

| Piece | Where | State |
|---|---|---|
| Updater | `apps/delu-pad/src/update.rs` | Deleted with the fork's host. Only `newer(a, b)` (SemVer precedence, fixed to order `-beta.2` above `-beta.1`) and the TODO remain. No Settings row, no menu item, no network call |
| Version machinery | `scripts/version.sh`, VERSIONING §3 | One source of truth (root `Cargo.toml`), lockstep across crates and app, build stamps everywhere including the web `version.json`. The updater reuses `newer()` and the stamp; it types no version itself |
| Channels | VERSIONING §7 | alpha: owner's own devices, local only, never published. beta: active beta, the only hosted channel. stable/nightly are defined channels but not feed-hosted in this plan (§9.1) |
| macOS package | `scripts/release.sh` | Already builds both deliverables an updater needs: the `.dmg` (the download) and a `.zip` of the `.app` (the updater's package). Ad-hoc signed today (`SIGNING_IDENTITY=-`); Developer ID + notarisation is VERSIONING §9.3 step 1 |
| Linux packages | `platforms/linux/package-appimage.sh`, `platforms/linux/flatpak/app.delu.pad.yml` | AppImage (x86_64 and aarch64) and a personal Flatpak bundle exist today. Neither carries update information yet |
| Android signing | `scripts/android-keystore.sh`, `network.md` (platform hardening) | Release key in the macOS keychain, never a repo file or env var. This is the pattern §7 follows for the feed keys |
| Release flow | `cicd/release-prepare.yaml`, `cicd/release-publish.yaml`, `cicd/nightly.yaml` | Local Dagu DAGs; nothing runs on GitHub (VERSIONING §9.2). §11 adds one publish DAG after these |
| Release notes | `docs/releases/X.Y.Z.md`, `changelog.rs` | A person-edited file per release (What's new / Fixed / Your files / Budgets / Known issues) feeds both the tag page and the in-app "What's new" card. The feed links to this same text (§10.3) |
| Network rules | `cicd/network-allowlist.txt`, `network.md`, CONSTITUTION Article 5 rules 3–4 | A host not on the allowlist does not appear in shipped code; adding one needs a `network.md` row and the owner's sign-off. The feed host is the one new row this spec needs |

Data-format facts the updater must respect (VERSIONING §6):

| Format | Marker | Why the updater cares |
|---|---|---|
| Vault sidecar epoch | `.delu/format.json` `{"epoch": N}` | A release that raises the epoch: an older build opens the vault read-only and writes nothing (§9.3) |
| Library layout | `store::FORMAT = 6` in `crates/delu-doc/src/store.rs` | An older build refuses a newer format — protection that needs no forced update (§9.3) |

---

## 3. Principles

1. **Off until asked.** The check is a Settings switch, off by default, named in plain words with the host shown. Manual "Check now" is a separate, always-available user action (§10.1). This is CONSTITUTION Article 5 rule 3 ("nothing leaves the device unless the user turns it on") applied unchanged.
2. **Work from events, sleep at rest.** A check happens because the app launched or the user clicked — never because a timer fired in an idle app. At most once a day, and the one scheduled wake-up (if any) follows the reader's `next_wake` pattern: one wake at the exact due time, nothing between (CONSTITUTION Article 2).
3. **Signatures, not servers, decide.** Anyone can host the feed files; only the pinned key can make a client accept them. A compromised mirror, a stale CDN copy or a swapped artifact all fail closed (§7, §9.4).
4. **Never interrupt writing.** No modal on launch, no restart while a note is dirty, no download competing with a typing session the user did not start (§10).
5. **Each platform keeps its own contract.** macOS replaces its bundle, an AppImage replaces its file, a Flatpak does neither, Android and the web defer to their stores. One feed, several honest mechanisms (§5).
6. **A bad release must be recallable in minutes.** Yank by replacing one small manifest; the artifacts stay immutable underneath (§9.4).

---

## 4. The landscape, compared

### 4.1 Sparkle 2 appcast (macOS)

Sparkle is the standard macOS updater. The app polls an **appcast** — an RSS-style XML feed — whose `<item>` carries `sparkle:version`, an `<enclosure>` with the package URL and an **EdDSA (Ed25519) signature** over the archive, release-notes links, and optional gates (`sparkle:minimumSystemVersion`, critical-update and informational-update tags). The `generate_appcast` tool signs archives, writes each item's signature, and creates **delta updates** (per-version binary diffs) automatically; the archive is a zip/dmg/tar of the `.app` with symlinks preserved ([Sparkle publishing docs](https://sparkle-project.org/documentation/publishing), [delta updates](https://sparkle-project.org/documentation/delta-updates)). Sparkle 2 can also require the feed itself to be signed (`SURequireSignedFeed`).

For Delupad: the format is proven and the package `release.sh` already produces (a zip of the `.app`) is exactly Sparkle's input. The cost is the framework: Sparkle is Objective-C/Swift, embedded in a GPUI Rust binary through FFI, with its own UI and lifecycle. **Decision (owner, §14): adopt Sparkle 2 from the first build that updates itself** — EdDSA-signed appcast, sandbox installer XPC service, deltas from `generate_appcast` — generated from the same release-manifest source (§6.2), so publishing stays one step. This split is the platform-specific OS-integration case AGENTS.md allows (one shared code path across platforms, split only for platform-specific OS integration, reason said in the commit); the implementing commit must say why. No custom Rust macOS swap code is written; Linux keeps the Rust client (§5.2), and Sparkle's own appcast/signature tests replace a custom mac swap drill (§15).

### 4.2 Static JSON manifests: Tauri, Velopack, Squirrel

The dominant cross-platform pattern is a **static JSON file the client fetches and verifies**:

- **Tauri 2's updater** fetches one of several configured endpoint URLs (TLS enforced in production), where each endpoint returns JSON: `version`, `notes`, `pub_date`, and `platforms.<target>.<arch>` entries with `url` and `signature`. The public key is pinned in the app config (`pubkey`); the signature covers the package bytes. A dynamic server may instead answer per-request with `{{current_version}}`, `{{target}}`, `{{arch}}` substitutions ([Tauri updater docs](https://v2.tauri.app/plugin/updater)).
- **Velopack** (the maintained Squirrel successor) reads `releases.{channel}.json` from a `SimpleWebSource` — a plain static HTTP(S) location — with packages referenced by the feed; GitHub/GitLab/Gitea sources read release assets instead ([Velopack update sources](https://docs.velopack.io/integrating/update-sources)). Channels are separate feed files, which is the shape §6 takes.
- **Squirrel** (original) served `RELEASES` plus delta packages from a static directory; Velopack keeps the idea and adds signing discipline.

For Delupad: static JSON fits Cloudflare exactly (no server code, atomic by upload order, §11), one schema serves macOS and Linux, and the client logic is a few hundred lines of Rust the app already has the pieces for (HTTPS fetch exists for AI calls; `newer()` exists). **This is the recommended core (§6).**

### 4.3 AppImageUpdate and zsync (Linux, portable)

An AppImage can embed **update information** in its ELF section — a type and a target URL, e.g. a GitHub release or a zsync file ([AppImageUpdate site](https://appimage.github.io/AppImageUpdate/), [repository](https://github.com/AppImage/AppImageUpdate)). **AppImageUpdate** reads that block, fetches the `.zsync` control file, and downloads only the changed blocks of the file, then replaces the AppImage in place. No central repository is involved; the URL lives inside the artifact being replaced, so it cannot be redirected by a feed compromise — but the downloaded bytes still need our signature (§7), because the zsync file itself is only as trustworthy as its host.

For Delupad: embed update information pointing at our zsync URL when packaging (`package-appimage.sh`), generate the `.zsync` at publish time, and let either AppImageUpdate or our own updater apply it. Ours replaces the file atomically (§5.2); zsync gives us delta updates on Linux nearly free, which is one reason §9.5 says no to custom deltas elsewhere for now.

### 4.4 Flatpak: OSTree repo, flatpakref, and no self-update

A Flatpak is an OSTree repository: the publisher runs `flatpak build-update-repo` (optionally `--generate-static-deltas`), hosts the repo directory on any static web server, and users add it with a `.flatpakrepo` file (URL + GPG key) or install from a `.flatpakref` file (app id, branch, repo URL, suggested remote name, runtime repo) ([Flatpak hosting docs](https://docs.flatpak.org/en/latest/hosting-a-repository.html)). Flathub is the same machinery behind `flat-manager`. Updates then arrive through `flatpak update` like any other remote — verified by the repo's GPG key, applied by the system, rolled back by switching commits.

The ecosystem rule is absolute: **a sandboxed app does not replace itself.** Inside the sandbox the app cannot (and must not) write to `/app`; an updater that tried would need downloads outside the portal model and would corrupt the OSTree deployment. Every Flatpak app leaves updating to the remote. **Decision: the Delupad updater detects a Flatpak install and disables itself with a one-line explanation (§5.3); Linux updating for Flatpak users is our own self-hosted OSTree repo now, with a Flathub submission at 1.0 (§14).**

### 4.5 TUF: the threat model, borrowed not built

[The Update Framework](https://theupdateframework.io/) is a framework for securing update systems against compromised repositories and keys. Its roles — **root** (offline, signs delegations), **targets** (signs the artifact list), **snapshot** (pins one consistent set of targets metadata), **timestamp** (short-lived, prevents freeze) — exist to defeat named attacks ([TUF specification](https://theupdateframework.org/specification), [security page](https://theupdateframework.io/security)):

| Attack | What it is | Delupad's answer (§6–7) |
|---|---|---|
| Rollback | Repository serves an old, vulnerable manifest | Manifest carries a monotonic `version` and an `expires`; client refuses anything not newer than it has seen, and anything expired |
| Freeze | Repository serves one old manifest forever | `expires` (days, not months) plus, on manual check, a fresh fetch that must beat the expiry |
| Mix-and-match | New metadata with old artifacts, or one platform's package swapped for another's | The signed manifest hashes and signs each artifact; client verifies hash + signature per platform/arch |
| Key compromise | A signing key is stolen | Offline root delegates to the online release key; root-signed revocation in the feed (§7.3). Full TUF thresholds (m-of-n) are overkill for one publisher |
| Fast-forward / endless data | Absurd version numbers or huge metadata to wedge clients | Client caps manifest size, and requires version ≥ current and ≤ next plausible release |
| Malicious mirror | Host serves anything at all | Irrelevant by design: signatures decide (principle 3) |

Adopting full TUF (four roles, snapshot/timestamp plumbing, a TUF client) for a beta with one signer and one static host would spend the project's scarcest resource — simplicity — on attacks already answered above. **Decision: implement the Delupad subset now (root + release key, expiry, monotonic manifest, per-artifact hashes); record TUF as the upgrade path if signing ever gets a second operator or a third-party mirror programme.**

### 4.6 What GPUI and Rust apps do

- **Zed** (GPUI's parent project) has a Rust `auto_update` crate: hourly polling on stable (15 min on nightly), a status state machine (`Idle / Checking / Downloading / Installing / Updated / Errored`), per-platform installers (mounting the DMG on macOS, rsync on Linux), and an "updated, restart" notification rather than a forced restart ([auto_update.rs](https://github.com/zed-industries/zed/blob/main/crates/auto_update/src/auto_update.rs)). Zed also publishes the post-mortem of an update that broke its own updater, which is the standing warning that the update path needs its own tests (§15). Delupad takes the state-machine shape for the Linux client and Sparkle's lifecycle on macOS (§5.1), and rejects the hourly poll (§8): a writing tool checks daily at most.
- **gpui-updater** (community, GitHub Releases hosted) shows a GPUI-native updater is feasible in Rust today, including delta downloads on some platforms ([project](https://github.com/AprilNEA/gpui-updater)). It is a useful reference and a dependency candidate only after review under CONSTITUTION Article 6 (maintainer, build script, network use); the feed design here does not depend on it.

---

## 5. Per-platform mechanism

One feed (§6), five mechanisms. The client picks by install type, not by preference.

| Platform | Mechanism | Who applies the update | Self-update in app? |
|---|---|---|---|
| macOS | Sparkle 2 appcast (EdDSA-signed), generated from the same manifest source; zip of `.app` in R2 (§6.2) | Sparkle 2 (sandbox installer XPC service) | Yes — from the first self-updating build (§4.1, §5.1) |
| macOS (Developer ID) | Same, with notarised builds | Sparkle 2 | Yes |
| Linux AppImage | Embedded update info + `.zsync`; JSON manifest for notes/version | Updater or AppImageUpdate (atomic file replace) | Yes |
| Linux Flatpak | OSTree repo (`.flatpakrepo` / `.flatpakref`), GPG-signed by Flatpak itself | `flatpak update` | **Never** — updater stands down |
| Android (later) | Play internal/closed testing, or direct APK (APK signature = the keychain keystore) | Play in-app updates, or system package installer | No self-replacement; Play policy forbids directing Play installs elsewhere |
| Web (later) | New deployment on the same origin; service worker detects the new `version.json` | Browser, on reload | Prompt-to-reload only; never mid-session |

### 5.1 macOS

`release.sh` already emits Sparkle's package: a zip of `Delupad.app` made with symlink-preserving archiving. From the first build that updates itself, macOS embeds **Sparkle 2**: the app polls the EdDSA-signed appcast generated from the same release-manifest source (§6.2; one source, artifact + appcast), Sparkle verifies the EdDSA signature over the archive, downloads (delta when available), and installs through its **sandbox installer XPC service**, then relaunches — so installation works sandboxed, with no custom Rust bundle-swap code. The publish DAG generates and signs the appcast items at publish time (§11.2); Sparkle's own appcast/signature tests cover verification in place of a custom swap drill (§15).

Beta reality check: ad-hoc signed builds trigger Gatekeeper's "unidentified developer" path on first launch (right-click → Open, documented on the download page, §11.3). Sparkle does not remove that warning — a Sparkle-replaced bundle keeps its ad-hoc signature — and Developer ID + notarisation does (§13, phase 2).

**Ad-hoc findings (14 Dec 2026, from Sparkle's docs and the 2.11.0-beta.2 sources; no native launch was run).** What Sparkle 2 can do for today's ad-hoc signed, unnotarized builds, plainly: the EdDSA signature over the archive is verified independently of Apple signing (`SUVerifyUpdateBeforeExtraction`), so an ad-hoc beta.N can in principle update to an ad-hoc beta.N+1 — Sparkle's validator accepts the update when the EdDSA check passes and the new bundle's own signature is valid, even though each ad-hoc build's designated requirement (its cdhash) differs from the last. The installer also removes `com.apple.quarantine` from the replacement bundle, so a Sparkle-replaced app does not re-trigger the first-open Gatekeeper block; the *first* install still needs the documented right-click → Open (or the curl installer, which never quarantines). What it cannot do ad-hoc: rotate a lost Ed25519 key (the rotation fallback needs the new bundle to satisfy the old designated requirement, which ad-hoc never can — losing the key means every client reinstalls by hand until Developer-ID signing exists as the fallback), and it is explicitly not a supported production shape: Sparkle's maintainer states an ad-hoc signed sandboxed app in production is not supported from a security point of view, and 2.10.1 and earlier had a sandbox escape through the installer service (GHSA-rw5q-p75w-q253, patched in the pinned 2.11.0-beta.2; `vendor/sparkle/README.md`). Two points are simply unknown without a real-Mac acceptance run: whether macOS App Management (13+) lets a Team-ID-less `Autoupdate` replace an ad-hoc app or blocks/prompts, and library-validation behaviour when an ad-hoc app loads the ad-hoc framework (Sparkle's docs warn it needs an Apple Development certificate or validation disabled for local builds; `release.sh`'s ad-hoc path signs without the hardened runtime today). Moving ad-hoc → Developer ID with the *same* Ed25519 key is compatible. Conclusion, and the owner's 14 Dec decision (§14 item 7): build it, ship it off, flip it on with Developer ID + notarisation — the shape the sandbox and signing story are actually supported in ([publishing](https://sparkle-project.org/documentation/publishing), [sandboxing](https://sparkle-project.org/documentation/sandboxing), [customization](https://sparkle-project.org/documentation/customization), [GHSA-rw5q-p75w-q253](https://github.com/sparkle-project/Sparkle/security/advisories/GHSA-rw5q-p75w-q253)).

### 5.2 Linux AppImage

The AppImage file is a single executable; replacing it is a rename. The updater (or AppImageUpdate) downloads via zsync when a `.zsync` exists, else the full file; verifies hash + signature; writes `<name>.new`, `chmod +x`, then renames over the running AppImage's path (the running process keeps its open inode; the next launch is the new version). The embedded update-information block names our zsync URL so external tools work even if the user never opens Delupad's updater.

### 5.3 Linux Flatpak

Detection: the `FLATPAK_ID` environment variable / `/.flatpak-info` file. When present, the updater's Settings row reads "Updates come from your software centre (Flatpak)" and "Check now" explains instead of fetching. Publishing is §11.2: `flatpak build-update-repo` with static deltas, GPG-signed, hosted beside the feed in our own OSTree repo; testers add the remote once with the `.flatpakrepo` file or install the `.flatpakref`. A Flathub submission happens at 1.0 (owner decision, §14), and is not a prerequisite now.

### 5.4 Android (later)

Two doors, both already half-built: the release APK is signed from the keychain keystore (§2), and `versionCode` only ever grows (VERSIONING §3), so Android's own downgrade refusal works for us. A Play closed track is the store mechanism (§5.4, later); any staged exposure there is Play's own, not a feed rollout — phase 1 has none (§9.2). Direct-APK testers verify through the system installer. Either way the app shows "a new version is available" with a link; it never downloads and installs an APK itself.

### 5.5 Web (later)

The web build already stamps `version.json` (VERSIONING §3). The later flow: on launch (and on regaining focus after a day), fetch `version.json`; if it differs from the running stamp, show a still, dismissible "A new Delupad is ready — reload" notice. Reload is the user's click; nothing swaps under a writing session, and OPFS data is untouched because the origin is unchanged.

---

## 6. The feed

### 6.1 Location

One HTTPS host: a subdomain of the domain the Delupad web app lives on — `releases.<web-domain>` — on the owner's Cloudflare account, serving both the web release and the feed's neighbors. The web domain is not named yet (§14, remaining question), so `<web-domain>` is a placeholder everywhere in this spec. Layout:

```text
https://releases.<web-domain>/
  beta.json              ← mutable, signed, uploaded last (the only hosted channel, §9.1)
  manifests/0.3.0-beta.1.json                                          ← immutable copies, for audit/rollback
  artifacts/0.3.0-beta.1/delu-pad-0.3.0-beta.1+stamp-macos-arm64.zip
  artifacts/0.3.0-beta.1/delu-pad-0.3.0-beta.1+stamp-linux-x86_64.AppImage
  artifacts/0.3.0-beta.1/delu-pad-0.3.0-beta.1+stamp-linux-x86_64.AppImage.zsync
  index.html             ← human download page (§11.3), links + checksums + install notes
  repo/                  ← Flatpak OSTree repo (§5.3), own GPG key
```

Host the small mutable files and the page on Cloudflare Pages (the web hosting decision, `network.md`); host the large artifacts in R2 under the same subdomain (`releases.<web-domain>`). Pages refuses files over 25 MiB per asset ([Pages limits](https://developers.cloudflare.com/pages/platform/limits/)), and our own budgets allow a 60 MB macOS installer — so artifacts on Pages would fail exactly when we succeed. R2 has no such per-file cap and egress is the same account. One subdomain, two backends, chosen by size (§11.1).

### 6.2 The manifest

One schema for all channels (Tauri/Velopack shape, §4.2), signed as a whole (§7.2):

```json
{
  "channel": "beta",
  "version": "0.3.0-beta.1",
  "pub_date": "2026-12-20T09:00:00Z",
  "expires": "2027-01-03T09:00:00Z",
  "notes_url": "https://releases.<web-domain>/notes/0.3.0-beta.1.html",
  "artifacts": {
    "macos-arm64":   { "url": ".../artifacts/0.3.0-beta.1/...zip", "sha256": "…", "signature": "…", "size": 41234567 },
    "linux-x86_64-appimage": { "url": "…", "sha256": "…", "signature": "…", "size": 0, "zsync_url": "…" },
    "linux-x86_64-flatpak":  { "note": "Update with: flatpak update app.delu.pad" }
  },
  "yanked": []
}
```

| Field | Meaning | Rule |
|---|---|---|
| `channel`, `version`, `pub_date` | What this is | `version` is the release's SemVer (VERSIONING §2); ordering by `update::newer`. `channel` is `beta` — the only hosted channel (§9.1) |
| `expires` | Freeze defence (§4.5) | 14 days out. An expired manifest is ignored; "Check now" then says it could not verify a fresh feed, in plain words |
| `artifacts.<platform-arch>` | The downloads | URL + SHA-256 + Ed25519 signature + size, per artifact. Signature is over the file bytes (§7.2) |
| `yanked` | Versions to refuse even if seen | The recall list (§9.4); signed like everything else |
| `notes_url` | Release notes page | Rendered from `docs/releases/X.Y.Z.md` at publish time (§10.3); fetched only when the user opens notes |

Deliberately absent in phase 1: `minimum_version` (forced updates are none, ever, §9.3) and `rollout_percent` (no staged rollout, §9.2; a later option only).

The appcast for Sparkle (§5.1) is generated from this same manifest data at publish time — one `<item>` per macOS artifact, `sparkle:edSignature` from the same signature, `sparkle:version` the build number and `sparkle:shortVersionString` the SemVer, per Sparkle's publishing guide. Two files, one source of truth, no second signing step. The macOS Sparkle client polls the appcast directly; the Linux client polls this JSON.

### 6.3 What the client checks, in order

1. Feature on (or manual check), network path taken from the allowlist only.
2. Fetch `beta.json` (size-capped; §4.5). Verify the manifest signature with the pinned-or-delegated key (§7). Reject expired, reject `version` not newer than running (unless the running build is itself yanked, §9.4), reject versions in `yanked`. There is no rollout self-select (§9.2).
3. Show the offer (§10.2). On accept (Linux): download the one artifact for this platform/arch, verify size + SHA-256 + signature, only then stage it. On macOS, Sparkle owns the equivalent verify-and-install from the appcast (§5.1).
4. Apply per §5 at restart. Any failure anywhere: keep the current version, say what failed in one sentence, offer "Check again" later. Never retry in a loop.

---

## 7. Signing and keys

### 7.1 The two keys

| Key | Lives | Signs | Exists because |
|---|---|---|---|
| **Root key** (Ed25519) | Offline: passphrase-protected, on paper/USB in the owner's keeping; never on a build machine | Delegations: today's release public key, and revocations | If the online key is lost or stolen, the root can retire it without shipping an app update |
| **Release key** (Ed25519) | The owner's Mac keychain only (service `delu-pad-release-feed`), via the `scripts/keys.sh` pattern; signing happens in a manual publish step with the owner present (§11.4) | Each manifest (whole-file) and each artifact | Day-to-day publishing without touching the root |

Ed25519 everywhere: Sparkle's EdDSA, Tauri's updater signatures and minisign ([minisign](https://jedisct1.github.io/minisign/)) all use it, the Rust ecosystem verifies it without unsafe code, and one algorithm means one audit surface. Minisign is the reference tool for artifact signatures at publish time; the Linux client verifies with a Rust Ed25519 implementation (crate choice at build time, reviewed under Article 6), and macOS Sparkle verifies the EdDSA appcast signature itself (§5.1). A future move to minisign 2.0's default post-quantum signatures is possible but not now: verify support in Rust and in Sparkle's tooling is the deciding factor, and Ed25519 compaction of trust matters more in beta.

### 7.2 What is signed

- **Artifacts**: detached Ed25519 signature over the exact file bytes (`signature` field in §6.2). This stops a swapped or truncated download even from the right URL.
- **Manifest**: Ed25519 over the canonical manifest bytes (the file as served, minus the signature wrapper). This stops mix-and-match and rollback-by-editing (§4.5): no field — version, URL or hash — can be altered without invalidating it.
- **Release notes page**: covered by serving it from the same signed manifest's hash, or by embedding the notes text in the manifest. Beta: embed a `notes` short text in the manifest; the long page is a convenience link, never trusted instructions. (Sparkle's signed-feed mode signs notes links the same way, §4.1.)

### 7.3 Pinning, rotation, revocation

- The app binary pins the **root public key** as a compile-time constant (the Tauri `pubkey` / Sparkle `SUPublicEDKey` pattern). It is not fetched, ever.
- The feed carries a root-signed **delegation** naming the current release public key and its expiry (≤ 90 days). The client accepts a manifest signature from the delegated key only while the delegation is current.
- **Rotation**: publish a new delegation (root signs the new release key), then manifests signed by the new key. Old app builds accept it because they trust the root, not any one release key.
- **Revocation**: if the release key is compromised, the root signs a delegation withdrawing it and naming its replacement; clients check before every install, so the bad key dies within one check cycle. If the **root** is compromised, no feed trick saves already-shipped apps: the remedy is a new app build pinning a new root, announced everywhere. That asymmetry is why the root stays offline (§4.5, key compromise row).
- **Checksums** are SHA-256, from `version.sh`-style tooling (§11.4), always verified before signatures even matter — cheap corruption detection first, expensive trust second.

### 7.4 Reproducible builds

VERSIONING already leans this way (hermetic builds, `SOURCE_DATE_EPOCH` for the web stamp, pinned linuxdeploy hashes). For the feed: record each artifact's SHA-256 in `docs/releases/X.Y.Z.md`'s Budgets table and in the manifest, so a third party can rebuild from the tag and compare hashes. Bit-for-bit reproducibility of the macOS bundle is not claimed in beta (code signing embeds timestamps); the claim is narrower and honest: *the signed bytes are the bytes we published, and they came from the tagged commit* (signed tags are VERSIONING §9.3 step 5).

---

## 8. Privacy

The request, when it happens at all, is one `GET https://releases.<web-domain>/<channel>.json` with a fixed User-Agent, `DelupadUpdater/1`. Nothing else is sent:

| Sent | Never sent |
|---|---|
| The channel file path (same for every beta user) | Account, install id, device id, IP-derived identity (the CDN necessarily sees the connection's IP; the app sends no identifier and stores none to send) |
| A fixed User-Agent with no version, OS or arch | Version in the URL or UA, OS/arch (artifact choice happens locally from one manifest), locale, note counts |
| Nothing in query or body | Any telemetry of any kind; phase 1 has no rollout id at all (§9.2) |

Cadence: at most one automatic check per 24 hours, and only as a consequence of an event — launch, or returning to the window after the due time has passed. No timer wakes an idle app (CONSTITUTION Article 2; the fork's six-hourly ping was deleted for exactly this, `network.md`). Manual "Check now" always fetches fresh (§10.1).

Squaring with the constitution, plainly: this is a new network path, so it joins the table in `network.md` (host, what it sends, when, the switch), joins `cicd/network-allowlist.txt`, and needs the owner's sign-off (Article 5 rule 4). Off by default it costs zero power, zero bytes and zero wake-ups; on, it costs one small GET a day. The idle probe (§15) proves the off state stays free. If that proof ever fails, the feature ships disabled.

---

## 9. Channels, rollout, forced updates, and bad releases

### 9.1 Channels

VERSIONING §7 channels: **alpha** is the owner's own-device channel (embedded key, built here, delivered over the tailnet only, local only) and is **never published** — no `alpha.json`, no alpha artifact is ever uploaded or hosted, an alpha build never checks any feed, and the updater must have no path that offers `alpha.N` to anyone, including the owner. **Beta is the only hosted channel**: `beta.json` is the one live feed file, and a beta build (channel compiled in via the existing `BuildInfo` stamp) reads `beta.json`. No `stable.json` or `nightly.json` is published by this plan (§13); opening one later is a separate decision. Switching channel is a reinstall, as today — the feed never talks a user into another channel.

### 9.2 Rollout: none in phase 1

No staged percentages. The beta channel itself is the gradual step: a release published to `beta.json` is offered to every opted-in beta build that checks, and halting it is yanking (§9.4, minutes — one manifest). `rollout_percent` and on-device bucketing are dropped from the phase-1 manifest and client (owner decision, §14).

Later option only: if a future stable/public cohort is large, staged percentages (industry practice, §16) may be revisited by a new owner decision. They are not built now, and any on-device rollout id would need its own privacy review (§8) before returning — phase 1 stores no such id.

### 9.3 Forced updates: none, ever

There is no `minimum_version` field, no forced-update prompt, and no build is ever required to update. Older builds are already protected: a vault whose epoch is above a build's `READS_UP_TO` opens read-only and writes no sidecar (VERSIONING §6.3), and a library whose `store::FORMAT` marker is newer than the build is refused (VERSIONING §6.1). Notes therefore stay readable — and untouched — on an old build, so safety needs no forcing. Epoch raises still follow VERSIONING §6.3's expand-then-contract (read N+1 in release X, write N+1 at least 30 days later), giving a catch-up window; updating itself stays voluntary, through the normal offer (§10.2). The absence of forcing is also the guarantee against misuse: nothing here can be used for features, pricing, nags, or a forced security update.

### 9.4 Rollback and yanking

Versions are never reused and artifacts are never edited in place (§6.1's immutable paths). To recall a bad release:

1. Add its version to `yanked` in the channel manifest and re-sign (one-file publish, minutes). Clients that already fetched it refuse to install; clients running it see "0.3.1 was withdrawn — update available" pointing at the fix.
2. Ship the fix as a **new, higher version** (0.3.2), never a silent re-spin of 0.3.1.
3. The withdrawn artifacts stay at their URLs for forensics, reachable but unreferenced; delete them only after the fix has soaked.

Rollback *to* a previous version is not offered by the updater (downgrades break data formats and Android forbids them anyway, VERSIONING §3). A user who must go back reinstalls by hand from the download page, which keeps the last two releases linked (§11.3).

### 9.5 Delta updates

No custom delta system in beta. macOS deltas come from Sparkle's `generate_appcast` at publish time once Sparkle ships in phase 1 (§4.1); full artifacts are 30–60 MB budgets (VERSIONING §11) and the beta cohort is small, so a hand-rolled delta system buys corruption cases for little. The other exception is AppImage zsync (§4.3), which already gives block-level deltas for Linux at publish-time cost only. Revisit custom deltas only when release size or cohort size makes full downloads the measured pain — the manifest schema already has room (`zsync_url` generalizes).

---

## 10. User experience

### 10.1 Settings

One section, in the existing Settings surface, off by default:

| Control | Behaviour |
|---|---|
| **Check for updates automatically** (switch, off) | Subtitle names the host and the cadence: "Once a day, from releases.<web-domain>. No identifier is sent." Turning it on is the only consent the automatic check needs (§8) |
| **Check now** (button) | Always available, even with the switch off: a click is consent for one fetch. Reports one of: "Delupad 0.3.0 is up to date", "Delupad 0.3.1 is available" (with the offer), or "Could not check (offline / could not verify the feed)" |
| **Skipped version** (shown only when set) | "You skipped 0.3.1 — Check now anyway" clears it |

No first-run prompt, no nag during onboarding. The switch is discovered in Settings, or from the one-time still notice when a manual check finds something (§10.2).

### 10.2 The offer

When a check (automatic or manual) finds an eligible update, the app shows **one still card** — in the sidebar status area if the window is open, else as a single non-modal notice on next launch — never a dialog over writing:

> **Delupad 0.3.1 is available**
> Fixed: sync no longer stalls on large folders. [Details]  [Update]  [Later]  [Skip this version]

Rules: it appears only when the user is not mid-edit (no dirty note with focus, or after a pause in typing); dismissing it stores nothing but "later"; skipping stores the version locally and stays silent about that version until a higher one appears. "Details" opens the notes (§10.3) in the app or the browser — the user's choice, same text.

### 10.3 Release notes

The card's "Details" shows the release's own words: the short `notes` text signed into the manifest (one or two sentences, from `docs/releases/X.Y.Z.md`'s What's new), and a link to the full page. The full notes file gains the usual Budgets table (VERSIONING §11) — including, for the first feed release, the updater's own measured cost (§15). Nothing in notes is ever instructions to the client; they are reading material.

### 10.4 Download and restart-to-apply

"Update" downloads with calm progress in the card (bytes, no spinner at rest afterwards), verifies (§6.3 step 4), and ends at: "Delupad 0.3.1 is ready. Restart Delupad to finish updating. [Restart now] [Later]". Restart flushes saves first (the app's normal quit path), swaps per §5, relaunches, and the "What's new" card greets the new version — reusing the compiled-in notes table, not a second copy. If any note is dirty at restart time, the usual save prompt runs first; the update never discards an edit.

### 10.5 Offline and errors

Offline is a non-event: automatic checks fail silently and retry at the next launch; manual checks say "No connection" once. A signature or hash failure is said plainly ("Downloaded update did not verify; nothing was installed") and logs locally. There is no retry loop, no background re-download, and no state in which the app is left half-updated: staging stays a folder away from the live bundle until the final rename (§5; on macOS the Sparkle installer service does staging and install internally, §5.1).

---

## 11. Publishing pipeline

### 11.1 Where things live

As §6.1: manifests and the human page on Cloudflare Pages; artifacts and the Flatpak repo in R2 under the same subdomain (`releases.<web-domain>`). Uploads use the owner's Cloudflare credentials from the keychain (the `scripts/keys.sh` pattern extended with a scoped API token for this bucket/project only — never in the repo, never in env vars on a shared machine, §7.1). Nothing runs on GitHub (VERSIONING §9.2).

### 11.2 The publish DAG

One new local DAG, `cicd/release-feed.yaml`, run by the owner after `release-publish.yaml` has tagged. Inputs: channel + version — **beta only** (§9.1: the only hosted channel; no stable/nightly feed in this plan); an alpha version is refused outright, because alpha is local only and never published, uploaded or hosted anywhere (§9.1). Steps, in order:

1. **Build** per platform with the existing scripts (`release.sh` for the macOS zip + dmg — Sparkle's input, §5.1 — `package-appimage.sh` + zsync generation, `linux-flatpak.sh` + `flatpak build-update-repo --generate-static-deltas`). Size gates (`release-native.yaml`) must pass first, as today.
2. **Checksum and sign**: SHA-256 every artifact; sign artifacts and the assembled manifest with the release key from the keychain (§7); generate the Sparkle appcast from the same manifest source (§6.2). The owner is present; the DAG pauses before this step for a typed confirmation.
3. **Upload artifacts first**, each to its immutable versioned path; verify by re-fetching and hashing. Then upload the immutable manifest copy, then the channel manifest **last** — the channel file is the atomic pointer: before it moves, no client can discover the new release; after it moves, every reference in it already exists.
4. **Rehearse**: a scripted client (the test harness of §15) fetches the live channel file from a clean network path, verifies signatures, and confirms the offer appears for a build one version behind. Only then is the release announced.
5. **Announce**: the download page (§11.3) already reflects step 3; the announcement is a manual message to the beta cohort (the owner's chosen channel) naming the version and, for the first feed release, telling testers to turn the switch on.

Until the owner separately decides a stable or nightly feed, the DAG's only channel is beta (§9.1) and no rollout percent is set: every opted-in beta build that checks is offered the release, subject only to the switch being off or the version being yanked (§9.2, §9.4).

### 11.3 Testers before the updater exists

The beta's first cohort updates by hand, and the spec designs for that honestly rather than pretending otherwise:

- `index.html` on the same host: current beta version, big download buttons per platform, SHA-256 sums, and the three install notes that matter (macOS: right-click → Open for ad-hoc builds; AppImage: `chmod +x` then run; Flatpak: the `.flatpakref` one-liner).
- The page and the artifacts carry the version stamp in their names (`scripts/version.sh artifact`), so "which build am I on?" is answered by About and by `delu version`, as today.
- Announcement = the owner posts the link + version. Testers who install from the page are one Settings switch away from automatic updates once §12 phase 1 lands; nothing about their install changes.

### 11.4 Secrets hygiene

Release key in the keychain, root key offline, Cloudflare token scoped and in the keychain, GPG key for the Flatpak repo likewise (`network.md`'s Android pattern, generalized). The DAG fails closed if a secret is missing, and signs nothing with a debug or fallback key. `cargo xtask guard network` gains the feed host only with the `network.md` row (§8).

---

## 12. Work implied (in order, none of it done)

1. Root + release Ed25519 keys generated, root public key pinned, delegation format written (`keys` doc beside `scripts/keys.sh`). The web domain (§14 remaining question) gates step 2 only.
2. Feed host provisioned at `releases.<web-domain>` (Pages project + R2 bucket + custom domain, once the domain is named), download page live with the current beta by hand (§11.3) — testers gain a manual path before any client code exists.
3. Publish DAG (§11.2) rehearsed end-to-end with a test key and a fake release, including Sparkle appcast generation from the same manifest source (§6.2), checked by Sparkle's own appcast/signature tests (§15).
4. Client updater in `apps/delu-pad` (native only; no core crate learns about updates): Linux AppImage — fetch `beta.json`, verify, offer card, Settings switch + Check now, AppImage apply (§5.2, §10); macOS — embed Sparkle 2 from the first build that updates itself, polling the generated appcast (§5.1), with no custom macOS swap code. `update::newer` is reused for manifest ordering; the TODO in `update.rs` is replaced by the real thing.
5. Flatpak own OSTree repo publishing + updater stand-down detection (§5.3).
6. `network.md` row + allowlist entry (once the domain is named; placeholder until then); idle-probe measurement of the off state (§15).

Each step is independently shippable; step 2 alone improves the beta.

---

## 13. Recommendation and phases

| Phase | Ships | Feed | Client |
|---|---|---|---|
| **0. Manual page** (beta now) | Download page + checksums on Cloudflare (§11.3); own Flatpak OSTree repo for Linux testers (§5.3; Flathub at 1.0) | Versioned artifacts + Flatpak repo only; no manifest yet | None — hand install (`flatpak update` for Flatpak) |
| **1. Opt-in updater** (beta) | Signed manifests, release-key signing, publish DAG (§11.2), Settings switch (§10.1), Sparkle 2 on macOS | `beta.json` only (the only hosted channel, §9.1); yank (§9.4); no `rollout_percent`, no `minimum_version` (§9.2–9.3); alpha never published | macOS: Sparkle 2 from the first self-updating build (EdDSA-signed appcast generated from the same manifest source, sandbox installer XPC service; platform-specific OS integration per AGENTS.md, §4.1/§5.1). Linux AppImage: embedded update info + zsync replace. Flatpak: stand-down, own repo |
| **2. After Developer ID** | Notarised macOS builds | Unchanged (`beta.json` only) | Sparkle 2 stays; the ad-hoc Gatekeeper warning goes |
| **3. After Android/web** | Play closed track or signed-APK page (§5.4); web reload prompt (§5.5); Flathub submission at 1.0 (§5.3) | Unchanged | Store/browser mechanisms; no self-replacement anywhere (§5.4–5.5) |

Windows is later (not phase 1; paused now). When it resumes, Velopack's shape (§4.2) is the starting point and slots into the same manifest source as new artifact entries.

---

## 14. Owner decisions (13 Dec 2026)

Channels first (VERSIONING §7): **alpha** is local only and never published or hosted; **beta** is the only hosted channel. There is no `alpha.json` (§9.1).

1. **Domain — a subdomain of the web app's domain.** The feed lives at `releases.<web-domain>` — a subdomain of the domain the Delupad web app lives on (§6.1). Artefacts are in Cloudflare R2; manifests and the download page are on Pages (§6.1, §11.1). The old `.pad` candidate is removed everywhere: `.pad` is not a real TLD.
2. **macOS — Sparkle 2 from the first build that updates itself.** Sparkle 2, with an EdDSA-signed appcast and its sandbox installer XPC service, replaces any custom macOS swap code; the appcast is generated from the same release-manifest source (§4.1, §5.1, §6.2). This is a platform-specific OS-integration split, allowed by AGENTS.md's rule to share one code path except for platform-specific features such as OS integration, with the reason said in the commit; the Sparkle implementing commit must say why. Linux uses AppImage update info and the Flatpak repo (§5.2–5.3); Windows is later (§13).
3. **Rollout — none in phase 1.** No staged percentages, and no `rollout_percent`/bucketing (§9.2); the beta channel and cohort are the gradual step. Percentages are a later option only.
4. **Forced updates — none, ever.** No `minimum_version` forcing (§9.3). Older builds are already protected by the library format marker / vault epoch (they refuse to write a newer format, and open a newer-epoch vault read-only; VERSIONING §6), so notes stay safe without forcing anybody to update.
5. **Flatpak — own OSTree repo now; submit to Flathub at 1.0.** The self-hosted repo is the phase-1 path (§5.3); a Flathub submission happens at 1.0.
6. **Domain — answered 20 Dec 2026: `delupad.app`, and the feed lives on the beta host.** The web domain and the beta host are both delupad.app, the owner's domain on the maintainer's Cloudflare account; the beta host (named in `platforms/beta-host/INSTALL_HOST`; R2 bucket `delupad-beta`, Worker in `platforms/beta-host`). The feed is served from that same host — `/beta/appcast.xml`, `/beta/beta.json`, `/releases/<version>/`, `/notes/<version>.html` — not a separate `releases.` subdomain: beta testers already install from it, the Worker and bucket exist, and it stays the one allowlisted host (§6.1/§11.1 revised accordingly in `docs/beta/hosting.md`). The separate-name shape remains the promotion-time option; because the feed URL is injected at build time from an untracked local config (§14 item 8), moving later is a config change plus new builds. The earlier "remaining question" is closed.
7. **Built, off until Developer ID (owner, 14 Dec 2026).** Phase 1 is implemented behind the `updater` cargo feature and ships switched off: beta builds contain no update check, no Settings row and no Sparkle path (`cargo xtask guard no-updater`), and testers update by installing the new dmg or rerunning the install script (tester guide, Learn notes and installer copy all say so). What flips it on: (a) a Developer ID identity + notarisation in `scripts/release.sh`'s signed path; (b) that path deliberately passes `--features updater` and embeds Sparkle with the injected `SUFeedURL`/`SUPublicEDKey` (today only the ad-hoc `WITH_UPDATER=1` dev gate may); (c) the guard's shipped-graph proof is updated in the same change; (d) a real-Mac acceptance run of beta.N → beta.N+1 (App Management and library-validation behaviour in §5.1 are unproven for ad-hoc and must be re-proven, or are moot, once notarised).
8. **Phase-1 simplifications and the untracked config (14 Dec 2026).** (a) The feed URL and the pinned Ed25519 public key are injected at build time from the untracked `.release-feed-local.sh`; the real feed URL lives only in that untracked file (template: `scripts/release-feed.local.example.sh`, which shows the install host's feed directory; a `WITH_UPDATER=1` build without the config fails before compiling). (b) One pinned release key signs the appcast enclosures and the manifest (the §7 root/delegation scheme is the recorded upgrade path, not built in phase 1). (c) Sparkle signed-feed mode (`SURequireSignedFeed`) stays off in phase 1; `SUVerifyUpdateBeforeExtraction` is on, so archives are verified before unpacking over HTTPS. (d) The daily cadence counts from launches (plus switch-on and manual checks); a focus-return trigger is deferred. (e) Bundle `CFBundleShortVersionString` is the core version, so generated appcasts are normalized to the full beta version at publish time; ordering rides on `CFBundleVersion`.
9. **Release files on GitHub Releases (owner decision, 20 Dec 2026).** Every release file, the update archives (zip, delta, AppImage) included, is an asset of the `v<version>` GitHub Release of zyizmoi/delupad and no longer lives in R2. The owner's host serves two things only: `install.sh` and the feed pointers (`/beta/appcast.xml`, `/beta/beta.json`, `/notes/<version>.html`). The appcast enclosure URLs and the manifest's artifact `url` fields are the release's download addresses (`https://github.com/zyizmoi/delupad/releases/download/v<version>/<file>`), written by `scripts/release-feed.sh`; the signatures cover the bytes, so the changed host weakens nothing. Where this document says artifacts sit in R2 under `releases.<web-domain>` (§6.1, §6.2 and the layout above), read: on the GitHub release. `scripts/beta-upload.sh` publishes the release and, with `--host`, the pointers.

**Remaining question — closed 14 Dec 2026 by item 6 above.** `<web-domain>` is `delupad.app` and the feed serves from the beta host; the placeholder wording above and in §6.1 is retained as the historical design record, superseded by items 6–8.

---

## 15. Test plan

Unit (in `apps/delu-pad`, beside the code, per repo rules):

- Manifest parse/verify: good signature accepted; flipped byte, wrong key, expired, oversized, and downgrade (`version` ≤ running) all rejected; `yanked` version refused even with a valid signature.
- Artifact verify: hash mismatch and signature mismatch both refuse staging; truncated download refuses.
- `newer()` already covers SemVer ordering (existing tests); feed tests reuse it rather than re-rolling.
- Flatpak detection: with `FLATPAK_ID` set, no fetch occurs and the Settings copy is the stand-down text.

Integration (local static server, fixture feed, test keys):

- Full loop (AppImage): old build → offer → download → verify → staged replace → relaunch → new stamp reported, run in the Linux container/VM. macOS: Sparkle's own appcast/signature tests (Sparkle test suite run against the generated appcast: EdDSA verification, signature/delta fixtures, §4.1) replace the custom macOS swap drill — no custom swap code exists to drill (§5.1).
- Tamper drill: serve a manifest signed by the wrong key, and artifacts with swapped hashes; client must refuse both and keep running the old version.
- Yank drill: publish, yank, confirm not-yet-updated clients refuse; updated clients see the withdrawal notice.
- Offline drill: no route to the host → automatic check silent, manual check reports once, writing unaffected throughout.
- Atomicity drill: artifacts uploaded, channel manifest withheld → no client discovers the release (§11.2 step 3).

Budgets (CONSTITUTION gates):

- Idle probe with the switch **off**: zero network, zero wake-ups attributable to the updater (the probe's existing network silence is the proof).
- Switch **on**: one GET/day from launch events only; measured stale-check behaviour across sleep/wake.
- Bundle size delta of the updater code recorded in the release Budgets table (VERSIONING §11); a regression past tolerance needs the usual waiver.

Key drill (once, with test keys, before the real root exists): rotate the release key via delegation, revoke it, and confirm a client stops trusting it — the procedure §7.3 promises, exercised while mistakes are free.

---

## 16. Sources

- Sparkle: [publishing an update](https://sparkle-project.org/documentation/publishing), [delta updates](https://sparkle-project.org/documentation/delta-updates), [project](https://github.com/sparkle-project/Sparkle).
- Tauri updater: [plugin docs](https://v2.tauri.app/plugin/updater) (static JSON endpoints, `{{current_version}}` templating, pinned `pubkey`, TLS in production).
- Velopack: [update sources](https://docs.velopack.io/integrating/update-sources) (`releases.{channel}.json`, `SimpleWebSource`); [project](https://github.com/velopack/velopack) (Squirrel successor).
- AppImage: [AppImageUpdate](https://appimage.github.io/AppImageUpdate/) and [repository](https://github.com/AppImage/AppImageUpdate) (embedded update info, zsync).
- Flatpak: [hosting a repository](https://docs.flatpak.org/en/latest/hosting-a-repository.html) (OSTree repo, `.flatpakrepo`, `.flatpakref`, static deltas; Flathub via flat-manager).
- TUF: [specification](https://theupdateframework.org/specification), [security](https://theupdateframework.io/security) (rollback, freeze, mix-and-match, key compromise, fast-forward, endless-data attacks; root/targets/snapshot/timestamp roles).
- Zed: [`auto_update` crate](https://github.com/zed-industries/zed/blob/main/crates/auto_update/src/auto_update.rs) (poll intervals, status machine, restart-to-apply); [auto-update post-mortem](https://zed.dev/blog/auto-update-post-mortem) (why the update path needs its own tests).
- GPUI community: [gpui-updater](https://github.com/AprilNEA/gpui-updater).
- Signing: [minisign](https://jedisct1.github.io/minisign/) (Ed25519 file signatures).
- Cloudflare: [Pages limits](https://developers.cloudflare.com/pages/platform/limits/) (25 MiB per-file asset cap — why artifacts live in R2, §6.1); [Pages headers](https://developers.cloudflare.com/pages/configuration/headers/) (the `_headers` behaviour `network.md` already relies on).
- Staged rollout (deferred): [Amazon staged rollouts overview](https://www.developer.amazon.com/docs/app-submission/staged-rollouts-overview) (gradual percentage exposure as the industry default; later option only, not built in phase 1, §9.2).

---

## 17. Follow-ups from the phase-1 review (Developer ID flip-on)

Recorded 14 Dec 2026 from the independent review of the phase-1 diff (verdict: merge yes, updater shipped off). None of these affects a shipped build today, because no shipped graph contains the updater. Work them in the flip-on change (§14 item 7), in this order:

- **F1. Host name vs feed URL — decided.** The beta host *name* stays in tracked files: it was already public in `main` (README, network table, allowlist) as the tester download address. The rule that stands is narrower: no full updater feed URL (the appcast/manifest URL the app would poll) in any tracked file; the URL and the pinned public key are injected at build time from the untracked `.release-feed-local.sh` (§14 item 8a). Re-check with a repo-wide grep for the contiguous feed URL before open-sourcing.
- **F2. Unused Sparkle entitlements in shipped bundles.** `platforms/macos/delu-pad.entitlements` already carries Sparkle's mach-lookup temporary exceptions, and every app is signed with them today — shipped bundles carry the exception with no framework present to use it. Harmless without the service, but gate the entitlements with the feature at flip-on, or explicitly accept the unused privilege there.
- **F3. macOS Settings state.** On macOS the shared row can stick on "Checking…": Sparkle's standard driver owns the result and no delegate updates the shared state. Also `update_launched` starts Sparkle without mirroring the switch via `set_automatic` (the shipped plist's `SUEnableAutomaticChecks=false` prevents Sparkle-side scheduling/prompting, but an unpackaged dev binary has no plist). Mirror the switch at start, and give the macOS row a delegate-fed outcome or a neutral "Sparkle checks in the background" copy, at flip-on.
- **F4. Flip-on checklist additions.** Measure the `.dmg` delta from the ~3 MB framework against budgets (§14 item 7 gains this line); add the Sparkle entry to `THIRD_PARTY_NOTICES.md` (the file bundled into the `.app`; `THIRD_PARTY.md` already lists it); include F2 and F3.
- **F5. `network.md` updater-row nits.** Mention the second GET (the signed artifact download from its manifest URL, same host) and that the Worker counts feed fetches as downloads server-side (country-level, no IP/UA stored); say plainly that the web build makes no fetch at all.
- **F6. Guard scan limits.** `guard no-updater`'s script scan skips its five allowlisted files wholesale (relying on the asserted refusal strings and release.sh's feature allowlist) and would miss a variable-form pass such as `feature_list+=(updater)`. Tighten at flip-on; the proven failure shapes today are manifest forwarding and new script files.
- **F7. Unproven targets.** The Linux AppImage staging path and the wasm updater build were only clippy-checked on the macOS host (the Linux function is cfg'd out there). Add a feature-on Linux build/run and a wasm run to the flip-on acceptance (§14 item 7d's real-Mac run covers macOS only). Also cap `fetch_artifact`'s in-memory body by the signed manifest's size before the §15 integration drills.
- **F8. Vendored binary has no automated gate.** `cargo xtask vendor check` covers GPUI patches only and the Sparkle tarball is not vendored, so the README's SHA-256 pin cannot be re-verified from the tree alone (manual `codesign --verify` passed at review). Acceptable for one pinned prebuilt; note it again if a second vendored binary arrives.
