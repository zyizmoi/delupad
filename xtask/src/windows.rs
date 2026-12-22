//! `cargo xtask windows-clippy`: Clippy of the app for Windows (x86_64-pc-windows-msvc) from a host
//! without MSVC or the Windows SDK. A check links nothing, so the dependencies that only compile C
//! (ring, libz-sys, libssh2-sys, libgit2-sys) have their build scripts overridden
//! (doc.rust-lang.org/cargo/reference/build-scripts.html#overriding-build-scripts); the resource
//! files are compiled with `llvm-rc`. SQLite (libsqlite3-sys, in the tests' sync server) also writes
//! its Rust bindings, so it is told to link a library instead of compiling its own. It does not compile the HLSL shaders (`fxc.exe` runs only on
//! Windows), link, or run anything.

use crate::util::{self, cargo};
use anyhow::{Context, Result, bail};
use std::ffi::OsString;
use std::path::PathBuf;

const TARGET: &str = "x86_64-pc-windows-msvc";

/// Crates whose build script only compiles C for the linker.
const C_ONLY: [&str; 4] = ["ring", "libz-sys", "libssh2-sys", "libgit2-sys"];

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    if !args.is_empty() {
        bail!("usage: cargo xtask windows-clippy");
    }
    let rc = llvm_rc().context(
        "no llvm-rc: install LLVM (Ubuntu: the llvm package) or an Android NDK, or set RC to one",
    )?;
    let mut metadata = cargo();
    metadata.args(["metadata", "--format-version", "1", "--locked"]);
    let metadata: serde_json::Value = serde_json::from_str(&util::output(&mut metadata)?)?;
    let overrides = overrides(&metadata)?;
    // Without test targets first: dev-dependencies turn on features (`test-support`) that can
    // hide an error of the build people would get.
    for targets in [&[][..], &["--all-targets"][..]] {
        let mut cmd = cargo();
        cmd.args(["clippy", "--locked", "--target", TARGET, "-p", "delu-pad"])
            .args(targets)
            .args(&overrides)
            .args(["--", "-D", "warnings"])
            .env("RC", &rc)
            .env("LIBSQLITE3_SYS_USE_PKG_CONFIG", "1")
            .env("SQLITE3_LIB_DIR", "not-linked");
        util::run(&mut cmd)?;
    }
    Ok(())
}

/// One `--config` per C-only crate: a `links` table for the target replaces its build script.
fn overrides(metadata: &serde_json::Value) -> Result<Vec<String>> {
    let packages = metadata["packages"]
        .as_array()
        .context("metadata: no packages")?;
    let mut out = Vec::new();
    for name in C_ONLY {
        let before = out.len();
        for links in packages
            .iter()
            .filter(|p| p["name"] == name)
            .filter_map(|p| p["links"].as_str())
        {
            out.push(format!(
                "--config=target.{TARGET}.{links}.rustc-link-lib=[]"
            ));
        }
        if out.len() == before {
            bail!("{name} is no longer a dependency with `links`: update C_ONLY");
        }
    }
    Ok(out)
}

/// `RC`, else `llvm-rc` on PATH, else the newest Android NDK's (the SDK folder is the one
/// scripts/android-build.sh uses).
fn llvm_rc() -> Option<OsString> {
    if let Some(rc) = std::env::var_os("RC") {
        return Some(rc);
    }
    let name = format!("llvm-rc{}", std::env::consts::EXE_SUFFIX);
    let on_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(&name))
            .find(|file| file.is_file())
    });
    let in_ndk = || {
        let ndk = std::env::var_os("ANDROID_NDK_HOME")
            .map(PathBuf::from)
            .or_else(newest_ndk)?;
        std::fs::read_dir(ndk.join("toolchains/llvm/prebuilt"))
            .ok()?
            .flatten()
            .map(|host| host.path().join("bin").join(&name))
            .find(|file| file.is_file())
    };
    on_path.or_else(in_ndk).map(PathBuf::into_os_string)
}

fn newest_ndk() -> Option<PathBuf> {
    let sdk = std::env::var_os("ANDROID_HOME").map_or_else(
        || "/opt/homebrew/share/android-commandlinetools".into(),
        PathBuf::from,
    );
    std::fs::read_dir(sdk.join("ndk"))
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .max_by_key(|path| {
            let version = path.file_name().unwrap_or_default().to_string_lossy();
            version
                .split('.')
                .map(|part| part.parse().unwrap_or(0))
                .collect::<Vec<u32>>()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_c_only_crate_gets_its_links_name_overridden() {
        let metadata = serde_json::json!({ "packages": [
            { "name": "libssh2-sys", "links": "ssh2" },
            { "name": "libgit2-sys", "links": "git2" },
            { "name": "ring", "links": "ring_core_9" },
            { "name": "libz-sys", "links": "z" },
            { "name": "serde", "links": null },
        ]});
        assert_eq!(
            overrides(&metadata).unwrap(),
            [
                "--config=target.x86_64-pc-windows-msvc.ring_core_9.rustc-link-lib=[]",
                "--config=target.x86_64-pc-windows-msvc.z.rustc-link-lib=[]",
                "--config=target.x86_64-pc-windows-msvc.ssh2.rustc-link-lib=[]",
                "--config=target.x86_64-pc-windows-msvc.git2.rustc-link-lib=[]",
            ]
        );
    }

    #[test]
    fn a_c_only_crate_that_is_gone_is_an_error() {
        let metadata = serde_json::json!({ "packages": [{ "name": "ring", "links": "r" }] });
        assert!(overrides(&metadata).is_err());
    }
}
