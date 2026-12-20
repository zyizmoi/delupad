# Contributing to Delupad

Read [docs/spec/BRIEF.md](docs/spec/BRIEF.md) first. It is the spec. [CLAUDE.md](CLAUDE.md) has the working rules. Everyone who takes part follows the [Code of Conduct](CODE_OF_CONDUCT.md); a security problem goes through the private report described in [SECURITY.md](SECURITY.md), not a public issue.

## Building from source

macOS needs the Xcode Command Line Tools; Windows needs the Visual Studio 2022 C++ Build Tools and the Windows SDK. The Rust version is pinned in `rust-toolchain.toml`, and rustup picks it up automatically.

```sh
cargo build --release --locked -p delu-pad
./target/release/delu-pad                      # first run: Getting started, demo seed or Documents/Delupad/notes
DELU_HOME=/tmp/lib ./target/release/delu-pad   # uses another library
```

While developing, point `DELU_HOME` at a scratch directory; don't test against your real library.

The repository is a Cargo workspace: `crates/delu-doc` is the document engine (`delu-doc`), which does not depend on GPUI, and `apps/delu-pad` is the app (`apps/delu-cli` is the `delu` command line). GPUI is vendored from the standalone gpui repository in `vendor/gpui`: a snapshot of one upstream commit plus a series of local patches, kept in sync by `cargo xtask vendor`; [vendor/PATCHES.md](vendor/PATCHES.md) lists the patches and the workflow. `target/debug` can grow past 10 GB; if you only build release, `cargo clean --profile dev` clears it.

## Testing

```sh
cargo test -p <crate>                                     # scoped check for the crate you touched; just test runs the default members
just clippy && just clippy-app                            # lints as CI runs them; the full pass is cicd/ (scripts/ci-local.sh)
cargo test --release -p delu-doc                        # the document engine only, without building GPUI
FDL_FUZZ_SEEDS=2000 cargo test --release random_edits   # more random edits, for the editing core
```

- The editing core has a random test: starting from a document with every block type, it makes random selections, typing, structural, style, table and undo edits, checks the model's invariants after each step, and saves and reloads every 25 steps.
- The document format has a regression test: `crates/delu-doc/tests/fixtures/all-blocks.xml` must read and write back byte for byte.
- UI screenshots and scripted runs are covered in [tools/harness/README.md](tools/harness/README.md).

The pre-commit hook (`.githooks/`, enabled by `scripts/install-hooks.sh`) checks formatting of staged Rust files.

**Commit identity.** Commits and tags in this repository carry one identity, the project's GitHub noreply address (`68458835+zyizmoi@users.noreply.github.com`), so no personal address ends up in public history. Set it for this clone only: `git config user.name "Delupad contributors"` and `git config user.email 68458835+zyizmoi@users.noreply.github.com` (never `--global`). `scripts/check-identity.sh` refuses any other address: the pre-commit hook checks what you commit with, the commit-message hook refuses a personal address in a `Co-Authored-By` trailer, and the pre-push hook checks every commit and tag before anything is pushed. `scripts/test-check-identity.sh` proves the check.

Checks run in two places. GitHub runs `.github/workflows/ci.yml` on every pull request: formatting, clippy with `-D warnings`, the wasm32 build of the core crates, the repo guards, `cargo deny`, the links check, the landing site build and the tests (the app apart from the other crates). It only checks: it signs nothing, builds no release and uses no secrets. The maintainer's fuller CI is local: `scripts/ci-local.sh` (`cicd/ci.yaml` on Dagu) also builds the app and runs the evals, the perf probes and the script self-tests. Packages and self-tests are not in the GitHub checks; run them by hand (tools/harness/README.md).

## Platform builds

### Native build (macOS)

Needs Xcode's Metal toolchain once: `xcodebuild -downloadComponent MetalToolchain`. The pinned Rust toolchain (rust-toolchain.toml, 1.100.1) installs itself.

```sh
cargo build -p delu-pad
```

A debug build takes about 30 s warm on an M-series Mac. Do not run the app from agents; only check that it compiles. The one exception is the perf probes (`cicd/perf.yaml`, `tools/perf/idle_probe.py`), which launch it against a temporary `DELU_HOME` and stop only their own pid.

### Web build

One-time tools: `rustup target add wasm32-unknown-unknown`, `cargo install wasm-bindgen-cli --version 0.2.129 --locked --root ~/.local/wasm-bindgen-0.2.129` (must match Cargo.lock), `cargo install wasm-opt --locked`.

```sh
platforms/web/build.sh target/web-out        # web profile + wasm-opt -Oz
```

`cargo check -p delu-pad --target wasm32-unknown-unknown` and the matching `cargo clippy` pass with zero warnings. `delu_cli` compiles to an empty binary there (its body is in `apps/delu-cli/src/lib.rs` behind `cfg(not(target_family = "wasm"))`).

Time: about 4 m 30 s when the web profile changes; wasm size is tracked in [APP.md](docs/architecture/APP.md#download-size-web-release) and CONSTITUTION Article 1. The page loads `libraries/<name>.qmdb`; with no `?lib=` it opens the show-off demo (`platforms/web/delu-demo`, packed as `libraries/delu-demo.qmdb`), and `?lib=delu` opens the 412-note mockup library (`platforms/web/delu-library/` plus filler). Serve the folder with any static server, for example `python3 -m http.server 8791 --bind 127.0.0.1` (port 8787 may be taken by wrangler on a dev machine).

### Android build

A native Android app: the same GPUI program (`apps/delu-pad/src/main.rs`, built as the `delu_pad` cdylib from `src/android_lib.rs`) on the `gpui_android` backend (vendor patch 0061), loaded by a GameActivity host (platforms/android/, package `app.delu.pad`). The library is app-private storage (`files/Demo`), seeded on first launch from the demo bundle in the APK's assets (`assets/demo.qmdb`, packed from `platforms/web/delu-demo` by `platforms/web/demo_bundle.py`; src/bundle.rs, src/welcome.rs, src/android.rs). The desktop build embeds the same bundle for its first launch.

One-time tools: `cargo install cargo-ndk`, `rustup target add aarch64-linux-android`, the Android SDK with an NDK (tested with 30.0.16248370), platform 36 and build-tools, a JDK 17+ (`JAVA_HOME`), and network access for Gradle's first run.

```sh
scripts/android-build.sh                      # -> target/android/delu-pad-<stamp>-arm64-debug.apk (arm64-v8a)
adb install -r target/android/delu-pad-latest.apk   # the stable link to that file
adb shell am start -n app.delu.pad/.MainActivity
```

The Rust side builds with `--profile android` (opt-level 2, no LTO, about a minute) and Gradle only packages it. Logs: `adb logcat -s delu:V RustStdoutStderr:V AndroidRuntime:E`. The debug APK is 74.9 MB (the stored `libdelu_pad.so` is 71.2 MB). `VARIANT=release scripts/android-build.sh` builds the size variant (profile `android-release`: opt-level s, fat LTO, one codegen unit, symbols stripped, panic=abort; the library deflated in the APK): 23.5 MB (`.so` 45.7 MB), measured 4 Dec 2026. It takes about 20 minutes with the machine free. A release build is signed with the release key from the macOS keychain (`scripts/android-keystore.sh setup`), and the script refuses a release file signed with the debug key. `ALLOW_UNSIGNED=1 VARIANT=release scripts/android-build.sh` builds an unsigned release file for the size gate only, and that file must not be installed or published. `scripts/size-gate.py apk` checks it against the 60 MB budget.

Choices: targetSdk 34 and `WindowCompat.setDecorFitsSystemWindows(true)` keep the surface inside the system bars; `src/delu_mobile/` handles the keyboard height and safe-area insets, so the bars sit above the on-screen keyboard and clear the notch and gesture zone; `adjustResize` shrinks the surface when the keyboard opens; the activity handles configuration changes itself, so rotation resizes the window without recreating it.

Folders, git, power: "Open folder…" opens the Storage Access Framework tree picker (`MainActivity.java`, `Saf.java`, `src/android/saf.rs`). A picked folder is mirrored into `files/shared/<name>` and rescanned when the app opens, returns to the foreground and leaves it (a SAF tree cannot be watched); the three-way plan (shared folder, mirror, last-sync manifest; a conflict keeps both files) is `delu_sync::shared`. Git sync is the same `delu-git` over libgit2 with OpenSSL built for the NDK; its CA certificates are loaded from the system store from memory (that OpenSSL has no file I/O), and the token is kept by the Keystore secret store. Battery and Battery Saver feed the reader's power gates over JNI (`src/android/power.rs`). A developer can check git on a device by creating `files/probe-git` (first line may be an https URL to clone); the result is logged.

Gaps: a very short `adb input tap` does not click buttons (a 120 ms press does; real fingers not tested); no `x86_64` or `armv7` build was tried. Phone and tablet layouts come from `src/delu_mobile/` size classes. More in docs/research/research-android-port.md.

### Scripts (repo root)

| Script | What it does | Time (M-series Mac) |
|---|---|---|
| `scripts/web-dev.sh` | `FAST=1` web build (release profile, no wasm-opt, ~48 MB wasm) into `target/web-dev`, then serves it on `127.0.0.1:${PORT:-8791}`. `SKIP_BUILD=1` only serves. | about 1 min incremental |
| `scripts/web-build.sh [out]` | Release web build (web profile + wasm-opt -Oz) into `target/web-release`. | about 4 m 30 s after a profile change; sizes in CONSTITUTION Article 1 |
| `scripts/check-native.sh` | `cargo build` of the app (debug), then `cargo test --workspace`. | about 30 s warm for the app, more cold |

## Commits

Use [Conventional Commits](https://www.conventionalcommits.org/): `type(scope): summary`.

- Types: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `ci`, `chore`.
- Scope is usually the crate, for example `feat(delu-md): parse wikilinks`.
- One logical change per commit. Keep the summary short, in the imperative, with no full stop.

## Tests

- Every change ships with tests. Unit tests go in `#[cfg(test)]` modules next to the code. Integration tests go in `tests/`.
- Test the error paths as well as the happy path.
- Doc examples are doc tests, and they must pass.
- Run the scoped checks for the crates you touched before you commit (see AGENTS.md). The whole-workspace run and `scripts/ci-local.sh` are the maintainer's gate on main.

## Format and lints

- Run `cargo xtask fmt` (`--check` only reports; `cargo fmt --all` breaks in worktrees nested under another checkout). Settings are in `rustfmt.toml`.
- `cargo clippy --workspace --all-targets -- -D warnings -W clippy::pedantic` must pass.
- Allow a pedantic lint only where it is really needed. Put the allow on the smallest item, with a comment that gives the reason.

## Rust rules

These apply to every crate under `crates/`.

- Library code never panics on bad input. No `unwrap`, `expect`, `panic!` or indexing that can fail outside tests. Return `Result` with a crate error type (`thiserror`) and use `?`.
- Every crate has `#![forbid(unsafe_code)]` and `#![warn(missing_docs)]`. Public items have doc comments, with examples where they help.
- Make invalid states unrepresentable. Use newtypes for IDs and offsets (`NoteId`, `BlockId`, byte ranges), enums instead of strings or bools, `#[non_exhaustive]` on public enums that may grow, and private fields with constructors where there are invariants.
- Borrow rather than clone. Take `&str`, `&[T]` or `impl AsRef<str>`. Return iterators or slices when that is cheap.
- Derive `Debug`, `Clone`, `PartialEq` and `Eq` on public data types, plus `Hash` and `Default` where they make sense. Implement `Display` for user-facing types and errors.
- Keep modules small and cohesive. Use `pub(crate)` by default. Make an item `pub` only when it is part of the intended API, and re-export that API from `lib.rs`.
- Keep dependencies minimal. Pin them (exact versions before 1.0, as [BRIEF §3.2](docs/spec/BRIEF.md) says) and use `default-features = false` where possible.

## Core rules

- Core crates must build for the web: `cargo build --workspace --target wasm32-unknown-unknown` must pass.
- Core logic has no threads, no `Instant::now`, no `SystemTime::now`, no filesystem access and no randomness. Pass in the time, the IDs and the results of I/O. `clippy.toml` bans the clock and thread calls, and CI enforces it.
- The AI never writes the user's text. No API returns replacement text for a note.

## Secrets

- No API keys, tokens, passwords or other secrets in code, tests, fixtures or commits. Add no environment variables for keys. BYOK keys live in the OS keychain at runtime.
- Do not commit `.env` files, credential files or `.claude/settings.local.json`.
- Tests use the mock AI (`MockLlm` in `delu-ai`, behind its test-only `mock` feature), never a live provider. The app itself has no mock: with no provider connected it makes no reads and shows the connect state.

## Parity

When you add a user-facing feature, update [docs/spec/parity.md](docs/spec/parity.md). A feature isn't done until each platform has it or has an issue filed for it.

## Building release packages

Before a release, `scripts/ci-local.sh` must be green on that commit. After packaging, verify the signatures, notarization (macOS) and the SHA-256 of the downloads. A Windows build does not replace installing, uninstalling and editing on a real machine.

Packaging scripts build with `cargo build --profile dist` (Cargo.toml: fat LTO, no symbol table) into `target/dist`, about a third smaller than `--release`, which stays the quick everyday build. A full `dist` build takes about four minutes, and so does relinking after a change. Line tables go to a separate file that is kept but never published: `release.sh` writes `dSYM-delu-pad-<version>-macos-<arch>.zip`, `package-windows.ps1` writes `delu-pad-<version>-windows-x64.pdb`. A panic in the log carries `base … frames: …`; on macOS, resolve them with `atos -o <unzipped dSYM> -arch <arch> -l <base> <frames>`.

The declared macOS minimum is 13, not yet verified on real hardware. Intel packages can be cross-compiled on Apple Silicon; real Intel hardware validation is still needed.

### macOS

`scripts/release.sh` builds for the local architecture, generates the app icon, signs with a Developer ID Application certificate, submits for Apple notarization, staples the ticket and runs a Gatekeeper check, then writes a ZIP and a DMG, each with its SHA-256. The DMG (the app beside an Applications shortcut, itself signed, notarized and stapled) is the download people install from; the ZIP holds the same app and is what in-app updates fetch. It does not upload to GitHub or launch the app.

Install the signing certificate, with its private key, in the login keychain and set up a notarytool keychain profile, then run:

```sh
SIGNING_IDENTITY="Developer ID Application: …" NOTARY_PROFILE="delu-pad" scripts/release.sh
```

The script stops if signing or notarization fails; whatever is left in the failed run's directory must not be shipped.

To build both architectures sequentially on one Apple Silicon Mac, install the Intel Rust target once, then run the same signing and notarization flow for each architecture:

```sh
rustup target add x86_64-apple-darwin
export SIGNING_IDENTITY="Developer ID Application: …" NOTARY_PROFILE="delu-pad"
scripts/release.sh
MACOS_TARGET=x86_64-apple-darwin scripts/release.sh
```

Each run keeps its output in a separate `dist-release.*` directory. Intel packages use `macos-x86_64`; Apple Silicon packages keep `macos-arm64`. Both are built on the maintainer's Apple Silicon Mac; check the binary architectures and signatures by hand. `SIGNING_IDENTITY=-` skips notarization and creates ad-hoc signed `-unsigned.zip` and `-unsigned.dmg` validation packages, which must not be distributed.

### Windows

Uses Inno Setup 7. In a Visual Studio x64 Developer PowerShell:

```powershell
# An unsigned installer for local testing; nothing is uploaded or published
.\scripts\package-windows.ps1 -Iscc 'C:\path\to\ISCC.exe'

# Once the certificate is issued and connected through a hardware token or a cloud signing client,
# pick the current user's certificate by thumbprint
.\scripts\package-windows.ps1 -Iscc 'C:\path\to\ISCC.exe' `
  -CertificateThumbprint '<40-character certificate thumbprint>' `
  -TimestampUrl 'http://time.certum.pl'
```

Signing uses `signtool.exe` from the Windows SDK; `-SignTool` sets its path. The timestamp URL should be the certificate authority's RFC 3161 service (Certum in the example). The script signs the app, the installer and the uninstaller separately, checks the publisher, the trusted signature and the timestamp, and stops on any failure. The final installer and its SHA-256 go to `dist/windows/signed/` or `dist/windows/unsigned/`; the intermediate directories are not for release.

The installer lets you choose the location and an optional desktop shortcut, and by default installs for the current user only. Uninstalling keeps your documents. On Windows, documents live in `Delupad` inside the system Documents folder.

On every platform, never commit credentials, private keys or certificate files.

### Uploads and in-app updates

The app has no updater (docs/architecture/network.md). Beta builds are hosted on the maintainers' beta host and uploaded with `scripts/beta-upload.sh`. TODO: when the release feed exists (docs/spec/specs/release-feed.md), add an opt-in updater back.

### Linux (experimental)

Install Rust through rustup, then run `platforms/linux/linux-deps.sh` on Ubuntu/Debian or Arch-based systems. Run `platforms/linux/preview-linux.sh` for an isolated temporary library, or set `DELU_HOME` to reuse a test library. `platforms/linux/package-linux.sh` produces a tarball and SHA-256 in `dist/linux`; it includes a desktop entry and a 512×512 icon generated with ImageMagick. The binary is dynamically linked; build on the oldest distribution you intend to support and check `runtime-libraries.txt` on the target system.

The Linux build and full checks run on Ubuntu 22.04. `platforms/linux/package-appimage.sh` also produces an x86_64 AppImage in `dist/linux`, using a pinned, SHA-256-verified linuxdeploy. It bundles shared dependencies and checks the payload against a glibc 2.35 baseline; graphics drivers remain system-provided. SHA-256 and dependency reports are generated alongside it. AppImage can be run after `chmod +x`; if FUSE is unavailable, use `--appimage-extract-and-run`. Linux updates are manual. Interactive testing has been done on Omarchy 4.5 with Wayland, floating windows and 250% scaling, including Chinese title input. GNOME Wayland, X11 and systems without Noto fonts still need interactive verification; this is not a claim of support for every desktop distribution. Software Vulkan (`vulkan-swrast` on Arch) is useful in VMs or when no hardware Vulkan driver is available. Global quick-note shortcuts and automatic updates are not supported on Linux yet.

Linux support started in PR #7 by [VJ-2303](https://github.com/VJ-2303); maintainer follow-ups add desktop integration and runtime fixes.

## Before you open a pull request

- The checks above pass locally.
- The GitHub checks are green (the maintainer also runs `scripts/ci-local.sh` before merging: format, clippy, tests, the wasm build and the app gates).
- The pull request is focused. Say what changed and why.
