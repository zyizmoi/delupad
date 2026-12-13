//! `guard brand`: an old brand asset, the old "d" tile or the old name does not come back
//! (design/logo/INVENTORY.md).
//!
//! 1. No tracked file under the asset folders has the hash of a retired icon.
//! 2. The retired brand art paths do not exist.
//! 3. The "d" letter tile is not drawn in the app shell or the mockups.
//! 4. The files every platform needs are present.
//! 5. The old name does not come back: no tracked file outside the exempt ones contains it in any
//!    case. Exempt: our own docs (*.md, docs/, design/), which explain what changed from the fork,
//!    the upstream licence notice, this guard and unmodified upstream Zed source.
//! 6. The product's two-word name does not come back: no tracked file outside vendor/,
//!    lockfiles and the allowlist (the rename note, the Windows installer's legacy
//!    shortcut cleanup) contains it in any case.

use crate::util::{self, Report, git_files, root};
use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Command;

/// sha256, and the path the retired asset had.
const DENIED: &[(&str, &str)] = &[
    (
        "3f32dbe31f9763727cbc38d47f54be6fd270d31214427872aa554e4baf83554e",
        "apps/delu-pad/assets/branding/app-icon.png",
    ),
    (
        "7e36a518289912ae6ff81ff80d0071961e246b6be882b48f2b3734bfe63ed24d",
        "apps/delu-pad/assets/branding/app-icon.ico",
    ),
    (
        "be8954b92a2a2af00f7cbc90e8136c4b4a3ed9b050c3d91cbe441c97433c3138",
        "platforms/web/icons/icon-512.png",
    ),
    (
        "7e2f665c11cbb33ba8389847d6ba4d7340ccc45268a812fdb72071bf4f002229",
        "platforms/web/icons/icon-192.png",
    ),
    (
        "d9dc59309ba704c5195885b73967582f1fa6f486ddbb14e37321381679eabe31",
        "platforms/web/icons/apple-touch-icon.png",
    ),
    (
        "452880d3f92a13e6fde73f344efc40024d6310a5ec4e3899bf4ce89c415e78ae",
        "platforms/web/icons/icon-maskable-512.png",
    ),
    (
        "7e2f665c11cbb33ba8389847d6ba4d7340ccc45268a812fdb72071bf4f002229",
        "platforms/android/app/src/main/res/mipmap-xxxhdpi/ic_launcher.png",
    ),
    (
        "64dd67d9f4b92f8e7fffa22316fea51013a338c262466cbb5c26bf57c09d9eee",
        "platforms/android/app/src/main/res/mipmap-xxxhdpi/ic_launcher_foreground.png",
    ),
    (
        "6e630173ec84f1a6a5a15a110a554cbc0c85db1e2bfcaca5a44005240c5bc359",
        "platforms/windows/wizard-logo.bmp",
    ),
];

/// Retired brand art. The old name inside a path is built, so no source line holds it.
fn retired_paths() -> [String; 3] {
    [
        "apps/delu-pad/assets/branding/hamster-source.png".into(),
        format!("apps/delu-pad/assets/branding/{}{}-q", "qui", "et"),
        "platforms/web/icon.png".into(),
    ]
}

const REQUIRED: &[&str] = &[
    "apps/delu-pad/assets/branding/app-icon.png",
    "apps/delu-pad/assets/branding/app-icon.ico",
    "apps/delu-pad/assets/branding/app-icon-dev.png",
    "apps/delu-pad/assets/branding/delu-pad-symbol-small.svg",
    // the live mark's layers (apps/delu-pad/src/delu_face.rs)
    "apps/delu-pad/assets/branding/delu/pad.svg",
    "apps/delu-pad/assets/branding/delu/ear.svg",
    "apps/delu-pad/assets/branding/delu/eyes-shut.svg",
    "apps/delu-pad/assets/branding/delu/eyes-open.svg",
    "apps/delu-pad/assets/branding/delu/mouth.svg",
    "apps/delu-pad/assets/branding/delu/pad-mono.svg",
    "apps/delu-pad/assets/branding/delu/mouth-wave.svg",
    // Delu as an agent or character, one colour (cut from the kit by scripts/brand-assets.sh)
    "apps/delu-pad/assets/icons/delu-mark.svg",
    // the worried mark and its kit masters: what Delu looks like when something went wrong
    "apps/delu-pad/assets/icons/delu-mark-error.svg",
    "design/logo/svg/delu-pad-symbol-small-worried-color.svg",
    "design/logo/svg/delu-pad-symbol-small-worried-black.svg",
    "platforms/windows/wizard-logo.bmp",
    "platforms/web/icons/favicon.svg",
    "platforms/web/icons/favicon.ico",
    "platforms/web/icons/favicon-16.png",
    "platforms/web/icons/favicon-32.png",
    "platforms/web/icons/apple-touch-icon.png",
    "platforms/web/icons/icon-192.png",
    "platforms/web/icons/icon-512.png",
    "platforms/web/icons/icon-maskable-512.png",
    "platforms/web/icons/mask-icon.svg",
    "platforms/web/icons/og-image.png",
    "platforms/android/app/src/main/res/drawable/ic_launcher_monochrome.xml",
    "platforms/android/app/src/main/res/mipmap-xxxhdpi/ic_launcher_foreground.png",
];
/// `git grep -nIi <needle>` hits in tracked files, minus `excludes` (pathspecs).
/// An exit other than 0 (hits) or 1 (none) is an error, not "no hits": a bad
/// pathspec must not pass as a clean tree.
fn tracked_hits(root: &Path, needle: &str, excludes: &[&str]) -> Result<Vec<String>> {
    let mut grep = Command::new("git");
    let mut args = vec!["grep", "-nIi", needle, "--", "."];
    args.extend(excludes.iter().copied());
    grep.current_dir(root).args(args);
    let out = grep.output()?;
    match out.status.code() {
        Some(0 | 1) => {}
        code => bail!(
            "git grep failed ({}): {}",
            code.map_or_else(|| "killed by a signal".to_string(), |c| format!("exit {c}")),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(String::from)
        .collect())
}

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard brand");
    let root = root();

    let dirs = [
        "apps/delu-pad/assets",
        "platforms",
        "design/mobile",
        "design/ideas",
    ];
    let mut files = git_files(true, &dirs)?;
    files.extend(git_files(true, &["design/*.png"])?);
    let images = [".png", ".ico", ".bmp", ".icns", ".tiff", ".tif", ".webp"];
    for f in files
        .iter()
        .filter(|f| images.iter().any(|e| f.ends_with(e)))
    {
        let Ok(bytes) = std::fs::read(root.join(f)) else {
            continue;
        };
        let sum = format!("{:x}", Sha256::digest(&bytes));
        if let Some((_, was)) = DENIED.iter().find(|(h, _)| *h == sum) {
            report.bad(format!("a retired brand asset is back: {f} (was {was})"));
        }
    }
    for p in &retired_paths() {
        if root.join(p).exists() {
            report.bad(format!("retired brand art exists: {p}"));
        }
    }

    let shell = util::read("apps/delu-pad/src/delu_shell.rs")?;
    if shell.contains(".child(\"d\")") {
        report.bad("apps/delu-pad/src/delu_shell.rs draws the \"d\" tile again");
    }
    // the sidebar tile is the live mark: the small symbol's layers, drawn by delu_face
    if !shell.contains("delu_face::face") {
        report.bad("the sidebar tile no longer uses the logo symbol");
    }
    for m in [
        "design/mockup.html",
        "design/mockup-mobile.html",
        "design/mockup-ideas.build.mjs",
        "design/mockup-ideas.html",
    ] {
        if util::read(m).is_ok_and(|t| t.contains("<span class=\"logo\">d</span>")) {
            report.bad(format!("{m} draws the \"d\" tile again"));
        }
    }
    for f in REQUIRED {
        if !root.join(f).is_file() {
            report.bad(format!("missing {f} (run scripts/brand-assets.sh)"));
        }
    }
    if !util::read("platforms/web/index.html")?.contains("favicon.svg") {
        report.bad("platforms/web/index.html does not link the SVG favicon");
    }
    if !util::read("platforms/android/app/src/main/res/mipmap-anydpi-v26/ic_launcher.xml")?
        .contains("monochrome")
    {
        report.bad("the Android adaptive icon has no monochrome layer");
    }

    // 5. The old name. -I skips binary files. The needle is built, so this file does not hold it.
    let needle = ["qui", "et"].concat();
    let hits = tracked_hits(
        root,
        &needle,
        &[
            ":!*.md",
            ":!docs",
            ":!design",
            ":!xtask/src/guard/brand.rs",
            ":!vendor/gpui/crates/gpui/src/profiler/journal.rs",
            ":!vendor/zed/crates/gpui/src/profiler/journal.rs",
            // CC0's "quiet enjoyment" clause in upstream notify's licence file (vendor/notify).
            ":!vendor/notify/LICENSE-CC0",
        ],
    )?;
    if !hits.is_empty() {
        report.bad("the old name is back (outside the allowlist):");
        for h in hits.iter().take(20) {
            eprintln!("{h}");
        }
    }
    // 6. The product's two-word name (Delupad since 2026-12-13). The needle is built, so
    //    this file does not hold it either. Outside vendor/, lockfiles and the allowlist:
    //    the rename note, and the Windows installer, whose [InstallDelete] lines still
    //    name the pre-rename shortcuts they remove.
    let product = ["delu", " pad"].concat();
    let hits = tracked_hits(
        root,
        &product,
        &[
            ":!Cargo.lock",
            ":!docs/development/rename-delupad.md",
            ":!platforms/windows/delu-pad.iss",
            ":!vendor",
            ":!xtask/src/guard/brand.rs",
        ],
    )?;
    if !hits.is_empty() {
        report.bad("the two-word product name is back (outside the allowlist):");
        for h in hits.iter().take(20) {
            eprintln!("{h}");
        }
    }
    // The dev bundle says Delupad Dev.
    if !util::read("scripts/dev-bundle.sh")?.contains("<string>Delupad Dev</string>") {
        report.bad("scripts/dev-bundle.sh no longer names the dev app Delupad Dev");
    }
    report.finish("passed")
}
