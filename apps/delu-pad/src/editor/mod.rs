pub(crate) mod a11y;
mod arrive;
pub(crate) mod bidi;
mod button;
mod caption;
pub(crate) mod catalogue;
mod clash;
pub(crate) use clash::clash_ring;
mod countdown;
mod ctxmenu;
pub use delu_doc::editor::core;
mod doc_icon;
mod drag;
mod drag_rows;
mod effects;
pub mod emoji;
mod emoji_picker;
// the fit check opens the picker (app/render_tests/fit/scenes.rs)
#[cfg(all(test, not(any(target_family = "wasm", target_os = "android"))))]
pub(crate) use emoji_picker::EmojiTarget;
mod file;
mod find;
mod gap;
mod grid;
pub mod image;
pub mod keymap;
pub(crate) mod link;
pub mod links;
pub mod math;
pub mod menus;
mod numbering;
pub(crate) mod overlays;
mod page;
mod paging;
mod reading;
pub mod reminder;
pub(crate) mod render;
mod scrollbar;
#[cfg(test)]
pub(crate) use render::Reveal;
pub(crate) use render::equation_numbers;
mod subpages;
pub mod table;
pub mod vim;
pub use delu_doc::editor::table_ops;
mod reflow_anim;
#[cfg(test)]
pub(crate) use reflow_anim::take_stream_reg_times;
#[cfg(test)]
pub(crate) use render::take_row_ink;
pub mod text;
mod text_drag;
pub(crate) use text_drag::MovedRun;
#[cfg(test)]
pub(crate) use text_drag::take_keyboard_dismissals;
#[cfg(test)]
pub(crate) use text_drag::take_row_lookups;
mod text_reflow;
pub(crate) mod touch;
pub(crate) mod version_morph;
pub mod view;
#[cfg(test)]
mod move_tests {
    use super::core::{Core, Pos};
    use delu_annot::{Anchor, Annotation, Author, Kind, State, reanchor_all};

    /// A move is one text edit, so the reader's quote anchors find the moved
    /// text again instead of detaching: a highlight travels with its words.
    #[test]
    fn a_moved_quote_keeps_its_annotation_anchor() {
        let doc = delu_doc::docxml::parse("<title>t</title><p>engine garden, meadow paper</p>")
            .expect("fixture");
        let mut core = Core::new(doc);
        let block = core.units()[1].id;
        let before = core.doc.plain_text();
        let anchor = Anchor::from_range(&before, 7, 14);
        assert_eq!(anchor.exact, "garden,");
        let annotation = Annotation::new("a1", "n1", Kind::Highlight, Author::User, anchor, 0);
        assert!(
            core.move_range(
                (Pos::new(block, 7), Pos::new(block, 14)),
                Pos::new(block, 27)
            )
            .is_some()
        );
        let after = core.doc.plain_text();
        assert_eq!(after, "engine meadow paper garden,");
        let found = reanchor_all(&[annotation], &before, &after);
        assert_eq!(found[0].anchor.exact, "garden,");
        assert_eq!(found[0].state, State::Open);
    }
}
