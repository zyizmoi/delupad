//! The second reader in the app: margin notes drawn beside the editor.
//!
//! GPUI-free parts (`bridge`, `vault`, `clock`, `anchor`, `layout`) are unit-tested on their own.

#![allow(dead_code)]

pub(crate) mod anchor;
mod glue;
pub(crate) mod margin;
pub(crate) mod state;
pub(crate) use state::DeluReader;

gpui::actions!(delu, [
    /// ⌘↵ / Ctrl+Enter: the second reader reads the note now.
    CheckMe,
    /// Alt+]: select the next AI note and scroll it into view.
    NextNote,
    /// Alt+[: select the previous AI note and scroll it into view.
    PrevNote,
    /// Cmd/Ctrl+Shift+Y: fill the selection in pear (the writer's own highlight).
    HighlightSelection,
    /// Cmd/Ctrl+Shift+K: highlight the selection and write a note on it.
    NoteSelection
]);

/// Key bindings of the reader (the editor's own context binds the same key, see editor/keymap.rs).
pub(crate) fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-enter", CheckMe, None),
        gpui::KeyBinding::new("alt-]", NextNote, None),
        gpui::KeyBinding::new("alt-[", PrevNote, None),
        gpui::KeyBinding::new("cmd-shift-y", HighlightSelection, None),
        gpui::KeyBinding::new("cmd-shift-k", NoteSelection, None),
    ]);
}
pub(crate) mod bridge;
mod user;
#[cfg(target_family = "wasm")]
pub(crate) mod debug;
pub(crate) mod clock;
pub(crate) mod kinds;
pub(crate) mod layout;
pub(crate) mod marks;
pub(crate) mod vault;
