//! What's new: after an update, a calm card at the foot of the sidebar lists what this version
//! changed, once. The notes are Delu's own release notes (docs/releases), compiled in (no network);
//! a new library (first launch) never sees it, and a version without notes shows nothing.
use std::sync::atomic::{AtomicBool, Ordering};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What each Delu version tells people who update to it: the "What's new" lines of that version's
/// `docs/releases/X.Y.Z.md`, copied here at release time (English only, no network). The test below
/// fails when a version's lines differ from its file. Delu Pad's notes from before the fork never show:
/// a version with no entry shows no card. 0.1.0 is the first Delu version, so nobody updates to it.
const NOTES: &[(&str, &[&str])] = &[];

static PENDING: AtomicBool = AtomicBool::new(false);
/// The library just moved to real folders: (documents, folders), until the card is closed.
static MIGRATED: std::sync::Mutex<Option<(usize, usize)>> = std::sync::Mutex::new(None);

/// The library was moved to real folders this launch: say so on the card.
pub fn migrated(r: &crate::store::MigrationReport) {
    *MIGRATED.lock().unwrap() = Some((r.docs, r.folders));
}

fn notes() -> Option<&'static [&'static str]> {
    notes_of(NOTES, VERSION)
}

fn notes_of<'a>(table: &'a [(&'a str, &'a [&'a str])], version: &str) -> Option<&'a [&'a str]> {
    table
        .iter()
        .find(|(v, _)| *v == version)
        .map(|(_, n)| *n)
        .filter(|n| !n.is_empty())
}

/// At launch, once preferences and themes are loaded: a library that existed
/// before this launch and was last opened by an older version gets the card.
/// Records this version either way, so it shows only once.
pub fn startup(existed: bool) {
    let mut p = crate::settings::prefs();
    if p.seen_version == VERSION {
        return;
    }
    let upgraded =
        existed && (p.seen_version.is_empty() || crate::update::newer(VERSION, &p.seen_version));
    PENDING.store(upgraded && notes().is_some(), Ordering::Relaxed);
    p.seen_version = VERSION.into();
    if let Err(e) = crate::settings::save(&p) {
        log::warn!("changelog: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The "What's new" bullets of a release notes file.
    fn whats_new(md: &str) -> Vec<String> {
        let mut inside = false;
        let mut out = Vec::new();
        for l in md.lines() {
            if let Some(h) = l.strip_prefix("## ") {
                inside = h.trim() == "What's new";
                continue;
            }
            if inside && let Some(b) = l.strip_prefix("- ") {
                out.push(b.trim().to_owned())
            }
        }
        out
    }

    #[test]
    fn calm_notes_are_gone_and_every_entry_matches_its_release_file() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/releases");
        for (version, lines) in NOTES {
            assert!(
                !["0.1.5", "0.1.14", "0.2.0"].contains(version),
                "{version} is a Delu Pad version"
            );
            let md = std::fs::read_to_string(dir.join(format!("{version}.md")))
                .unwrap_or_else(|e| panic!("docs/releases/{version}.md: {e}"));
            assert_eq!(
                whats_new(&md),
                *lines,
                "{version}: the card must say what docs/releases/{version}.md says"
            );
        }
    }

    #[test]
    fn a_version_without_notes_shows_no_card() {
        assert_eq!(notes_of(&[], "0.1.0"), None);
        assert_eq!(notes_of(&[("0.1.1", &[])], "0.1.1"), None);
        assert_eq!(
            notes_of(&[("0.1.1", &["Margin notes fade in."])], "0.1.1"),
            Some(&["Margin notes fade in."][..])
        );
        assert_eq!(notes_of(&[("0.1.1", &["x"])], "0.1.2"), None);
        // Nothing is compiled in for the running version until a release adds it.
        assert!(NOTES.iter().all(|(v, _)| *v != "0.2.0"));
    }

    #[test]
    fn whats_new_reads_only_its_section() {
        let md = "# 0.1.1\n\n## What's new\n\n- One.\n- Two.\n\n## Fixed\n\n- Not this.\n";
        assert_eq!(whats_new(md), ["One.", "Two."]);
    }
}
