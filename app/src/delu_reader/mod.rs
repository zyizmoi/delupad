//! The second reader in the app: margin notes drawn beside the editor.
//!
//! GPUI-free parts (`bridge`, `vault`, `clock`, `anchor`, `layout`) are unit-tested on their own.

#![allow(dead_code)]

pub(crate) mod anchor;
pub(crate) mod decide;
mod glue;
pub(crate) mod margin;
mod touch_card;
pub(crate) mod own;
pub(crate) mod state;
pub(crate) use state::DeluReader;

gpui::actions!(delu, [
    /// ⌘↵ / Ctrl+Enter: the second reader reads the note now.
    CheckMe,
    /// Cmd/Ctrl+Shift+Y: highlight the selection in pear yellow, or take the highlight off.
    Highlight,
    /// Cmd/Ctrl+Shift+K: add your own margin note to the selection (or to the highlight under the caret).
    MarginNote,
    /// Alt+]: select the next AI note and scroll it into view.
    NextNote,
    /// Alt+[: select the previous AI note and scroll it into view.
    PrevNote
]);

/// Key bindings of the reader (the editor's own context binds the same key, see editor/keymap.rs).
pub(crate) fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-enter", CheckMe, None),
        gpui::KeyBinding::new("alt-]", NextNote, None),
        gpui::KeyBinding::new("alt-[", PrevNote, None),
    ]);
}
pub(crate) mod bridge;
pub(crate) mod env;
pub(crate) mod runtime;
pub(crate) mod provider;
#[cfg(not(target_family = "wasm"))]
pub(crate) mod chatgpt;
#[cfg(target_family = "wasm")]
pub(crate) mod debug;
#[allow(dead_code)] // reason: wired in when the settings UI lands; the bridge is built and checked now
pub(crate) mod llm;
pub(crate) mod clock;
pub(crate) mod kinds;
pub(crate) mod layout;
pub(crate) mod marks;
pub(crate) mod vault;
