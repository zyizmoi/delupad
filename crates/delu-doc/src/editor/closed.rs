//! Undo for notes a window has left (VS Code keeps the undo of closed files the same way:
//! `modelService.ts`, up to a total size, given back only when the text still matches). In memory
//! only: nothing here is written to disk.

use super::core::History;
use crate::sync_removed::hash_bytes;
use std::collections::VecDeque;

/// How many notes left keep their undo.
pub const CLOSED_NOTES: usize = 5;
/// The memory their steps share.
pub const CLOSED_BYTES: usize = 8 << 20;

struct Closed {
    id: String,
    /// The library (top-level folder) it was in.
    library: String,
    title: String,
    /// The hash of its file.
    file: String,
    history: History,
}

/// The undo histories of the notes left last, at most [`CLOSED_NOTES`] of them and
/// [`CLOSED_BYTES`] in all, the one left longest ago going first.
///
/// ```
/// use delu_doc::editor::closed::ClosedHistories;
/// use delu_doc::editor::core::{Core, Pos};
/// use delu_doc::model::Document;
///
/// let mut note = Core::new(Document::default());
/// note.insert_text("cut me");
/// let mut kept = ClosedHistories::default();
/// kept.keep("note", "library", "Title", "the file", note.take_history());
///
/// let again = kept.take("note", "library", "Title", "the file", |_| None);
/// assert!(again.is_some());
/// ```
#[derive(Default)]
pub struct ClosedHistories {
    /// The one left longest ago first.
    notes: VecDeque<Closed>,
}

impl ClosedHistories {
    /// Keeps `history` for the note `id`, left with `title` and the text `file` on disk. A history
    /// over [`CLOSED_BYTES`] on its own loses its oldest steps.
    pub fn keep(&mut self, id: &str, library: &str, title: &str, file: &str, mut history: History) {
        self.notes.retain(|n| n.id != id);
        history.trim(CLOSED_BYTES);
        if history.is_empty() {
            return;
        }
        self.notes.push_back(Closed {
            id: id.to_owned(),
            library: library.to_owned(),
            title: title.to_owned(),
            file: hash_bytes(file.as_bytes()),
            history,
        });
        while self.notes.len() > CLOSED_NOTES || self.bytes() > CLOSED_BYTES {
            self.notes.pop_front();
        }
    }

    /// Takes out what was kept for `id`, now in `library`, titled `title`, with the text `file`.
    ///
    /// `None`, and nothing kept, unless the file is what it was when the note was left. A rename
    /// writes the title into some files: `titled` gives the file as it would be under the old
    /// one. Moved to another library, a history naming files of the old one is dropped too.
    pub fn take(
        &mut self,
        id: &str,
        library: &str,
        title: &str,
        file: &str,
        titled: impl FnOnce(&str) -> Option<String>,
    ) -> Option<History> {
        let at = self.notes.iter().position(|n| n.id == id)?;
        let Closed {
            library: left_library,
            title: left_title,
            file: left_file,
            mut history,
            ..
        } = self.notes.remove(at)?;
        let renamed = left_title != title;
        let unchanged = hash_bytes(file.as_bytes()) == left_file
            || (renamed
                && titled(&left_title).is_some_and(|t| hash_bytes(t.as_bytes()) == left_file));
        if !unchanged || (left_library != library && !history.asset_refs().is_empty()) {
            return None;
        }
        if renamed {
            history.receive_file_title(title);
        }
        Some(history)
    }

    /// Drops what is kept for the notes `keep` says no to (deleted, or their library closed).
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.notes.retain(|n| keep(&n.id));
    }

    /// Rough heap size of every step kept.
    pub fn bytes(&self) -> usize {
        self.notes.iter().map(|n| n.history.bytes()).sum()
    }

    /// Every file source an Undo of a kept note can still bring back.
    pub fn asset_refs(&self) -> Vec<String> {
        self.notes
            .iter()
            .flat_map(|n| n.history.asset_refs())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::core::{Core, EditKind};
    use crate::markdown::parse_file;
    use crate::model::{Block, BlockKind, Document, RichText};
    use proptest::prelude::*;

    fn note(text: &str) -> Core {
        Core::new(Document {
            blocks: vec![Block::new(BlockKind::Text, RichText::plain(text))],
            ..Default::default()
        })
    }

    fn words(core: &Core) -> Vec<String> {
        core.doc
            .blocks
            .iter()
            .map(|b| b.text.text.clone())
            .collect()
    }

    /// A note of `blocks` paragraphs with `steps` steps of undo behind it.
    fn edited(blocks: usize, steps: usize) -> Core {
        let text = "Cities copy the same parking quota from each other. ".repeat(4);
        let doc = parse_file(&vec![text; blocks].join("\n\n"), "Long", None);
        let mut core = Core::new(doc);
        for _ in 0..steps {
            core.checkpoint(EditKind::Other);
            core.doc.title.text.push('.');
        }
        core
    }

    fn keep(kept: &mut ClosedHistories, id: &str, mut core: Core) {
        kept.keep(id, "lib", "Title", "file", core.take_history());
    }

    fn take(kept: &mut ClosedHistories, id: &str) -> Option<History> {
        kept.take(id, "lib", "Title", "file", |_| None)
    }

    #[test]
    fn a_cut_note_left_and_opened_again_can_be_undone() {
        let mut core = note("cut me");
        core.checkpoint(EditKind::Other);
        core.doc.blocks[0].text = RichText::plain("");
        let mut kept = ClosedHistories::default();
        kept.keep("a", "lib", "Title", "", core.take_history());
        assert!(!core.can_undo(), "the history moved");

        // Loaded again: the file's text, every block with a new id.
        let mut again = note("");
        again.give_history(kept.take("a", "lib", "Title", "", |_| None).expect("kept"));
        assert!(again.undo());
        assert_eq!(words(&again), ["cut me"]);
        assert!(again.redo());
        assert_eq!(words(&again), [""]);
        assert!(
            kept.take("a", "lib", "Title", "", |_| None).is_none(),
            "taken"
        );
    }

    #[test]
    fn a_file_that_changed_meanwhile_drops_the_history() {
        let mut kept = ClosedHistories::default();
        keep(&mut kept, "a", edited(1, 1));
        assert!(
            kept.take("a", "lib", "Title", "file, synced", |_| None)
                .is_none()
        );
        assert_eq!(kept.bytes(), 0, "and it is gone");
    }

    #[test]
    fn a_rename_keeps_the_history_and_no_step_brings_the_old_name_back() {
        let mut core = note("body");
        core.doc.title = RichText::plain("Old");
        core.checkpoint(EditKind::Other);
        core.doc.blocks[0].text = RichText::plain("body, more");
        let mut kept = ClosedHistories::default();
        // A file that says its title: renamed, it differs by the title only.
        kept.keep("a", "lib", "Old", "Old: body, more", core.take_history());
        let history = kept
            .take("a", "lib", "New", "New: body, more", |left| {
                Some(format!("{left}: body, more"))
            })
            .expect("a rename keeps it");
        let mut again = note("body, more");
        again.doc.title = RichText::plain("New");
        again.give_history(history);
        assert!(again.undo());
        assert_eq!(again.doc.title.text, "New");
        assert_eq!(words(&again), ["body"]);
    }

    #[test]
    fn a_rename_that_also_changed_the_text_drops_the_history() {
        let mut kept = ClosedHistories::default();
        keep(&mut kept, "a", edited(1, 1));
        let gone = kept.take("a", "lib", "New", "New: other", |left| {
            Some(format!("{left}: other"))
        });
        assert!(gone.is_none());
    }

    #[test]
    fn another_library_keeps_a_history_of_words_and_drops_one_of_pictures() {
        let mut kept = ClosedHistories::default();
        keep(&mut kept, "words", edited(1, 1));
        let mut pictured = Core::new(Document {
            blocks: vec![Block::new(
                BlockKind::Image {
                    src_kind: "path".into(),
                    src: "/lib/.assets/a.png".into(),
                    width: None,
                    height: None,
                    caption: None,
                    crop: None,
                },
                RichText::default(),
            )],
            ..Default::default()
        });
        pictured.checkpoint(EditKind::Other);
        pictured.doc.blocks.clear();
        keep(&mut kept, "picture", pictured);
        assert_eq!(kept.asset_refs(), ["/lib/.assets/a.png"], "one Undo away");
        assert!(
            kept.take("words", "other", "Title", "file", |_| None)
                .is_some()
        );
        assert!(
            kept.take("picture", "other", "Title", "file", |_| None)
                .is_none()
        );
    }

    #[test]
    fn five_notes_keep_their_undo_and_the_one_left_longest_ago_goes_first() {
        let mut kept = ClosedHistories::default();
        for id in ["a", "b", "c", "d", "e", "f"] {
            keep(&mut kept, id, edited(1, 1));
        }
        assert!(take(&mut kept, "a").is_none());
        for id in ["b", "c", "d", "e", "f"] {
            assert!(take(&mut kept, id).is_some(), "{id}");
        }
    }

    #[test]
    fn long_notes_share_eight_megabytes() {
        let mut kept = ClosedHistories::default();
        // About 3 MB of steps each.
        for id in ["a", "b", "c", "d"] {
            let mut core = edited(400, 20);
            let one = core.take_history();
            assert!(one.bytes() > 2 << 20, "{}", one.bytes());
            kept.keep(id, "lib", "Title", "file", one);
            assert!(kept.bytes() <= CLOSED_BYTES, "{}", kept.bytes());
        }
        assert!(take(&mut kept, "a").is_none(), "the oldest went first");
        assert!(take(&mut kept, "d").is_some(), "the last one stays");
    }

    #[test]
    fn a_history_over_eight_megabytes_alone_keeps_its_newest_steps() {
        let mut core = edited(400, 100);
        let history = core.take_history();
        assert!(history.bytes() > CLOSED_BYTES);
        let mut kept = ClosedHistories::default();
        kept.keep("a", "lib", "Title", "file", history);
        assert!(kept.bytes() <= CLOSED_BYTES);
        assert!(kept.bytes() > CLOSED_BYTES / 2, "{}", kept.bytes());
        core.give_history(take(&mut kept, "a").expect("kept"));
        assert!(core.undo());
        assert_eq!(
            core.doc.title.text,
            format!("Long{}", ".".repeat(99)),
            "the last step"
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        #[test]
        fn what_is_kept_never_passes_either_limit(
            leaves in prop::collection::vec((0_u8..8, 1_usize..60, 0_usize..40), 1..24),
        ) {
            let mut kept = ClosedHistories::default();
            for (id, blocks, steps) in leaves {
                keep(&mut kept, &id.to_string(), edited(blocks * 8, steps));
                prop_assert!(kept.bytes() <= CLOSED_BYTES);
                prop_assert!(kept.notes.len() <= CLOSED_NOTES);
            }
        }
    }
}
