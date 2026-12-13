# Sparkle (vendored, pinned)

Sparkle 2, the macOS update framework, vendored as the official prebuilt
distribution. Delupad uses it only behind the `updater` cargo feature, which is
off in every shipped build until Delupad is signed with an Apple Developer ID
and notarised (owner decision, 14 Dec 2026;
`docs/spec/specs/release-feed.md`). With the feature off, nothing here is
linked, copied into a bundle, or reachable at runtime.

## Pin

| | |
|---|---|
| Version | 2.11.0-beta.2 (Sparkle's patched line; see the advisory note below) |
| Source | `Sparkle-2.11.0-beta.2.tar.xz` from <https://github.com/sparkle-project/Sparkle/releases/tag/2.11.0-beta.2> |
| SHA-256 of the tarball | `e3a3ba5ef2fce05757274b3fe16233e9c55959ea1dd6c3609837545211d8202b` |
| Licence | MIT (Sparkle's own `LICENSE`, vendored beside the framework; its bundled bsdiff/sais-lite/Ed25519 notices ride inside that file) |
| Contents here | `Sparkle.framework/` (universal x86_64+arm64, with the Installer and Downloader XPC services and the `Autoupdate` tool) plus `bin/` (`generate_appcast`, `sign_update`, `generate_keys`, `BinaryDelta`), the release-time tools. The test app, sample appcast and dSYM bundles from the distribution are not vendored |

Sizes (measured on the vendored tree, 14 Dec 2026): the tree is 9.0 MB; the
framework alone is 3.0 MB. A bundle that embeds the framework grows by that
3.0 MB (the same fat binary serves both architectures; `release.sh` does not
thin it). Shipped bundles today grow by 0 MB: the feature is off.

## Why a beta of Sparkle, not the latest stable

The latest stable then available, 2.10.1, is within the affected range of
[GHSA-rw5q-p75w-q253](https://github.com/sparkle-project/Sparkle/security/advisories/GHSA-rw5q-p75w-q253)
(8 Dec 2026, high severity): a sandboxed host using the installer launcher
service could direct the unsandboxed installer to install and launch an
attacker bundle validated against an attacker-supplied key — a sandbox
escape. Delupad is sandboxed and needs that exact service, so the patched
line is pinned instead: 2.11.0-beta.2 is the first patched release the
advisory names. It is a prerelease of Sparkle; re-pin to the 2.11.0 stable
(or later) before the updater is switched on for real, and re-check the
advisory list at that point. The maintainer's edit on the advisory also
states that an ad-hoc signed sandboxed app in production is not supported
from a security point of view — one more reason the updater ships off until
developer-ID signing exists.

## Review (CONSTITUTION Article 6)

- **Licence:** MIT. No copyleft, no attribution beyond the vendored notice.
- **Build script:** none. This is Sparkle's own prebuilt distribution,
  ad-hoc signed by the Sparkle project (framework signature verified with
  `codesign --verify --deep --strict` at vendoring time). There is no
  install script to audit, and no code from here runs at build time except
  the four `bin/` tools when a release is cut. The supply-chain risk of a
  prebuilt binary is real and is the reason the tarball SHA-256 above is
  pinned: re-verify it whenever this directory changes.
- **Network:** Sparkle itself phones nothing. Its only network path is the
  feed URL in the host app's `SUFeedURL` (injected at packaging time from
  the untracked local config, never hard-coded here or in tracked app
  sources), fetched with the app's opt-in cadence. System profiling
  (`SUEnableSystemProfiling`) stays off — it is not set anywhere.
- **What it can do:** verify an Ed25519 signature over the update archive,
  show Sparkle's standard update UI, install through the sandbox installer
  XPC service (`SUEnableInstallerLauncherService`, with the mach-lookup
  exceptions in `platforms/macos/delu-pad.entitlements` under the bundle
  id `app.delu.pad`), and relaunch. It cannot write outside the app bundle
  it replaces, and with `SUVerifyUpdateBeforeExtraction` set it refuses an
  archive whose signature fails before unpacking anything.
- **Keys:** the Ed25519 private key lives only in the release Mac's login
  keychain (service `https://sparkle-project.org`, account `ed25519`,
  created by `bin/generate_keys`; never exported to a repo file). `bin/`'s
  tools read it from the keychain at signing time. The public half is
  injected into `SUPublicEDKey` and into the shared feed verifier at build
  time from the same untracked config. Losing the private key before
  developer-ID signing exists means testers reinstall by hand — acceptable
  in beta, and exactly why the manual installer stays the documented path.

## Updating the pin

1. Download the new distribution tarball; record its SHA-256 here and
   confirm it against the release page.
2. Replace `Sparkle.framework/` and `bin/` wholesale (keep this README and
   `LICENSE`); never patch binaries in place.
3. `codesign --verify --deep --strict Sparkle.framework`, rebuild with the
   feature on (`cargo check -p delu-pad --features updater`), and re-run
   `scripts/release-feed.sh --dry-run` against a staged archive.
4. Update the size numbers above and `THIRD_PARTY.md`.
