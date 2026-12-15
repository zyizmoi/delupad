//! `guard no-keychain-dev`: a debug build of the app never opens the system keychain, and a
//! scripted run never opens it in any profile.
//!
//! Every debug build keeps provider keys, ChatGPT tokens and sync secrets in memory for the
//! session (`delu_settings::SESSION_ONLY_DEV`): a rebuild changes the ad-hoc code signature,
//! so macOS re-prompts for keychain items an earlier build created. Release, beta and
//! `personal` builds keep the keychain in a normal run. But the UI harness, devtools scripts
//! and perf probes set `DELU_IN_MEMORY_SECRETS=1` on the child themselves
//! (`delu_settings::secrets_forced_memory`): a scripted run against a copied library must
//! never open, prompt for, migrate or delete the owner's real entries, whatever profile the
//! binary was built with. The switch can only turn the keychain off; the runners refuse a
//! binary that predates it.
//!
//! The check is textual, like `guard brand`: every `NativeSecretStore::open` in the app's
//! sources must be in one of the three gated stores below, behind the session-only gate
//! (`SESSION_ONLY_DEV` or `session_only`) earlier in the same file, and each gated store must
//! still hold its open (a missing open means the guard proves nothing). Remove-data's
//! keychain delete must sit behind the forced-memory switch. Every script that launches
//! the app directly under `tools/`, `scripts/` or `cicd/` goes through the one shared
//! launcher (`tools/app_launch.py`), which sets the switch itself, defaults to the debug
//! binary, refuses a binary without the switch, and needs an explicit acknowledgement
//! for a release one.

use crate::util::{self, Report, git_files};
use anyhow::Result;

/// The native open every gated store reaches only past the session-only gate.
const NEEDLE: &str = "NativeSecretStore::open";
/// The gate constant (`apps/delu-pad/src/delu_settings.rs`).
const GATE: &str = "SESSION_ONLY_DEV";
/// The only app sources that may open the system keychain, each behind [`GATE`].
const ALLOWED: &[&str] = &[
    "apps/delu-pad/src/android.rs",
    "apps/delu-pad/src/delu_settings.rs",
    "apps/delu-pad/src/delu_sync/native.rs",
];

/// True when every native open in `source` comes after a session-only gate mention
/// (`SESSION_ONLY_DEV`, or the `session_only()` helper that folds it with the env switch).
fn gated(source: &str) -> bool {
    let gate = [source.find(GATE), source.find("session_only")]
        .into_iter()
        .flatten()
        .min();
    let Some(gate) = gate else {
        return false;
    };
    source.match_indices(NEEDLE).all(|(i, _)| i > gate)
}

/// True when `source` mentions `first` before `second` (both present).
fn before(source: &str, first: &str, second: &str) -> bool {
    match (source.find(first), source.find(second)) {
        (Some(a), Some(b)) => a < b,
        _ => false,
    }
}

/// One required textual fact about `file`; absent, the report names it.
fn required(report: &mut Report, file: &str, needle: &str, why: &str) {
    match util::read(file) {
        Ok(source) if source.contains(needle) => {}
        _ => report.bad(format!("{file}: {why}")),
    }
}

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard no-keychain-dev");
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for file in git_files(false, &["apps/delu-pad/src"])? {
        if !file.ends_with(".rs") {
            continue;
        }
        let source = util::read(&file)?;
        if !source.contains(NEEDLE) {
            continue;
        }
        if ALLOWED.contains(&file.as_str()) {
            seen.insert(file.clone());
            if !gated(&source) {
                report.bad(format!(
                    "{file}: a native keychain open is not behind {GATE}; a debug build would open the system keychain"
                ));
            }
        } else {
            report.bad(format!(
                "{file}: opens the system keychain outside the gated stores; route it through {GATE} or remove it"
            ));
        }
    }
    for file in ALLOWED {
        if !seen.contains(*file) {
            report.bad(format!(
                "{file}: no {NEEDLE} found; the guard cannot prove the gate is still there"
            ));
        }
    }
    // The forced-memory switch: defined once, applied at every keychain path a scripted
    // run can reach, and set by the runners themselves (never inherited).
    required(
        &mut report,
        "apps/delu-pad/src/delu_settings.rs",
        "fn secrets_forced_memory",
        "no forced-memory switch; a scripted release-profile run would open the real keychain",
    );
    required(
        &mut report,
        "apps/delu-pad/src/delu_sync/native.rs",
        "session_only()",
        "the sync store open is not behind the session-only gate",
    );
    match util::read("apps/delu-pad/src/remove_data.rs") {
        Ok(source)
            if before(
                &source,
                "secrets_forced_memory",
                "KeyringSecretStore::platform",
            ) => {}
        _ => report.bad(
            "apps/delu-pad/src/remove_data.rs: the keychain delete is not behind \
             secrets_forced_memory; a scripted run could delete real entries"
                .to_string(),
        ),
    }
    // Every direct app launch goes through the one shared launcher.
    required(
        &mut report,
        "tools/app_launch.py",
        "DELU_IN_MEMORY_SECRETS",
        "the shared launcher does not set the forced-memory switch",
    );
    required(
        &mut report,
        "tools/app_launch.py",
        "has no in-memory secrets switch",
        "the shared launcher does not refuse a binary without the switch",
    );
    required(
        &mut report,
        "tools/harness/run.py",
        "app_launch",
        "the harness runner does not launch through the shared launcher",
    );
    required(
        &mut report,
        "tools/perf/idle_probe.py",
        "app_launch",
        "the idle probe does not launch through the shared launcher",
    );
    for file in git_files(false, &["tools", "scripts", "cicd"])? {
        if file == "tools/app_launch.py"
            || !["py", "sh", "yaml", "yml"]
                .into_iter()
                .any(|ext| file.ends_with(ext))
        {
            continue;
        }
        let source = util::read(&file)?;
        if launches_app_directly(&source) && !source.contains("app_launch") {
            report.bad(format!(
                "{file}: launches the app directly; route it through tools/app_launch.py \
                 (switch set, debug default, release needs an explicit acknowledgement)"
            ));
        }
    }
    report.finish("debug and scripted runs never open the system keychain")
}

/// Textual shape of starting the app binary oneself (as opposed to driving
/// `run.py`/`idle_probe.py`, which launch through the shared helper).
fn launches_app_directly(source: &str) -> bool {
    [
        "subprocess.run(binary",
        "Popen(binary",
        "Popen([binary",
        "Popen([str(binary)",
    ]
    .iter()
    .any(|p| source.contains(p))
}

#[cfg(test)]
mod tests {
    use super::{before, gated, launches_app_directly};

    #[test]
    fn an_open_behind_the_gate_passes() {
        assert!(gated(
            "if !SESSION_ONLY_DEV {\n NativeSecretStore::open(s) }"
        ));
        assert!(gated("SESSION_ONLY_DEV\n…\nNativeSecretStore::open(s)"));
    }

    #[test]
    fn an_ungated_open_fails() {
        assert!(!gated("NativeSecretStore::open(s)"));
        assert!(!gated("no gate here, one open: NativeSecretStore::open(s)"));
    }

    #[test]
    fn an_open_before_the_gate_fails() {
        assert!(!gated("NativeSecretStore::open(s)\nSESSION_ONLY_DEV"));
    }

    #[test]
    fn an_open_behind_session_only_passes() {
        assert!(gated("if !session_only() {\n NativeSecretStore::open(s) }"));
    }

    #[test]
    fn direct_launches_are_recognised() {
        assert!(launches_app_directly("subprocess.run(binary, env=env)"));
        assert!(launches_app_directly(
            "Popen([str(binary), '-ApplePersistenceIgnoreState'])"
        ));
        assert!(!launches_app_directly(
            "subprocess.run([sys.executable, run_py])"
        ));
        assert!(!launches_app_directly("client_for(&config)"));
    }

    #[test]
    fn before_needs_both_in_order() {
        assert!(before("gate\nopen", "gate", "open"));
        assert!(!before("open\ngate", "gate", "open"));
        assert!(!before("gate only", "gate", "open"));
    }
}
