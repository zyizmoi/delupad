//! `guard version`: every copy of the version equals `[workspace.package].version` of the root
//! Cargo.toml, and every artefact name and bundle manifest takes the build stamp from
//! scripts/version.sh (docs/spec/VERSIONING.md section 3, docs/development/versioning.md). The
//! scripts/version.sh `check` command calls this.

use crate::util::{self, Report};
use anyhow::{Context, Result, bail};
use regex::Regex;
use std::collections::BTreeSet;
use std::process::Command;
use toml_edit::DocumentMut;

/// The highest Android versionCode ever shipped under the retired version-derived scheme (0.1.0 was
/// 100099, installed on the owner's phone). Android refuses a lower code as a downgrade, so no build
/// may compute one at or below this.
const LEGACY_VERSION_CODE_FLOOR: u64 = 100_099;
/// Google Play's versionCode cap.
const VERSION_CODE_CAP: u64 = 2_100_000_000;

/// Entry point.
pub fn run() -> Result<()> {
    let root = util::workspace_manifest()?;
    let v = root["workspace"]["package"]["version"]
        .as_str()
        .context("Cargo.toml: no [workspace.package] version")?
        .to_string();
    let semver = Regex::new(
        r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta)\.[1-9][0-9]*)?$",
    )?;
    if !semver.is_match(&v) {
        bail!("'{v}' is not X.Y.Z, X.Y.Z-alpha.N or X.Y.Z-beta.N (the forms a release can take)");
    }
    let mut report = Report::new("guard version");
    let mut ours: BTreeSet<String> = BTreeSet::new();
    let mut manifests: Vec<String> = Vec::new();
    for dir in ["crates", "apps"] {
        for entry in std::fs::read_dir(util::root().join(dir))?.flatten() {
            let rel = format!("{dir}/{}/Cargo.toml", entry.file_name().to_string_lossy());
            if util::root().join(&rel).exists() {
                manifests.push(rel);
            }
        }
    }
    manifests.push("xtask/Cargo.toml".into());
    manifests.sort();
    for rel in &manifests {
        let doc: DocumentMut = util::read(rel)?.parse()?;
        if let Some(name) = doc["package"]["name"].as_str() {
            ours.insert(name.to_string());
        }
        // The workspace crates inherit the version rather than type it.
        let inherits = doc["package"]["version"]
            .get("workspace")
            .and_then(|w| w.as_bool())
            == Some(true);
        if !inherits {
            report.bad(format!("{rel} does not use version.workspace = true"));
        }
    }
    // The web test crate is its own workspace: it types the version.
    let web_test = "crates/delu-llm/web-test/Cargo.toml";
    let doc: DocumentMut = util::read(web_test)?.parse()?;
    if let Some(name) = doc["package"]["name"].as_str() {
        ours.insert(name.to_string());
    }
    if doc["package"]["version"].as_str() != Some(v.as_str()) {
        report.bad(format!(
            "{web_test} has {:?}, the source (Cargo.toml) has {v}",
            doc["package"]["version"].as_str()
        ));
    }
    for lock in ["Cargo.lock", "crates/delu-llm/web-test/Cargo.lock"] {
        let Ok(text) = util::read(lock) else { continue };
        let doc: DocumentMut = text.parse()?;
        let Some(packages) = doc.get("package").and_then(|p| p.as_array_of_tables()) else {
            continue;
        };
        for p in packages {
            let name = p.get("name").and_then(|n| n.as_str()).unwrap_or_default();
            if ours.contains(name)
                && p.get("source").is_none()
                && p.get("version").and_then(|x| x.as_str()) != Some(v.as_str())
            {
                report.bad(format!(
                    "{lock} ({name}) has {:?}, the source (Cargo.toml) has {v}",
                    p.get("version").and_then(|x| x.as_str())
                ));
            }
        }
    }
    let iss = util::read("platforms/windows/delu-pad.iss")?;
    let define = format!("#define AppVersion \"{v}\"");
    if !iss.lines().any(|l| l.trim_start() == define) {
        report.bad(format!(
            "platforms/windows/delu-pad.iss does not define AppVersion as {v}"
        ));
    }
    // Android: Gradle takes the version from -P properties; a typed literal would be a second source.
    let gradle = util::read("platforms/android/app/build.gradle.kts")?;
    let typed = Regex::new(r#"(?m)^\s*version(Name|Code)\s*=\s*("|[0-9])"#)?;
    if typed.is_match(&gradle) {
        report.bad("platforms/android/app/build.gradle.kts types a versionName or versionCode; it must read -PdeluVersionName and -PdeluVersionCode");
    }
    if !(gradle.contains("deluVersionName") && gradle.contains("deluVersionCode")) {
        report.bad("platforms/android/app/build.gradle.kts does not read deluVersionName and deluVersionCode");
    }
    // Every script that names a build output or writes a bundle's metadata takes it from version.sh;
    // none types or reads a version of its own (docs/development/versioning.md).
    for script in [
        "scripts/android-build.sh",
        "scripts/mac-app.sh",
        "scripts/mac-dev.sh",
        "scripts/release.sh",
        "scripts/linux-personal.sh",
        "scripts/linux-personal-container.sh",
        "platforms/linux/package-linux.sh",
        "platforms/linux/package-appimage.sh",
        "platforms/web/build.sh",
    ] {
        if !util::read(script)?.contains("version.sh") {
            report.bad(format!(
                "{script} does not take its version from scripts/version.sh"
            ));
        }
    }
    for script in [
        "platforms/linux/package-linux.sh",
        "platforms/linux/package-appimage.sh",
    ] {
        if util::read(script)?.contains("Cargo.toml") {
            report.bad(format!(
                "{script} reads Cargo.toml for a version; take it from scripts/version.sh"
            ));
        }
    }
    for (script, old) in [
        ("scripts/android-build.sh", "name=delu-pad-$variant"),
        ("scripts/release.sh", "delu-pad-$version-macos"),
        ("platforms/linux/package-linux.sh", "delu-pad-$version"),
        ("platforms/linux/package-appimage.sh", "delu-pad-$version"),
    ] {
        if util::read(script)?.contains(old) {
            report.bad(format!(
                "{script} still names an artefact by hand ({old:?}); use scripts/version.sh artifact"
            ));
        }
    }
    for script in [
        "scripts/android-build.sh",
        "scripts/release.sh",
        "scripts/linux-personal-container.sh",
        "platforms/linux/package-linux.sh",
        "platforms/linux/package-appimage.sh",
    ] {
        if !util::read(script)?.contains("artifact") {
            report.bad(format!(
                "{script} does not use scripts/version.sh artifact for its file names"
            ));
        }
    }
    // The bundles' manifests carry the same stamp: CFBundleVersion the build number, DeluVersion the stamp.
    for (script, version, number) in [
        (
            "scripts/mac-app.sh",
            "<key>CFBundleShortVersionString</key><string>$core</string>",
            "<key>CFBundleVersion</key><string>$build</string>",
        ),
        (
            "scripts/release.sh",
            "<key>CFBundleShortVersionString</key><string>$core</string>",
            "<key>CFBundleVersion</key><string>$build_number</string>",
        ),
    ] {
        let text = util::read(script)?;
        for needle in [
            version,
            number,
            "<key>DeluVersion</key><string>$stamp</string>",
        ] {
            if !text.contains(needle) {
                report.bad(format!(
                    "{script} does not write {needle:?} into Info.plist"
                ));
            }
        }
    }

    // The stamp the artefact names are built from, and the names themselves (docs/development/versioning.md).
    let stamp = version_sh(&["stamp"], &[])?;
    // Read the time and the commit back from that one stamp, so a minute boundary cannot make the
    // guard compare two builds; this is also the container's path (it gets DELU_STAMP from the host).
    let time = version_sh(&["build-time"], &[("DELU_STAMP", &stamp)])?;
    let build_id = version_sh(&["build-id"], &[("DELU_STAMP", &stamp)])?;
    let number = version_sh(&["build-number"], &[])?;
    // Every stamp carries the UTC build time: <version>+<YYYYMMDD>T<HHMM>Z[.<sha7>[-dirty]]. A release
    // tag's stamp has no commit, every other build appends it.
    let time_re = Regex::new(
        r"^[0-9]{4}(?:0[1-9]|1[0-2])(?:0[1-9]|[12][0-9]|3[01])T(?:[01][0-9]|2[0-3])[0-5][0-9]Z$",
    )?;
    let stamp_re = Regex::new(&format!(
        r"^{}\+[0-9]{{4}}(?:0[1-9]|1[0-2])(?:0[1-9]|[12][0-9]|3[01])T(?:[01][0-9]|2[0-3])[0-5][0-9]Z(?:\.[0-9a-f]{{7}}(-dirty)?)?$",
        regex::escape(&v)
    ))?;
    if !stamp_re.is_match(&stamp) {
        report.bad(format!(
            "scripts/version.sh stamp is {stamp:?}: {v}+<YYYYMMDD>T<HHMM>Z at the release tag, else {v}+<YYYYMMDD>T<HHMM>Z.<sha7>[-dirty]"
        ));
    }
    if !time_re.is_match(&time) {
        report.bad(format!(
            "scripts/version.sh build-time is {time:?}, not YYYYMMDDTHHMMZ (UTC)"
        ));
    }
    let metadata = stamp.split_once('+').map_or("", |(_, id)| id);
    let want_metadata = if build_id.is_empty() {
        time.clone()
    } else {
        format!("{time}.{build_id}")
    };
    if metadata != want_metadata {
        report.bad(format!(
            "scripts/version.sh build-id is {build_id:?}, not the commit of the stamp {stamp:?} (metadata {metadata:?})"
        ));
    }
    match number.parse::<u64>() {
        Ok(n) if n <= LEGACY_VERSION_CODE_FLOOR => report.bad(format!(
            "scripts/version.sh build-number is {n}: at or below the retired scheme's {LEGACY_VERSION_CODE_FLOOR}, which Android refuses as a downgrade"
        )),
        Ok(n) if n >= VERSION_CODE_CAP => report.bad(format!(
            "scripts/version.sh build-number is {n}: at or over Google Play's {VERSION_CODE_CAP} cap"
        )),
        Ok(_) => {}
        Err(_) => report.bad(format!(
            "scripts/version.sh build-number is {number:?}, not a positive integer"
        )),
    }
    // A caller's stamp is used as it is (the Linux container's host names it), and its time and commit
    // are read back from it; a release stamp has no commit.
    let named = format!("{v}+20261207T0412Z.befd573");
    if version_sh(&["stamp"], &[("DELU_STAMP", named.as_str())])? != named {
        report
            .bad("scripts/version.sh stamp ignores DELU_STAMP (the Linux container's build name)");
    }
    if version_sh(&["build-id"], &[("DELU_STAMP", named.as_str())])? != "befd573" {
        report.bad("scripts/version.sh build-id ignores the commit in DELU_STAMP");
    }
    if version_sh(&["build-time"], &[("DELU_STAMP", named.as_str())])? != "20261207T0412Z" {
        report.bad("scripts/version.sh build-time ignores the time in DELU_STAMP");
    }
    let release_stamp = format!("{v}+20261207T0412Z");
    if !version_sh(&["build-id"], &[("DELU_STAMP", release_stamp.as_str())])?.is_empty() {
        report.bad("scripts/version.sh build-id names a commit for a release stamp");
    }
    let named_time = "20260102T0304Z";
    if !version_sh(&["stamp"], &[("DELU_BUILD_TIME", named_time)])?
        .starts_with(&format!("{v}+{named_time}"))
    {
        report.bad("scripts/version.sh stamp ignores DELU_BUILD_TIME");
    }
    let gradle = version_sh(&["gradle-args"], &[("DELU_STAMP", &stamp)])?;
    let gradle_want = format!("-PdeluVersionName={stamp} -PdeluVersionCode={number}");
    if gradle != gradle_want {
        report.bad(format!(
            "scripts/version.sh gradle-args prints {gradle:?}, not {gradle_want:?}"
        ));
    }
    let names: Vec<(&[&str], String)> = vec![
        (
            &["artifact", "apk", "--abi", "arm64", "--variant", "debug"],
            format!("delu-pad-{stamp}-arm64-debug.apk"),
        ),
        (
            &[
                "artifact",
                "apk",
                "--personal",
                "--abi",
                "arm64-v8a",
                "--variant",
                "debug",
            ],
            format!("delu-pad-{stamp}-personal-arm64-debug.apk"),
        ),
        (
            &[
                "artifact",
                "apk",
                "--abi",
                "x86_64",
                "--variant",
                "release",
                "--unsigned",
            ],
            format!("delu-pad-{stamp}-x86_64-release-unsigned.apk"),
        ),
        (
            &["artifact", "aab", "--abi", "arm64"],
            format!("delu-pad-{stamp}-arm64-release.aab"),
        ),
        (
            &["artifact", "linux", "--format", "tar", "--personal"],
            format!("delu-pad-{stamp}-personal-x86_64.tar.gz"),
        ),
        (
            &["artifact", "linux", "--format", "appimage"],
            format!("delu-pad-{stamp}-x86_64.AppImage"),
        ),
        (
            &["artifact", "macos", "--arch", "arm64", "--format", "zip"],
            format!("delu-pad-{stamp}-macos-arm64.zip"),
        ),
        (
            &[
                "artifact",
                "macos",
                "--arch",
                "x86_64",
                "--format",
                "dmg",
                "--unsigned",
            ],
            format!("delu-pad-{stamp}-macos-x86_64-unsigned.dmg"),
        ),
        (
            &["artifact", "macos", "--arch", "arm64", "--format", "dsym"],
            format!("dSYM-delu-pad-{stamp}-macos-arm64.zip"),
        ),
        (
            &["artifact", "alias", "--format", "apk", "--variant", "debug"],
            "delu-pad-latest.apk".to_string(),
        ),
        (
            &[
                "artifact",
                "alias",
                "--format",
                "apk",
                "--variant",
                "debug",
                "--personal",
            ],
            "delu-pad-personal-latest.apk".to_string(),
        ),
        (
            &[
                "artifact",
                "alias",
                "--format",
                "apk",
                "--variant",
                "release",
            ],
            "delu-pad-release-latest.apk".to_string(),
        ),
        (
            &["artifact", "alias", "--format", "aab"],
            "delu-pad-release-latest.aab".to_string(),
        ),
    ];
    for (args, want) in &names {
        let got = version_sh(args, &[("DELU_STAMP", &stamp)])?;
        if &got != want {
            report.bad(format!(
                "`scripts/version.sh {}` prints {got:?}, not {want:?}",
                args.join(" ")
            ));
        }
    }
    // The nightly DAG's contract: the pre-release, the UTC time, the commit and the whole stamp reach
    // the build scripts, and the versionCode comes from the nightly code space.
    let nightly = version_sh(
        &[
            "nightly-env",
            "--date",
            "20261204",
            "--sha",
            "abcdef0",
            "--run",
            "7",
        ],
        &[],
    )?;
    let field = |key: &str| {
        nightly
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{key}=")))
            .map(str::to_string)
    };
    let nightly_stamp =
        field("DELU_STAMP").context("scripts/version.sh nightly-env does not print DELU_STAMP")?;
    let nightly_version = field("DELU_NIGHTLY_VERSION")
        .context("scripts/version.sh nightly-env does not print DELU_NIGHTLY_VERSION")?;
    if nightly_version != nightly_stamp {
        report.bad(format!(
            "scripts/version.sh nightly-env prints DELU_NIGHTLY_VERSION {nightly_version:?}, not its DELU_STAMP {nightly_stamp:?}"
        ));
    }
    let nightly_time = field("DELU_BUILD_TIME")
        .context("scripts/version.sh nightly-env does not print DELU_BUILD_TIME")?;
    if !time_re.is_match(&nightly_time) {
        report.bad(format!(
            "scripts/version.sh nightly-env's time is {nightly_time:?}, not YYYYMMDDTHHMMZ (UTC)"
        ));
    }
    if !nightly_stamp.contains("-nightly.20261204+")
        || !nightly_stamp.ends_with(&format!("+{nightly_time}.abcdef0"))
    {
        report.bad(format!(
            "scripts/version.sh nightly-env's stamp is {nightly_stamp:?}, not <version>-nightly.20261204+<time>.abcdef0"
        ));
    }
    for line in [
        "DELU_PRERELEASE=nightly.20261204".to_string(),
        "DELU_BUILD_ID=abcdef0".to_string(),
        format!("DELU_BUILD_NUMBER={}", (20261204 - 20000000) * 100 + 7),
    ] {
        if !nightly.lines().any(|l| l.starts_with(&line)) {
            report.bad(format!(
                "scripts/version.sh nightly-env does not print {line:?}"
            ));
        }
    }
    report.finish(&format!("version {v}: no drift ({} manifests, the lock files, the Windows installer, Gradle, the bundle scripts and the artefact names, stamp {stamp})", manifests.len() + 1))
}

/// One `scripts/version.sh` command, its stdout trimmed, optionally with environment overrides.
fn version_sh(args: &[&str], env: &[(&str, &str)]) -> Result<String> {
    let script = util::root().join("scripts/version.sh");
    let mut cmd = Command::new("bash");
    cmd.arg(&script).args(args).current_dir(util::root());
    for (key, value) in env {
        cmd.env(key, value);
    }
    let out = cmd
        .output()
        .with_context(|| format!("running {} {}", script.display(), args.join(" ")))?;
    if !out.status.success() {
        bail!(
            "scripts/version.sh {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}
