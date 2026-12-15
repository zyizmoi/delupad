//! `guard no-voice`: voice capture (the `voice` feature: `apps/delu-pad/src/voice/`,
//! `crates/delu-voice`) cannot reach any build. Owner decision, 15 Dec 2026: "voice
//! disabled everywhere". The feature stays defined so the code and its tests keep
//! compiling with `--features voice`, but no shipped or dev recipe passes it, and a
//! default build shows no entry point (no Voice settings page, palette command,
//! shortcut, mic or Unfiled row; pinned by the app tests in `voice/mod.rs` and
//! `delu_palette.rs`).
//!
//! 1. No shipped or dev feature set resolves `voice`; it is not a default feature, no
//!    other feature forwards it, and `delu-voice` is linked only through it. The old
//!    `dock-mic` flag is gone (folded into `voice`). A positive control
//!    (`--features voice`) proves the check can fail.
//! 2. No script, CI file or justfile recipe passes the feature — dev recipes included:
//!    unlike `no-updater` there is no allowlist. Running the voice tests by hand with
//!    `--features voice` is the only way the code is built.
//! 3. No platform manifest asks for the microphone: no usage description in the release
//!    Info.plist, no audio-input entitlement, no `RECORD_AUDIO`, no Flatpak PulseAudio
//!    socket, and the web page denies the microphone. System-keyboard dictation needs
//!    none of these: it arrives as committed text through the input method (macOS text
//!    system, the phone keyboard, the browser's textarea bridge), so nothing here may
//!    come back while the feature is off.

use crate::util::{self, Report, cargo};
use anyhow::Result;
use toml_edit::DocumentMut;

/// The app feature sets builds use: the default graph, beta, the owner's personal
/// (alpha) builds, the Perf HUD dev builds, and the quick web build's set.
const FEATURE_SETS: &[&[&str]] = &[
    &[],
    &["beta"],
    &["personal"],
    &["perf-hud"],
    &["dev-proxy", "dev-seed", "debug-api"],
];

/// True when a line hands `voice` to a build through the `DELU_APP_FEATURES`
/// environment variable the Linux packaging scripts forward (`DELU_APP_FEATURES=voice`,
/// `DELU_APP_FEATURES="voice"`, `-e DELU_APP_FEATURES=beta,voice`). Forwarding the
/// variable itself (`DELU_APP_FEATURES=$DELU_APP_FEATURES`) passes nothing by itself:
/// the value is judged where it is set.
fn env_passes_voice(line: &str) -> bool {
    let mut rest = line;
    while let Some(at) = rest.find("DELU_APP_FEATURES=") {
        let after = &rest[at + "DELU_APP_FEATURES=".len()..];
        let value: String = after
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != ')' && *c != ';')
            .collect();
        let value = value.trim_matches(['"', '\'']);
        if !value.starts_with('$')
            && value
                .split(',')
                .any(|f| f.trim_matches(['"', '\'']) == "voice")
        {
            return true;
        }
        rest = &rest[at + "DELU_APP_FEATURES=".len()..];
    }
    false
}

/// True when a line passes `voice` to cargo: through `--features` or its short form
/// `-F`, in any of the forms used in scripts (`--features voice`,
/// `--features=voice`, `-F voice`, `-Fvoice`, `--features perf-hud,voice`,
/// quoted), or by `--all-features`, which turns it on too. Mirrors guard/no-updater.
fn passes_voice(line: &str) -> bool {
    if env_passes_voice(line) {
        return true;
    }
    if line
        .split_whitespace()
        .any(|w| w.trim_matches(['"', '\'']) == "--all-features")
    {
        return true;
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    for (i, word) in words.iter().enumerate() {
        let word = word.trim_matches(['"', '\'']);
        let list = if let Some(v) = word.strip_prefix("--features=") {
            v
        } else if word == "--features" || word == "-F" {
            words.get(i + 1).copied().unwrap_or("")
        } else if let Some(v) = word.strip_prefix("-F").filter(|v| !v.is_empty()) {
            v.trim_start_matches('=')
        } else {
            continue;
        };
        if list
            .split(',')
            .any(|f| f.trim_matches(['"', '\'']) == "voice")
        {
            return true;
        }
    }
    false
}

/// Every feature of the manifest that `default` turns on, following the feature table
/// (a feature that lists another local feature turns it on too). Mirrors
/// guard/no-updater.
fn default_closure(doc: &DocumentMut) -> Vec<String> {
    let Some(features) = doc.get("features").and_then(|f| f.as_table()) else {
        return Vec::new();
    };
    let mut seen: Vec<String> = Vec::new();
    let mut todo: Vec<String> = vec!["default".to_string()];
    while let Some(name) = todo.pop() {
        let Some(list) = features.get(&name).and_then(|v| v.as_array()) else {
            continue;
        };
        for f in list.iter().filter_map(|v| v.as_str()) {
            if f.contains('/') || f.starts_with("dep:") || seen.iter().any(|s| s == f) {
                continue;
            }
            seen.push(f.to_string());
            todo.push(f.to_string());
        }
    }
    seen
}

fn voice_in_tree(extra: &[&str]) -> Result<bool> {
    // Inverting the app package itself lists its own resolved feature nodes
    // (`delu-pad feature "voice" (command-line)`); a forward listing hides them.
    let mut c = cargo();
    c.args([
        "tree", "-p", "delu-pad", "-e", "features", "-i", "delu-pad", "--prefix", "none",
    ])
    .args(extra);
    Ok(util::output(&mut c)?
        .lines()
        .any(|l| l.contains("delu-pad feature \"voice\"")))
}

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard no-voice");

    // 1. The manifest: `voice` is no default, no other feature forwards it, the old
    //    `dock-mic` flag is folded in (gone), and `delu-voice` links only through it.
    let text = util::read("apps/delu-pad/Cargo.toml")?;
    let doc: DocumentMut = text.parse()?;
    if default_closure(&doc).iter().any(|f| f == "voice") {
        report.bad("apps/delu-pad/Cargo.toml makes the voice feature a default feature");
    }
    if let Some(features) = doc.get("features").and_then(|f| f.as_table()) {
        if features.get("dock-mic").is_some() {
            report.bad("apps/delu-pad/Cargo.toml still defines dock-mic; it is folded into voice");
        }
        for (name, value) in features.iter() {
            if name == "voice" {
                continue;
            }
            if value
                .as_array()
                .is_some_and(|list| list.iter().filter_map(|v| v.as_str()).any(|f| f == "voice"))
            {
                report.bad(format!(
                    "apps/delu-pad/Cargo.toml feature {name} turns on voice; a build could carry it"
                ));
            }
        }
    }
    let linked_only_by_voice = doc
        .get("dependencies")
        .and_then(|d| d.as_table())
        .and_then(|t| t.get("delu-voice"))
        .and_then(|i| i.as_table_like())
        .and_then(|t| t.get("optional"))
        .and_then(|o| o.as_value())
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !linked_only_by_voice {
        report.bad(
            "apps/delu-pad/Cargo.toml links delu-voice unconditionally; make it optional (dep:delu-voice)",
        );
    }

    // 2. The feature graphs: no `voice` feature node in any shipped or dev set; the
    //    positive control proves the tree output really carries feature nodes.
    for set in FEATURE_SETS {
        let joined = set.join(",");
        let extra: Vec<&str> = if set.is_empty() {
            Vec::new()
        } else {
            vec!["--features", &joined]
        };
        if voice_in_tree(&extra)? {
            report.bad(format!(
                "the feature set [{joined}] resolves the voice feature"
            ));
        }
    }
    if !voice_in_tree(&["--features", "voice"])? {
        report.bad("sanity: --features voice shows no voice feature node (this check is stale)");
    }

    // 3. Scripts, CI and the justfile: nothing passes the feature, dev recipes
    //    included (no allowlist, unlike guard no-updater).
    let root = util::root();
    let scripted = ["yml", "yaml", "sh", "ps1", "py"];
    for f in util::git_files(true, &["cicd", "scripts", "platforms"])? {
        let ext = f.rsplit('.').next().unwrap_or_default();
        if !scripted.contains(&ext) || f.starts_with("cicd/.dagu/") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        if let Some((n, _)) = text
            .lines()
            .enumerate()
            .find(|(_, line)| passes_voice(line))
        {
            report.bad(format!(
                "{f}:{} passes the voice feature; no recipe may pass it (owner decision, 15 Dec 2026)",
                n + 1
            ));
        }
    }
    for (n, line) in util::read("justfile")?.lines().enumerate() {
        if passes_voice(line) {
            report.bad(format!(
                "justfile:{} passes the voice feature; no recipe may pass it",
                n + 1
            ));
        }
    }

    // 4. Platform manifests: no microphone permission or speech text while the feature
    //    is off. System-keyboard dictation needs none of these (see the module doc).
    let release = util::read("scripts/release.sh")?;
    for key in [
        "NSMicrophoneUsageDescription",
        "NSSpeechRecognitionUsageDescription",
    ] {
        if release.contains(key) {
            report.bad(format!(
                "scripts/release.sh writes {key}; voice is off, so no speech text ships"
            ));
        }
    }
    let entitlements = util::read("platforms/macos/delu-pad.entitlements")?;
    if entitlements.contains("device.audio-input") {
        report.bad("platforms/macos/delu-pad.entitlements grants audio-input; voice is off");
    }
    let manifest = util::read("platforms/android/app/src/main/AndroidManifest.xml")?;
    if manifest.contains("RECORD_AUDIO") {
        report.bad("the Android manifest requests RECORD_AUDIO; voice is off");
    }
    let flatpak = util::read("platforms/linux/flatpak/app.delu.pad.yml")?;
    if flatpak.to_lowercase().contains("pulseaudio") {
        report.bad("the Flatpak manifest opens a PulseAudio socket; voice is off");
    }
    let headers = util::read("platforms/web/_headers")?;
    if !headers.contains("microphone=()") || headers.contains("microphone=(self)") {
        report.bad(
            "platforms/web/_headers must deny the microphone (microphone=()) while voice is off",
        );
    }

    report.finish("ok")
}

#[cfg(test)]
mod tests {
    use super::passes_voice;

    #[test]
    fn finds_voice_in_env_assignments_too() {
        for line in [
            "DELU_APP_FEATURES=voice scripts/linux-build.sh",
            "exec env DELU_APP_FEATURES=voice scripts/linux-build.sh \"$@\"",
            "DELU_APP_FEATURES=\"voice\"",
            "DELU_APP_FEATURES=beta,voice",
            "-e DELU_APP_FEATURES=perf-hud,voice",
            "export DELU_APP_FEATURES='voice'",
        ] {
            assert!(passes_voice(line), "{line}");
        }
        for line in [
            "DELU_APP_FEATURES=beta",
            "DELU_APP_FEATURES=perf-hud,updater",
            "feature_args=(-e \"DELU_APP_FEATURES=$DELU_APP_FEATURES\")",
            "echo \"DELU_APP_FEATURES=$DELU_APP_FEATURES (a dev-feature variant)\"",
        ] {
            assert!(!passes_voice(line), "{line}");
        }
    }

    #[test]
    fn finds_voice_in_every_feature_list_form() {
        for line in [
            "--features voice",
            "--features=voice",
            "-F voice",
            "-Fvoice",
            "--features perf-hud,voice",
            "--features \"voice\"",
            "--all-features",
        ] {
            assert!(passes_voice(line), "{line}");
        }
        for line in [
            "--features beta",
            "--features perf-hud,updater",
            "cargo build -p delu-pad",
            "# the voice feature stays off in every build",
            "cargo xtask guard no-voice",
        ] {
            assert!(!passes_voice(line), "{line}");
        }
    }
}
