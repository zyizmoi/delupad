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
//! sources must be in one of the gated files below, behind the session-only gate
//! (`SESSION_ONLY_DEV` or `session_only`) earlier in the same file, and each gated store must
//! still hold its open (a missing open means the guard proves nothing). The sync store opens
//! through `Keychain::for_sync` and is held to the same rule. Remove-data's
//! keychain delete must sit behind the forced-memory switch. One rule for launches:
//! only `tools/app_launch.py` may start the app; any other file under `tools/`,
//! `scripts/` that names the app binary or bundle on a launch line fails,
//! unless it is on the short allow list in `run` (packaging steps that never run a
//! scripted launch on a copied library, each with its reason).

use crate::util::{self, Report, git_files};
use anyhow::Result;

/// The native open every gated store reaches only past the session-only gate.
const NEEDLE: &str = "NativeSecretStore::open";
/// The sync store's open: it makes the keychain of `delu_settings.rs` that holds a refusal.
const SYNC_OPEN: &str = "Keychain::for_sync(";
/// The one file that may hold [`SYNC_OPEN`].
const SYNC_STORE: &str = "apps/delu-pad/src/delu_sync/native.rs";
/// The gate constant (`apps/delu-pad/src/delu_settings.rs`).
const GATE: &str = "SESSION_ONLY_DEV";
/// The only app sources that may open the system keychain, each behind [`GATE`].
const ALLOWED: &[&str] = &[
    "apps/delu-pad/src/android.rs",
    "apps/delu-pad/src/delu_settings.rs",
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
        if source.contains(SYNC_OPEN) && file != SYNC_STORE {
            report.bad(format!(
                "{file}: opens the sync keychain outside {SYNC_STORE}, past its session-only gate"
            ));
        }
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
    match util::read(SYNC_STORE) {
        Ok(source)
            if before(
                &source,
                "if crate::delu_settings::session_only()",
                SYNC_OPEN,
            ) => {}
        _ => report.bad(format!(
            "{SYNC_STORE}: the sync store open is not behind the session-only gate"
        )),
    }
    match util::read("apps/delu-pad/src/remove_data.rs") {
        Ok(source)
            if before(
                &source,
                "secrets_forced_memory",
                "KeyringSecretStore::platform",
            ) => {}
        _ => report.bad(String::from(
            "apps/delu-pad/src/remove_data.rs: the keychain delete is not behind \
             secrets_forced_memory; a scripted run could delete real entries",
        )),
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
    // The one launch rule: only tools/app_launch.py starts the app. A file
    // under tools/ or scripts/ that names the app binary or bundle on
    // a launch line fails, unless it is allow-listed here for a reason that
    // is not a scripted launch on a copied library:
    // - tools/perf/perf_run.py: builds/copies the release binary, launches
    //   only idle_probe.py/run.py (python), never the binary itself.
    // - tools/harness/npe_matrix.py: runs cargo test binaries only
    //   (cfg(test) secret stores in every profile).
    // - scripts/mac-app.sh: packaging; its launch is on a scratch library and
    //   carries DELU_IN_MEMORY_SECRETS=1 inline.
    // - scripts/components.sh: owner-interactive component gallery; its
    //   launch carries DELU_IN_MEMORY_SECRETS=1 inline.
    // - scripts/perf-startup.sh: hyperfine wrapper; launches only
    //   startup_probe.py, which goes through the shared launcher (the
    //   release acknowledgement is exported there).
    // - tools/perf/launch/mkbundle.sh: packaging; copies a built binary
    //   into a bundle, never runs it.
    // - scripts/mac-dev.sh: owner-interactive dev launcher on its forced
    //   scratch library (dev-library.sh refuses any other path); both
    //   launch lines carry DELU_IN_MEMORY_SECRETS=1 (checked below).
    // - scripts/xtask.sh: launches the xtask binary itself, never the app.
    const LAUNCH_ALLOW: &[&str] = &[
        "tools/perf/perf_run.py",
        "tools/harness/npe_matrix.py",
        "scripts/mac-app.sh",
        "scripts/components.sh",
        "scripts/perf-startup.sh",
        "tools/perf/launch/mkbundle.sh",
        "scripts/mac-dev.sh",
        "scripts/xtask.sh",
    ];
    for file in git_files(false, &["tools", "scripts"])? {
        if file == "tools/app_launch.py"
            || LAUNCH_ALLOW.contains(&file.as_str())
            || !["py", "sh", "yaml", "yml"]
                .into_iter()
                .any(|ext| file.ends_with(ext))
        {
            continue;
        }
        let source = util::read(&file)?;
        if uses_shared_launcher(&source) {
            continue;
        }
        if let Some(line) = source.lines().find(|l| launch_line(l)) {
            report.bad(format!(
                "{file}: starts the app outside tools/app_launch.py ({line}); route it \
                 through the shared launcher, or allow-list it in the guard with a reason"
            ));
        }
    }
    // An allow-listed shell launcher may start the app only with the switch
    // on the launch line: a release build on a scratch library without it
    // opens the real keychain (the mac-dev.sh RELEASE=1 hole). Scoped to
    // files whose binary variable names the app (xtask.sh's `$bin` is
    // xtask itself: it does not start the app).
    for file in LAUNCH_ALLOW {
        if !file.ends_with(".sh") {
            continue;
        }
        let source = util::read(file)?;
        if !starts_app_binary(&source) {
            continue;
        }
        for line in source.lines().filter(|l| shell_starts_app(l)) {
            if !line.contains("DELU_IN_MEMORY_SECRETS=1") {
                report.bad(format!(
                    "{file}: a shell launch without DELU_IN_MEMORY_SECRETS=1 on the line \
                     ({line}); a release build there opens the real keychain"
                ));
            }
        }
    }
    report.finish("debug and scripted runs never open the system keychain")
}

/// One launch line: a process-start verb and the app binary/bundle named as
/// what starts, in any spelling (a binary variable, a path variable, a
/// bundle path, a shell `"$exe"`/`"$bin"` at command position). Driving
/// `run.py` or a probe script as the child (the verb aims at `python3`/a
/// script) does not count: those launch through the shared helper
/// themselves. Mentions (existence tests, `rm`, `ps`/`pgrep` observers)
/// are not launches.
fn launch_line(line: &str) -> bool {
    const VERBS: &[&str] = &[
        "Popen(",
        "subprocess.run(",
        "subprocess.call(",
        "os.system(",
        "hyperfine",
    ];
    const NAMES: &[&str] = &["delu-pad", ".app", "binary", "argv", "exe", "$exe", "$bin"];
    if line.contains("pgrep") {
        return false;
    }
    // The child is a Python interpreter running a script (run.py, a probe,
    // a test of a script): those launch through the shared helper themselves.
    if line.contains("sys.executable") && !line.contains("delu-pad") && !line.contains(".app") {
        return false;
    }
    (VERBS.iter().any(|v| line.contains(v)) || shell_starts_app(line))
        && NAMES.iter().any(|n| line.contains(n))
}

/// Whether a shell line starts the app binary at command position, after any
/// leading `env`/assignment/`exec` prefixes: `"$bin"`, `env LU_HOME=.. "$exe"`,
/// `exec env .. "$bin"`. Mentions (`rm -f "$exe"`, `[ -x "$bin" ]`, a quoted
/// argument in the middle of another command) are not starts.
fn shell_starts_app(line: &str) -> bool {
    let mut rest = line.trim_start();
    loop {
        if let Some(r) = rest.strip_prefix("env ") {
            rest = r.trim_start();
            continue;
        }
        if let Some(r) = rest.strip_prefix("exec ") {
            rest = r.trim_start();
            continue;
        }
        // One VAR=value prefix (value bare or quoted): consume it and repeat.
        let Some(eq) = rest.find('=') else {
            break;
        };
        let name = &rest[..eq];
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        {
            break;
        }
        let after = rest[eq + 1..].trim_start();
        rest = if let Some(q) = after.strip_prefix('"') {
            match q.find('"') {
                Some(end) => q[end + 1..].trim_start(),
                None => return false,
            }
        } else {
            match after.find(char::is_whitespace) {
                Some(end) => after[end..].trim_start(),
                None => "",
            }
        };
    }
    rest.starts_with("\"$exe\"") || rest.starts_with("\"$bin\"")
}

/// Whether a shell file's binary variable names the app (so its shell
/// launches are app launches, unlike xtask.sh's xtask).
fn starts_app_binary(source: &str) -> bool {
    source.lines().any(|l| {
        let t = l
            .trim_start()
            .strip_prefix("local ")
            .unwrap_or(l.trim_start());
        let names_app = t.contains("delu-pad") || t.contains(".app");
        names_app && (t.starts_with("bin=") || t.starts_with("exe=") || t.starts_with("bin ="))
    })
}

/// Whether a file launches through the shared helper (an import or a call),
/// not merely mentions its name.
fn uses_shared_launcher(source: &str) -> bool {
    source.contains("from app_launch import")
        || source.contains("app_launch.app_env")
        || source.contains("app_launch.resolve_binary")
}

#[cfg(test)]
mod tests {
    use super::{before, gated, launch_line, shell_starts_app, uses_shared_launcher};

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
        assert!(launch_line("subprocess.run(binary, env=env)"));
        assert!(launch_line("Popen(argv, env=env)"));
        assert!(launch_line(
            "p = subprocess.Popen([str(binary), '-ApplePersistenceIgnoreState'])"
        ));
        assert!(launch_line(
            "env DELU_HOME=\"$DELU_HOME\" \"$exe\" >log 2>&1 &"
        ));
        assert!(launch_line("\"$bin\" --components >log 2>&1 &"));
        assert!(!launch_line(
            "subprocess.run([\"pgrep\", \"-fl\", \"delu-pad\"])"
        ));
        assert!(!launch_line("[ -x \"$bin\" ] || exit 127"));
        assert!(!launch_line("rm -f \"$exe\""));
        assert!(!launch_line("subprocess.run([sys.executable, run_py])"));
        assert!(!launch_line("client_for(&config)"));
        assert!(!launch_line(
            "cargo build --release -p delu-pad --bin delu-pad"
        ));
    }

    #[test]
    fn shell_starts_are_recognised_at_command_position() {
        assert!(shell_starts_app(
            "DELU_HOME=\"$dev_library_home\" \"$bin\" >>\"$log\" 2>&1 &"
        ));
        assert!(shell_starts_app(
            "exec env DELU_HOME=\"$dev_library_home\" \"$bin\""
        ));
        assert!(shell_starts_app(
            "env DELU_HOME=\"$DELU_HOME\" DELU_IN_MEMORY_SECRETS=1 \"$exe\" >log 2>&1 &"
        ));
        assert!(shell_starts_app("\"$bin\" --components >log 2>&1 &"));
        assert!(!shell_starts_app("rm -f \"$exe\""));
        assert!(!shell_starts_app("[ -x \"$bin\" ] || exit 127"));
        assert!(!shell_starts_app("grep -qF -- \"$bin\" /dev/null"));
        assert!(!shell_starts_app("open \"$bundle\""));
    }

    #[test]
    fn mentioning_the_launcher_is_not_using_it() {
        assert!(!uses_shared_launcher("# see app_launch.py for the rules"));
        assert!(uses_shared_launcher("from app_launch import app_env"));
        assert!(uses_shared_launcher("x = app_launch.resolve_binary(p)"));
    }

    #[test]
    fn before_needs_both_in_order() {
        assert!(before("gate\nopen", "gate", "open"));
        assert!(!before("open\ngate", "gate", "open"));
        assert!(!before("gate only", "gate", "open"));
    }
}
