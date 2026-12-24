//! Delu in the app: margin notes drawn beside the editor.
//!
//! GPUI-free parts (`bridge`, `vault`, `clock`, `anchor`, `layout`) are unit-tested on their own.

pub(crate) mod anchor;
pub(crate) mod decide;
mod glue;
pub(crate) mod margin;
pub(crate) mod own;
pub(crate) mod state;
mod touch_card;
pub(crate) use glue::{CheckKind, Writing};
pub(crate) use state::DeluReader;

/// The notes with a Check me left for a resume, sorted (tests only).
#[cfg(test)]
pub(crate) fn interrupted_paths_for_test() -> Vec<String> {
    glue::interrupted_paths()
}

gpui::actions!(
    delu,
    [
        /// ⌘↵ / Ctrl+Enter: Delu reads the note now.
        CheckMe,
        /// Cmd/Ctrl+Shift+Y: highlight the selection in pear yellow, or take the highlight off.
        Highlight,
        /// Cmd/Ctrl+Shift+K: add your own margin note to the selection (or to the highlight under the caret).
        MarginNote,
        /// Alt+]: select the next AI note and scroll it into view.
        NextNote,
        /// Alt+[: select the previous AI note and scroll it into view.
        PrevNote
    ]
);

/// Key bindings of the reader (the editor's own context binds the same key, see editor/keymap.rs).
pub(crate) fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        // only with a note open: the Graph's Tensions page must not run it (see the key context in app.rs)
        gpui::KeyBinding::new("cmd-enter", CheckMe, Some("DocView")),
        gpui::KeyBinding::new("alt-]", NextNote, None),
        gpui::KeyBinding::new("alt-[", PrevNote, None),
    ]);
}
pub(crate) mod bridge;
#[cfg(not(target_family = "wasm"))]
pub(crate) mod chatgpt;
pub(crate) mod clock;
#[cfg(all(target_family = "wasm", feature = "debug-api"))]
pub(crate) mod debug;
pub(crate) mod env;
pub(crate) mod kinds;
pub(crate) mod layout;
// reason: wired in when the settings UI lands; the bridge is built and checked now
pub(crate) mod marks;
pub(crate) mod provider;
pub(crate) mod runtime;
pub(crate) mod vault;
