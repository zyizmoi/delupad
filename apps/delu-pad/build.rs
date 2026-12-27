//! Embed the files under assets/ that the app reads into the binary (see
//! src/assets.rs); SKIP lists the rest. The guides are core's (crates/delu-doc/build.rs).

use std::fmt::Write;
use std::path::Path;

fn main() {
    // The bundled emoji font is for Linux only: macOS and Windows have color emoji fonts GPUI draws.
    let linux = matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("linux" | "freebsd")
    );
    // The Arabic and Hebrew fallback faces are for the web build, which has no system fonts; native
    // platforms lay those scripts out with their own fallback faces (CoreText, DirectWrite, fontconfig).
    let wasm = std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() == Ok("wasm");
    let skip: Vec<&str> = SKIP
        .iter()
        .copied()
        .chain((!linux).then_some("fonts/emoji/"))
        .chain((!wasm).then_some("fonts/script/"))
        .collect();
    embed("assets", "assets.rs", &skip);
    // The Android cdylib (src/android_lib.rs) is main.rs minus its crate attributes.
    // Mirrored into OUT_DIR (A05-05/X01-09): a read-only source tree builds, and
    // concurrent builds with different features cannot overwrite each other's
    // copy. The mirror keeps `mod x;` resolution (nested modules included)
    // and relative `include_bytes!` (`../demo`) identical to the source tree.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
        let manifest = Path::new(&manifest_dir);
        let mirror = Path::new(&out_dir).join("mirror");
        mirror_tree(&manifest.join("src"), &mirror.join("src"), true);
        // `../demo`, `../assets`, `../packaging` and `../../../tools` relative
        // includes resolve through these links exactly as from `src/`.
        mirror_tree(&manifest.join("demo"), &mirror.join("demo"), false);
        mirror_tree(&manifest.join("assets"), &mirror.join("assets"), false);
        mirror_tree(
            &manifest.join("packaging"),
            &mirror.join("packaging"),
            false,
        );
        link_or_copy(
            &manifest.join("../../tools"),
            &Path::new(&out_dir).join("../tools"),
        );
        // Repo-root files and trees that `src` reaches with `../../../` (the About
        // notices, the network doc's test, the web seed library's tests) resolve
        // the same way: from `mirror/src` those climbs land in this directory.
        link_or_copy(
            &manifest.join("../../THIRD_PARTY_NOTICES.md"),
            &Path::new(&out_dir).join("../THIRD_PARTY_NOTICES.md"),
        );
        link_or_copy(
            &manifest.join("../../CHANGELOG.md"),
            &Path::new(&out_dir).join("../CHANGELOG.md"),
        );
        link_or_copy(
            &manifest.join("../../docs"),
            &Path::new(&out_dir).join("../docs"),
        );
        link_or_copy(
            &manifest.join("../../platforms"),
            &Path::new(&out_dir).join("../platforms"),
        );
        link_or_copy(
            &manifest.join("../../scripts"),
            &Path::new(&out_dir).join("../scripts"),
        );
        let main = std::fs::read_to_string("src/main.rs").expect("src/main.rs");
        let body: String = main
            .lines()
            .filter(|l| !l.starts_with("#!["))
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(mirror.join("src/main_android.rs"), body).expect("main_android.rs");
        println!("cargo:rerun-if-changed=src/main.rs");
    }
    // The personal builds (feature `personal`): the provider key arrives in a file named by
    // DELU_PERSONAL_KEY_FILE and becomes a compiled-in constant. The key is never an environment
    // value or an argument, so it stays out of process listings and shell history; the file lives
    // in a private temp dir (Android) or a container tmpfs (Linux), never in the repository.
    if std::env::var_os("CARGO_FEATURE_PERSONAL").is_some() {
        personal_key();
    }
    // The opt-in updater (feature `updater`): the feed URL and the release public key arrive
    // from the environment (DELU_FEED_URL, DELU_RELEASE_PUBKEY_B64), which release.sh sets
    // from the untracked `.release-feed-local.sh` config. Neither value is hard-coded in a
    // tracked file: the config stays on the release machine until the repo is published.
    // A build without them compiles with empty values and the updater stays unavailable.
    release_config();
    sync_server();
    // rc.exe comes with the MSVC toolchain; the windows-gnu target is only type-checked (CI's quick job), never shipped.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        windows_resources();
    }
}

/// The finished Cloudflare sync server (`scripts/sync-worker-build.sh`), compressed, for
/// `delu_sync/cloudflare.rs`: `sync_server.rs` in OUT_DIR. A packaging script names the built
/// folder in `DELU_SYNC_SERVER_DIR` at build time; without it the build carries none and the
/// set-up is not available. The app reads no such variable when it runs.
fn sync_server() {
    println!("cargo:rerun-if-env-changed=DELU_SYNC_SERVER_DIR");
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
    let out = Path::new(&out_dir);
    let mut server = "None".to_owned();
    if let Some(dir) = std::env::var_os("DELU_SYNC_SERVER_DIR") {
        for name in ["index.js", "index_bg.wasm"] {
            let file = Path::new(&dir).join(name);
            println!("cargo:rerun-if-changed={}", file.display());
            let bytes = std::fs::read(&file).expect("reading the files in DELU_SYNC_SERVER_DIR");
            let packed = miniz_oxide::deflate::compress_to_vec_zlib(&bytes, 9);
            std::fs::write(out.join(format!("{name}.z")), packed).expect("writing the server");
        }
        server = "Some(ServerFiles {\n    \
                  script: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/index.js.z\")),\n    \
                  wasm: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/index_bg.wasm.z\")),\n})"
            .to_owned();
    }
    std::fs::write(
        out.join("sync_server.rs"),
        format!("const SERVER: Option<ServerFiles> = {server};\n"),
    )
    .expect("writing sync_server.rs");
}

/// The `personal` feature: write `personal_key.rs` for `delu_settings` to include.
///
/// The key is read from the file named by `DELU_PERSONAL_KEY_FILE` (a private temp dir on Android,
/// a container tmpfs on Linux), never from an environment value or an argument. A missing, empty or
/// malformed key stops the build: a personal build never ships with an empty key.
///
/// The generated module holds the key mixed with a mask, not as a string literal: OUT_DIR lives in
/// the target dir, and a container build can bind-mount that dir into the repo,
/// so no file there may hold the key in plain text. `key()` decodes it on first use.
fn personal_key() {
    let wasm = std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() == Ok("wasm");
    assert!(
        !wasm,
        "the personal feature is native only; the web build never carries a key"
    );
    println!("cargo:rerun-if-env-changed=DELU_PERSONAL_KEY_FILE");
    println!("cargo:rerun-if-env-changed=DELU_PERSONAL_PROVIDER");
    let path = std::env::var_os("DELU_PERSONAL_KEY_FILE").expect(
        "the personal feature needs DELU_PERSONAL_KEY_FILE (a personal build script sets it, \
         as scripts/android-build.sh --personal does)",
    );
    println!("cargo:rerun-if-changed={}", Path::new(&path).display());
    let key = std::fs::read_to_string(&path).expect("reading DELU_PERSONAL_KEY_FILE");
    let key = key.trim();
    assert!(!key.is_empty(), "DELU_PERSONAL_KEY_FILE is empty");
    assert!(
        key.bytes().all(|b| b.is_ascii_graphic()),
        "the personal key must be printable ASCII with no spaces"
    );
    let provider =
        std::env::var("DELU_PERSONAL_PROVIDER").unwrap_or_else(|_| "opencode-go".to_owned());
    let ok = (1..=63).contains(&provider.len())
        && provider
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && provider
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
    assert!(
        ok,
        "DELU_PERSONAL_PROVIDER must be a provider id (lowercase letters, digits, '.' and '-')"
    );
    // Each byte is mixed with a mask, so the generated source, the metadata and the incremental
    // caches hold numbers, never the key as text. The mask keeps every byte printable ASCII out,
    // and `key()` decodes with `black_box`, so the optimizer cannot fold the decode back into a
    // plain-text constant in an object file either.
    const MASK: [u8; 8] = [0x5a, 0xa7, 0x3c, 0x91, 0xe4, 0x0f, 0x6b, 0xd2];
    let mask = MASK
        .iter()
        .map(|b| format!("0x{b:02x}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut encoded = String::new();
    for (i, b) in key.bytes().enumerate() {
        if i > 0 {
            encoded.push_str(", ");
        }
        write!(encoded, "0x{:02x}", b ^ MASK[i % MASK.len()]).expect("writing a String");
    }
    let out = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("personal_key.rs");
    let source = format!(
        "// Generated by build.rs from the personal build's key file. Never committed.\n\
         pub(crate) const PROVIDER_ID: &str = {provider:?};\n\
         const MASK: [u8; 8] = [{mask}];\n\
         const KEY_BYTES: [u8; {key_len}] = [{encoded}];\n\
         /// The baked key, decoded on first use. `black_box` stops the optimizer from folding\n\
         /// the decode back into a plain-text constant in the object files.\n\
         pub(crate) fn key() -> &'static str {{\n\
             static DECODED: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {{\n\
                 let bytes = std::hint::black_box(&KEY_BYTES);\n\
                 bytes\n\
                     .iter()\n\
                     .enumerate()\n\
                     .map(|(i, b)| char::from(*b ^ MASK[i % MASK.len()]))\n\
                     .collect()\n\
             }});\n\
             DECODED.as_str()\n\
         }}\n\
         /// A marker kept in the binary so `cargo xtask guard no-dev-keys` recognizes a\n\
         /// personal build in a release artifact.\n\
         #[allow(dead_code)]\n\
         #[used]\n\
         static BUILD_MARKER: [u8; 26] = *b\"delu-personal-build-marker\";\n",
        key_len = key.len()
    );
    std::fs::write(&out, source).expect("writing personal_key.rs");
}

/// The `updater` feature's build-time constants, from the environment release.sh sets out of
/// the untracked local config (`.release-feed-local.sh`): `release_config.rs` in OUT_DIR.
/// Empty when unset, and the updater reports itself unavailable rather than guessing a host.
/// On macOS with the feature on, also link the vendored Sparkle framework (vendor/sparkle,
/// pinned in vendor/sparkle/README.md) with both rpaths: the app bundle's Frameworks dir for
/// shipped-shape bundles, and the vendored dir itself so dev and test binaries load it here.
fn release_config() {
    println!("cargo:rerun-if-env-changed=DELU_FEED_URL");
    println!("cargo:rerun-if-env-changed=DELU_RELEASE_PUBKEY_B64");
    let feed_url = std::env::var("DELU_FEED_URL").unwrap_or_default();
    let pubkey = std::env::var("DELU_RELEASE_PUBKEY_B64").unwrap_or_default();
    let out = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("release_config.rs");
    let source = format!(
        "// Generated by build.rs from DELU_FEED_URL / DELU_RELEASE_PUBKEY_B64. Never committed.\n\
         pub(crate) const FEED_MANIFEST_URL: &str = {feed_url:?};\n\
         pub(crate) const RELEASE_PUBKEY_B64: &str = {pubkey:?};\n"
    );
    std::fs::write(&out, source).expect("writing release_config.rs");
    let macos = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos");
    if macos && std::env::var_os("CARGO_FEATURE_UPDATER").is_some() {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
        let manifest = Path::new(&manifest_dir);
        let vendor = manifest.join("../../vendor/sparkle");
        println!(
            "cargo:rerun-if-changed={}",
            vendor
                .join("Sparkle.framework/Versions/B/Sparkle")
                .display()
        );
        println!("cargo:rustc-link-search=framework={}", vendor.display());
        println!("cargo:rustc-link-lib=framework=Sparkle");
        println!("cargo:rustc-link-arg=-Wl,-rpath,@loader_path/../Frameworks");
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", vendor.display());
    }
}

fn windows_resources() {
    let root = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let icon = root
        .join("assets/branding/app-icon.ico")
        .to_string_lossy()
        .replace('\\', "/");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    // FILEVERSION and PRODUCTVERSION take four numbers; a release candidate's
    // `-rc.2` suffix belongs in the text fields below, since rc.exe rejects it.
    let mut numbers: Vec<&str> = version
        .split('-')
        .next()
        .unwrap_or(&version)
        .split('.')
        .collect();
    numbers.resize(4, "0");
    let numbers = numbers.join(",");
    let rc = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "Delupad\0"
      VALUE "FileVersion", "{version}\0"
      VALUE "ProductName", "Delupad\0"
      VALUE "ProductVersion", "{version}\0"
      VALUE "OriginalFilename", "delu-pad.exe\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let source = out.join("delu-pad.rc");
    let resource = out.join("delu-pad.res");
    std::fs::write(&source, rc).unwrap();
    // `RC` is the usual name for another resource compiler, as `embed-resource` reads it:
    // `cargo xtask windows-clippy` points it at `llvm-rc` on a host without the Windows SDK.
    println!("cargo:rerun-if-env-changed=RC");
    let rc_tool = std::env::var_os("RC").unwrap_or_else(|| "rc.exe".into());
    // Bare names, run in OUT_DIR: llvm-rc reads a Unix path such as /Users/... as an option.
    let status = std::process::Command::new(rc_tool)
        .current_dir(&out)
        .arg("/nologo")
        .arg("/fo")
        .args([resource.file_name().unwrap(), source.file_name().unwrap()])
        .status()
        .expect("Windows SDK rc.exe is required; build from a Visual Studio developer shell");
    assert!(status.success(), "Windows resource compilation failed");
    println!("cargo:rustc-link-arg-bin=delu-pad={}", resource.display());
}

/// Files under assets/ the binary never reads: source art, the preview's dev
/// icon (the dev preview bundle), the Windows icon (linked as a resource below and
/// used by the installer), themes (`include_str!` in src/themes.rs) and notes.
const SKIP: &[&str] = &[
    "branding/app-icon-dev.png",
    "branding/app-icon.ico",
    "themes/",
];

fn embed(source: &str, output: &str, skip: &[&str]) {
    // Read at run time: a compile-time path goes stale when the checkout moves.
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join(source);
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = vec![];
    collect(&root, &root, &mut files);
    files.retain(|(rel, _)| {
        !skip.iter().any(|s| {
            if s.ends_with('/') {
                rel.starts_with(s)
            } else {
                rel == s
            }
        })
    });
    files.sort();
    let mut out = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (rel, abs) in files {
        writeln!(out, "    ({rel:?}, include_bytes!({abs:?})),").unwrap();
    }
    out.push_str("];\n");
    let dest = Path::new(&std::env::var("OUT_DIR").unwrap()).join(output);
    std::fs::write(dest, out).unwrap();
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(root, &p, out);
        } else {
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, p.to_string_lossy().into_owned()));
        }
    }
}

/// Mirrors `from` at `to` for the Android copy: symlinks on Unix (the hosts
/// that build Android here), copies elsewhere. With `per_entry`, `to` is a
/// real directory of links (so the generated `main_android.rs` can sit
/// beside them); otherwise `to` is one link/copy of the whole tree.
fn mirror_tree(from: &Path, to: &Path, per_entry: bool) {
    if !per_entry {
        link_or_copy(from, to);
        return;
    }
    std::fs::create_dir_all(to).expect("mirror dir");
    for e in std::fs::read_dir(from).expect("mirror read_dir").flatten() {
        if e.file_name() != "main_android.rs" {
            link_or_copy(&e.path(), &to.join(e.file_name()));
        }
    }
}

fn link_or_copy(from: &Path, to: &Path) {
    #[cfg(unix)]
    {
        // A stale copy from an older mirror scheme is replaced by the link. A link that points
        // at the live source stays; one that points elsewhere is replaced: the Android build
        // directory is shared by every checkout (`/tmp/delupad-android-build`), so a mirror
        // left by another checkout, or one since removed, would build that checkout's source.
        match to.symlink_metadata() {
            Ok(md) if md.file_type().is_symlink() => {
                if std::fs::read_link(to).is_ok_and(|t| t == from) {
                    return;
                }
                std::fs::remove_file(to).expect("mirror stale link");
            }
            Ok(_) => {
                if to.is_dir() {
                    std::fs::remove_dir_all(to).expect("mirror stale dir");
                } else {
                    std::fs::remove_file(to).expect("mirror stale file");
                }
            }
            Err(_) => {}
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).expect("mirror parent");
        }
        std::os::unix::fs::symlink(from, to).expect("mirror symlink");
    }
    #[cfg(not(unix))]
    {
        if from.is_dir() {
            copy_tree(from, to);
        } else {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).expect("mirror parent");
            }
            std::fs::copy(from, to).expect("mirror copy");
        }
    }
}

/// Copies `from`'s tree into `to` (the non-Unix mirror fallback).
#[cfg_attr(unix, allow(dead_code, reason = "non-Unix fallback"))]
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("mirror dir");
    for e in std::fs::read_dir(from).expect("mirror read_dir").flatten() {
        let p = e.path();
        let dst = to.join(e.file_name());
        if p.is_dir() {
            copy_tree(&p, &dst);
        } else if e.file_name() != "main_android.rs" {
            std::fs::copy(&p, &dst).expect("mirror copy");
            println!("cargo:rerun-if-changed={}", p.display());
        }
    }
}
