//! The one "Not syncing" row (docs/spec/sync-settings.md, slice 8): for every reason sync is not
//! going on, what it says and what there is to press, as the mock-up's table has them
//! (design/mockup-sync-settings.html). Settings and the sign beside a note say these words. A
//! sheet says [`DeluFailure::sentence`] instead: there the person is in the middle of doing
//! something.

use delu_sync::client::RemovedDevice;

use super::dsync::{DeluFailure, UNREADABLE};
use super::prefs;

/// What this system calls the place it keeps keys in.
pub(super) const KEY_STORE: &str = if cfg!(target_os = "macos") {
    "keychain"
} else if cfg!(target_os = "android") {
    "key store"
} else {
    "keyring"
};

/// What there is to press on the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    TryNow,
    TryAgain,
    Join,
    UseKey,
    /// The recovery key sheet, with sync left on.
    OpenKey,
    /// Cancel a delete another device asked for.
    KeepCopy,
    TurnOff,
    Merge,
    NewCopy,
    /// A new copy that deletes the old one with the recovery key.
    NewCopyByKey,
    Restore,
    DeleteEverywhere,
}

impl Step {
    /// The button's words.
    pub(super) fn words(self) -> &'static str {
        match self {
            Self::TryNow => "Try now",
            Self::TryAgain => "Try again",
            Self::Join => "Join\u{2026}",
            Self::UseKey | Self::OpenKey => "Restore\u{2026}",
            Self::KeepCopy => "Keep the copy",
            Self::TurnOff => "Turn off",
            Self::Merge => "Merge and sync",
            Self::NewCopy | Self::NewCopyByKey => "Make a new copy\u{2026}",
            Self::Restore => "Restore them",
            Self::DeleteEverywhere => "Delete them everywhere",
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::TryNow => "delu-sync-now",
            Self::TryAgain => "delu-try-again",
            Self::Join => "delu-add-again",
            Self::UseKey => "delu-lost-recover",
            Self::OpenKey => "delu-open-key",
            Self::KeepCopy => "delu-stop-cancel",
            Self::TurnOff => "delu-stop-off",
            Self::Merge => "delu-merge",
            Self::NewCopy => "delu-start-over",
            Self::NewCopyByKey => "delu-key-start-over",
            Self::Restore => "delu-mass-restore",
            Self::DeleteEverywhere => "delu-mass-intended",
        }
    }
}

/// What helps with `why`, in the order the buttons stand.
pub(super) fn steps(why: &DeluFailure) -> &'static [Step] {
    use DeluFailure as F;
    match why {
        // Where the recovery key was saved on the device that did this, only a new copy
        // shuts it out.
        F::Revoked => &[Step::Join, Step::UseKey, Step::NewCopyByKey, Step::TurnOff],
        F::KeyOwed { .. } => &[Step::TryAgain, Step::NewCopy],
        F::RecoveredElsewhere => &[Step::OpenKey],
        F::UnknownDevice | F::LeftOut | F::NewSigner => &[Step::Join],
        F::VaultGone => &[Step::Join, Step::TurnOff],
        F::VaultDeleting { by_key: true, .. } => &[Step::OpenKey, Step::Join, Step::TurnOff],
        F::VaultDeleting { by_key: false, .. } => &[Step::KeepCopy, Step::Join, Step::TurnOff],
        F::ServerWentBack => &[Step::Merge],
        F::UncheckedKey | F::NothingReadable | F::RootRefused => &[Step::TryNow, Step::NewCopy],
        // A new copy is how old versions are cleared.
        F::ServerFull => &[Step::NewCopy, Step::TryNow],
        F::MassDeletePaused(_) => &[Step::Restore, Step::DeleteEverywhere],
        // The other ways back have rows of their own under "Get back in".
        F::KeyLost => &[Step::TryAgain],
        F::KeyLocked => &[Step::TryNow],
        F::UpdateNeeded => &[],
        F::Gated
        | F::WrongRecoveryKey
        | F::WrongCode
        | F::Expired
        | F::ClockSkew
        | F::Unreachable
        | F::AlreadyActive
        | F::RateLimited { .. }
        | F::DamagedState
        | F::DailyLimit
        | F::ServerLimit
        | F::OldServer
        | F::KeyDelete
        | F::Other(_) => &[Step::TryNow],
    }
}

/// The row's words for `why`, naming `host`. `synced` is how long ago the last sync was, and
/// `back` the removed devices a restored server let in again.
fn words(why: &DeluFailure, host: &str, synced: Option<&str>, back: &[&str]) -> String {
    use DeluFailure as F;
    match why {
        F::Unreachable => {
            let synced = synced.map_or_else(String::new, |when| format!(" Last synced {when}."));
            format!(
                "Can\u{2019}t reach {host}.{synced} Your changes are kept here and go out when it answers."
            )
        }
        F::ServerFull => {
            // Only Cloudflare's own account is known not to charge for it.
            let free = if prefs::get().made().is_none() {
                ""
            } else {
                "You won\u{2019}t be charged. "
            };
            format!(
                "Your server is full. {free}Changes are saved on this device. Start a new copy to clear old versions and free up space."
            )
        }
        F::DailyLimit => format!(
            "You\u{2019}ve reached Cloudflare\u{2019}s free daily limit. You won\u{2019}t be charged. Changes are saved on this device and will sync after {}.",
            super::model::utc_midnight_at(crate::time::local_offset())
        ),
        F::ClockSkew => {
            "This device\u{2019}s clock looks wrong. Set the date and time, then try again."
                .to_owned()
        }
        F::UpdateNeeded => {
            "Another device has a newer Delupad. Update this one to go on syncing.".to_owned()
        }
        F::Revoked => "Another device removed this one. Your notes here are unchanged.".to_owned(),
        F::UnknownDevice | F::LeftOut => {
            "The server does not know this device any more. Your notes here are unchanged."
                .to_owned()
        }
        F::NewSigner => "A device this one doesn\u{2019}t know changed the key. If you added a device after restoring the server, join again from that device. If you didn\u{2019}t, don\u{2019}t: someone else may be using your server.".to_owned(),
        F::ServerWentBack => {
            let older = "The server is older than what this device last saw, as after a restored backup. Nothing is deleted: notes changed in two places keep both versions, and deleted notes may come back. If you did not restore it, check the server first.";
            match super::model::removed_back_sentence(back) {
                Some(removed) => format!("{older} {removed}"),
                None => older.to_owned(),
            }
        }
        F::UncheckedKey | F::NothingReadable | F::RootRefused => "Your server sent something none of your devices made, or that can\u{2019}t be read. Your notes here are unchanged. Check the address, or ask whoever runs the server.".to_owned(),
        F::MassDeletePaused(1) => {
            "1 synced file is gone from this folder. Nothing was deleted anywhere else.".to_owned()
        }
        F::MassDeletePaused(gone) => format!(
            "{gone} synced files are gone from this folder. Nothing was deleted anywhere else."
        ),
        F::VaultGone => "The synced copy was deleted. Your notes here are unchanged. If you made a new one on another device, join it.".to_owned(),
        F::VaultDeleting {
            purge_after_ms,
            by_key,
        } => {
            // A reason saved by an earlier build has no date.
            let when = if *purge_after_ms > 0 {
                let day = super::model::day_of(*purge_after_ms, crate::time::local_offset());
                format!(", gone on {day}")
            } else {
                String::new()
            };
            let who = super::model::who_can_cancel(*by_key);
            format!("The synced copy is being deleted{when}. {who} Your notes here are unchanged.")
        }
        F::KeyLost => {
            "This device no longer has its key to the synced copy. Your notes here are unchanged."
                .to_owned()
        }
        F::KeyLocked if super::after_update::owed() => super::after_update::ROW.to_owned(),
        F::KeyLocked => format!(
            "Your {KEY_STORE} did not open, so sync is waiting. Your changes are saved here and go out after Try now."
        ),
        // A wait passes by itself, so this is said only once it has outlasted a retry.
        F::RateLimited { .. } => {
            "Your server is busy. Your changes are kept here. Trying again within a minute."
                .to_owned()
        }
        F::DamagedState => "What this device remembers about sync is damaged. Turn sync off and on again. Your notes here are unchanged.".to_owned(),
        F::Other(text) if text == UNREADABLE => text.clone(),
        // The text is for the log, not for a person.
        F::Other(_) => {
            "Something went wrong while syncing, and your notes here are unchanged.".to_owned()
        }
        // About the server's host or its version, or a Recover: said the same everywhere.
        F::ServerLimit
        | F::OldServer
        | F::KeyOwed { .. }
        | F::RecoveredElsewhere
        | F::KeyDelete => why.sentence(host),
        // These come from a sheet, not from a round.
        F::Gated | F::WrongRecoveryKey | F::WrongCode | F::Expired | F::AlreadyActive => {
            why.sentence(host)
        }
    }
}

/// Why a device whose keys last only until it quits has none after a restart.
const KEY_UNTIL_QUIT: &str = "This device had no keyring, so its sync key was kept only until you quit. Your notes here are unchanged.";

/// [`words`] for this device as it stands. `until_quit`: keys here are kept only until quit.
pub(super) fn said(why: &DeluFailure, back: &[RemovedDevice], until_quit: bool) -> String {
    if until_quit && *why == DeluFailure::KeyLost {
        return KEY_UNTIL_QUIT.to_owned();
    }
    let p = prefs::get();
    let synced = (p.delu_last_sync_secs > 0)
        .then(|| super::model::ago_secs(super::ui::now_secs_pub(), p.delu_last_sync_secs));
    let back: Vec<&str> = back.iter().map(|d| d.name.as_str()).collect();
    words(why, &p.delu_host(), synced.as_deref(), &back)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "sync.example.com";

    /// Slice 8: every reason has a sentence and a next step from the mock-up's table. A new
    /// reason does not compile until [`words`] and [`steps`] know it; this says what each is.
    #[test]
    fn every_reason_has_a_sentence_and_the_tables_next_step() {
        use DeluFailure as F;
        use Step::*;
        let table: [(F, &str, &[Step]); 33] = [
            (F::KeyLocked, "Your ", &[TryNow]),
            (
                F::DailyLimit,
                "You\u{2019}ve reached Cloudflare\u{2019}s free daily limit.",
                &[TryNow],
            ),
            (F::ServerLimit, "Your sync server ran over", &[TryNow]),
            (F::OldServer, "Your sync server is older", &[TryNow]),
            (
                F::Unreachable,
                "Can\u{2019}t reach sync.example.com. Last synced yesterday.",
                &[TryNow],
            ),
            (F::ServerFull, "Your server is full.", &[NewCopy, TryNow]),
            (
                F::ClockSkew,
                "This device\u{2019}s clock looks wrong.",
                &[TryNow],
            ),
            (F::UpdateNeeded, "Another device has a newer Delupad.", &[]),
            (
                F::Revoked,
                "Another device removed this one.",
                &[Join, UseKey, NewCopyByKey, TurnOff],
            ),
            (
                F::KeyOwed { full: false },
                "Your other devices are signed out",
                &[TryAgain, NewCopy],
            ),
            (
                F::KeyOwed { full: true },
                "Your sync server is full. Your other devices are signed out",
                &[TryAgain, NewCopy],
            ),
            (
                F::RecoveredElsewhere,
                "Your recovery key was used on another device.",
                &[OpenKey],
            ),
            (
                F::KeyDelete,
                "Only the recovery key can cancel this.",
                &[TryNow],
            ),
            (
                F::UnknownDevice,
                "The server does not know this device any more.",
                &[Join],
            ),
            (
                F::LeftOut,
                "The server does not know this device any more.",
                &[Join],
            ),
            (
                F::NewSigner,
                "A device this one doesn\u{2019}t know changed the key.",
                &[Join],
            ),
            (
                F::ServerWentBack,
                "The server is older than what this device last saw",
                &[Merge],
            ),
            (
                F::UncheckedKey,
                "Your server sent something none of your devices made",
                &[TryNow, NewCopy],
            ),
            (
                F::RootRefused,
                "Your server sent something none of your devices made",
                &[TryNow, NewCopy],
            ),
            (
                F::NothingReadable,
                "Your server sent something none of your devices made",
                &[TryNow, NewCopy],
            ),
            (
                F::MassDeletePaused(214),
                "214 synced files are gone from this folder.",
                &[Restore, DeleteEverywhere],
            ),
            (
                F::VaultGone,
                "The synced copy was deleted.",
                &[Join, TurnOff],
            ),
            (
                F::VaultDeleting {
                    purge_after_ms: 0,
                    by_key: false,
                },
                "The synced copy is being deleted. Any added device can cancel this.",
                &[KeepCopy, Join, TurnOff],
            ),
            (
                F::VaultDeleting {
                    purge_after_ms: 0,
                    by_key: true,
                },
                "The synced copy is being deleted. Only the recovery key can cancel this.",
                &[OpenKey, Join, TurnOff],
            ),
            (
                F::KeyLost,
                "This device no longer has its key to the synced copy.",
                &[TryAgain],
            ),
            (
                F::RateLimited {
                    retry_after_secs: Some(30),
                },
                "Your server is busy.",
                &[TryNow],
            ),
            (
                F::DamagedState,
                "What this device remembers about sync is damaged.",
                &[TryNow],
            ),
            (
                F::Other("error 42: <internal>".into()),
                "Something went wrong while syncing",
                &[TryNow],
            ),
            (
                F::Gated,
                "sync.example.com asks for a setup password.",
                &[TryNow],
            ),
            (
                F::WrongRecoveryKey,
                "That key does not open this library.",
                &[TryNow],
            ),
            (F::WrongCode, "Those digits don\u{2019}t match.", &[TryNow]),
            (F::Expired, "That invite has run out.", &[TryNow]),
            (
                F::AlreadyActive,
                "The synced copy is already in use on the server.",
                &[TryNow],
            ),
        ];
        for (why, starts, next) in table {
            let said = words(&why, HOST, Some("yesterday"), &[]);
            assert!(said.starts_with(starts), "{why:?}: {said}");
            assert!(said.ends_with('.'), "{why:?}: {said}");
            assert_eq!(steps(&why), next, "{why:?}");
        }
        assert!(!words(&F::Other("error 42".into()), HOST, None, &[]).contains("42"));
        let unreadable = words(&F::Other(UNREADABLE.to_owned()), HOST, None, &[]);
        assert_eq!(unreadable, UNREADABLE);
        assert!(!words(&F::Unreachable, HOST, None, &[]).contains("Last synced"));
        let back = words(&F::ServerWentBack, HOST, None, &["Pixel"]);
        assert!(back.contains("Pixel was removed"), "{back}");
    }

    /// Words that stand on no screen (docs/spec/sync-settings.md, Words).
    const NOT_ON_A_SCREEN: [&str; 15] = [
        "vault",
        "vaults",
        "enrol",
        "enroll",
        "enrolled",
        "fingerprint",
        "fingerprints",
        "purge",
        "purged",
        "purges",
        "pairing id",
        "creation secret",
        "recovery slot",
        "public key",
        "public keys",
    ];

    /// The string literal `rest` starts with, and what follows it. An escape reads as a space.
    fn literal(rest: &str) -> (String, &str) {
        if let Some(raw) = rest.strip_prefix('r') {
            let body = raw.trim_start_matches('#');
            let end = format!("\"{}", "#".repeat(raw.len() - body.len()));
            let body = body.strip_prefix('"').unwrap_or(body);
            let (text, after) = body.split_once(&end).unwrap_or((body, ""));
            return (text.to_owned(), after);
        }
        let mut text = String::new();
        let mut chars = rest.strip_prefix('"').unwrap_or(rest).chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => {
                    text.push(' ');
                    if chars.next() == Some('u') {
                        chars.by_ref().find(|c| *c == '}');
                    }
                }
                _ => text.push(c),
            }
        }
        (text, chars.as_str())
    }

    /// The string literals of `source` that could reach a screen: those in no comment, test
    /// module or line for the log.
    fn screen_literals(source: &str) -> Vec<String> {
        const FOR_A_DEVELOPER: [&str; 5] =
            ["logging::write", "log::", "expect(", "assert", "#[error"];
        let mut found = Vec::new();
        // The code since the last statement or block boundary: what a literal belongs to.
        let mut statement = String::new();
        let (mut depth, mut tests_at) = (0_usize, None);
        let mut rest = source;
        while let Some(c) = rest.chars().next() {
            let after = &rest[c.len_utf8()..];
            if let Some(comment) = rest.strip_prefix("//") {
                rest = comment.find('\n').map_or("", |at| &comment[at..]);
                continue;
            }
            if let Some(comment) = rest.strip_prefix("/*") {
                rest = comment.split_once("*/").map_or("", |(_, after)| after);
                continue;
            }
            let raw = c == 'r'
                && after.trim_start_matches('#').starts_with('"')
                && !statement.ends_with(|c: char| c.is_alphanumeric() || c == '_');
            if c == '"' || raw {
                let (text, next) = literal(rest);
                if tests_at.is_none() && !FOR_A_DEVELOPER.iter().any(|at| statement.contains(at)) {
                    found.push(text);
                }
                rest = next;
                continue;
            }
            rest = after;
            match c {
                // A char, which may be a quote; anything else after a tick is a lifetime.
                '\'' => {
                    let mut chars = after.chars();
                    let first = chars.next();
                    if first == Some('\\') {
                        chars.next();
                        rest = chars.as_str().split_once('\'').map_or("", |(_, next)| next);
                    } else if chars.next() == Some('\'') {
                        rest = chars.as_str();
                    }
                }
                '{' => {
                    depth += 1;
                    if tests_at.is_none()
                        && statement.contains("#[cfg(test)]")
                        && statement.contains("mod ")
                    {
                        tests_at = Some(depth);
                    }
                    statement.clear();
                }
                '}' => {
                    if tests_at == Some(depth) {
                        tests_at = None;
                    }
                    depth = depth.saturating_sub(1);
                    statement.clear();
                }
                ';' => statement.clear(),
                _ => statement.push(c),
            }
        }
        found
    }

    /// The words of `text` that stand on no screen. One word alone is an id or a code.
    fn banned(text: &str) -> Vec<&'static str> {
        if !text.trim().contains(' ') {
            return Vec::new();
        }
        // A placeholder's name is not on the screen.
        let mut inside = false;
        let shown: String = text
            .chars()
            .map(|c| {
                inside = (inside || c == '{') && c != '}';
                if inside || !c.is_alphanumeric() {
                    ' '
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        let words = format!(
            " {} ",
            shown.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        NOT_ON_A_SCREEN
            .into_iter()
            .filter(|word| words.contains(&format!(" {word} ")))
            .collect()
    }

    /// Slice 8: no sync string says a word that stands on no screen.
    #[test]
    fn no_sync_string_says_a_word_that_stands_on_no_screen() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![src.join("settings.rs")];
        files.extend(
            std::fs::read_dir(src.join("delu_sync"))
                .expect("delu_sync")
                .map(|entry| entry.expect("entry").path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "rs")),
        );
        let mut said = Vec::new();
        for file in files {
            let source = std::fs::read_to_string(&file).expect("a source file");
            for text in screen_literals(&source) {
                for word in banned(&text) {
                    said.push(format!("{}: {word:?} in {text:?}", file.display()));
                }
            }
        }
        assert!(said.is_empty(), "{said:#?}");
    }

    /// The test above reads what it should, and only that.
    #[test]
    fn the_word_scan_reads_screen_strings_alone() {
        let source = r##"
            // "vault in a comment"
            fn page() { let q = '"'; row("Delete vault on server\u{2026}", r#"the "vault" row"#); }
            fn log() { crate::logging::write(&format!("vault {e} gone")); }
            #[cfg(test)]
            mod tests { const A: &str = "a test vault"; }
            fn after() { row("{fingerprint} added {}", "delu-vault", "Purge in 7 days"); }
        "##;
        let said: Vec<&str> = screen_literals(source)
            .iter()
            .flat_map(|text| banned(text))
            .collect();
        assert_eq!(said, ["vault", "vault", "purge"]);
    }

    /// A row's title and its button never say the same words.
    #[test]
    fn no_button_repeats_the_rows_title() {
        use Step::*;
        for step in [
            TryNow,
            TryAgain,
            Join,
            UseKey,
            OpenKey,
            KeepCopy,
            TurnOff,
            Merge,
            NewCopy,
            NewCopyByKey,
            Restore,
            DeleteEverywhere,
        ] {
            assert_ne!(step.words(), super::super::notice::NOT_SYNCING);
        }
    }
}
