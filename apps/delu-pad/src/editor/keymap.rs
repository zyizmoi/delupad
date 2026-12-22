//! Editor actions and key bindings (behavior-spec §4.2).

use gpui::*;

actions!(
    editor,
    [
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        LineStart,
        LineEnd,
        SelectLineStart,
        SelectLineEnd,
        DocStart,
        DocEnd,
        SelectToDocStart,
        SelectToDocEnd,
        MovePageUp,
        MovePageDown,
        SelectPageUp,
        SelectPageDown,
        ScrollPageUp,
        ScrollPageDown,
        Backspace,
        Delete,
        DeleteWordBack,
        DeleteWordForward,
        DeleteToLineStart,
        Enter,
        SoftBreak,
        ToggleTodo,
        Tab,
        ShiftTab,
        Escape,
        SelectAll,
        Copy,
        CopyMarkdown,
        Cut,
        Paste,
        PastePlain,
        Undo,
        Redo,
        Save,
        Bold,
        Italic,
        Underline,
        Strike,
        InlineCode,
        Link,
        ApplyLastColor,
        InsertReminder,
        TurnText,
        TurnH1,
        TurnH2,
        TurnH3,
        TurnH4,
        TurnH5,
        TurnH6,
        TurnH7,
        TurnH8,
        TurnH9,
        TurnOrdered,
        TurnBullet,
        TurnTodo,
        TurnInto,
        TurnCode,
        TurnQuote,
        InsertDivider,
        InsertTable,
        AlignLeft,
        AlignCenter,
        AlignRight,
        MoveBlockUp,
        MoveBlockDown,
        MoveSelectionUp,
        MoveSelectionDown,
        MoveLinesUp,
        MoveLinesDown,
        DuplicateLinesUp,
        DuplicateLinesDown,
        DeleteLine,
        InsertLineBelow,
        InsertLineAbove,
        SelectLine,
        JoinLines,
        IndentLines,
        OutdentLines,
        ToggleCase,
        SelectNextOccurrence,
        SelectAllOccurrences,
        SkipOccurrence,
        UndoSelection,
        AddCaretAbove,
        AddCaretBelow,
        ExpandSelection,
        ShrinkSelection,
        VimCtrlR,
        VimCtrlD,
        VimCtrlU,
        VimCtrlO,
        VimCtrlI,
        VimCtrlF,
        VimCtrlB,
    ]
);

/// Page Up and Page Down as the platform's own editors bind them (paging.rs has the sources). On a
/// Mac Fn↑ / Fn↓ send these keys: they scroll, and ⌥ moves the caret. Elsewhere they move it, as
/// they do in Vim's Normal and Visual modes everywhere.
fn page_bindings(mac: bool) -> Vec<KeyBinding> {
    let mut keys = Vec::new();
    for c in [Some("Editor"), Some("EditorRO"), Some("EditorVim")] {
        if mac && c != Some("EditorVim") {
            keys.extend([
                KeyBinding::new("pageup", ScrollPageUp, c),
                KeyBinding::new("pagedown", ScrollPageDown, c),
            ]);
        } else {
            keys.extend([
                KeyBinding::new("pageup", MovePageUp, c),
                KeyBinding::new("pagedown", MovePageDown, c),
            ]);
        }
        if mac {
            keys.extend([
                KeyBinding::new("alt-pageup", MovePageUp, c),
                KeyBinding::new("alt-pagedown", MovePageDown, c),
            ]);
        }
        keys.extend([
            KeyBinding::new("shift-pageup", SelectPageUp, c),
            KeyBinding::new("shift-pagedown", SelectPageDown, c),
        ]);
    }
    keys
}

pub fn bind_keys(cx: &mut App) {
    // Moving, selecting and copying also work in 阅读模式 ("EditorRO"),
    // which binds nothing that edits.
    // So do they outside Vim's Insert ("EditorVim"), where letters are commands.
    for c in [Some("Editor"), Some("EditorRO"), Some("EditorVim")] {
        cx.bind_keys([
            KeyBinding::new("left", MoveLeft, c),
            KeyBinding::new("right", MoveRight, c),
            KeyBinding::new("up", MoveUp, c),
            KeyBinding::new("down", MoveDown, c),
            KeyBinding::new("ctrl-b", MoveLeft, c),
            KeyBinding::new("ctrl-f", MoveRight, c),
            KeyBinding::new("ctrl-p", MoveUp, c),
            KeyBinding::new("ctrl-n", MoveDown, c),
            KeyBinding::new("shift-left", SelectLeft, c),
            KeyBinding::new("shift-right", SelectRight, c),
            KeyBinding::new("shift-up", SelectUp, c),
            KeyBinding::new("shift-down", SelectDown, c),
            KeyBinding::new("alt-left", WordLeft, c),
            KeyBinding::new("alt-right", WordRight, c),
            KeyBinding::new("alt-shift-left", SelectWordLeft, c),
            KeyBinding::new("alt-shift-right", SelectWordRight, c),
            KeyBinding::new("cmd-left", LineStart, c),
            KeyBinding::new("cmd-right", LineEnd, c),
            KeyBinding::new("home", LineStart, c),
            KeyBinding::new("end", LineEnd, c),
            KeyBinding::new("ctrl-a", LineStart, c),
            KeyBinding::new("ctrl-e", LineEnd, c),
            KeyBinding::new("cmd-shift-left", SelectLineStart, c),
            KeyBinding::new("cmd-shift-right", SelectLineEnd, c),
            KeyBinding::new("shift-home", SelectLineStart, c),
            KeyBinding::new("shift-end", SelectLineEnd, c),
            KeyBinding::new("cmd-up", DocStart, c),
            KeyBinding::new("cmd-down", DocEnd, c),
            KeyBinding::new("cmd-shift-up", SelectToDocStart, c),
            KeyBinding::new("cmd-shift-down", SelectToDocEnd, c),
            KeyBinding::new("escape", Escape, c),
            KeyBinding::new("cmd-a", SelectAll, c),
            KeyBinding::new("cmd-c", Copy, c),
            KeyBinding::new("cmd-s", Save, c),
        ]);
    }
    cx.bind_keys(page_bindings(crate::shortcuts::mac()));
    let c = Some("Editor");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("ctrl-backspace", Backspace, c),
        KeyBinding::new("ctrl-h", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("ctrl-d", Delete, c),
        KeyBinding::new("alt-backspace", DeleteWordBack, c),
        KeyBinding::new("alt-delete", DeleteWordForward, c),
        KeyBinding::new("cmd-backspace", DeleteToLineStart, c),
        KeyBinding::new("enter", Enter, c),
        KeyBinding::new("shift-enter", SoftBreak, c),
        // ⌘↵ is Check me (Delu, src/delu_reader/); the to-do toggle moved to ⌘⇧↵.
        KeyBinding::new("cmd-shift-enter", ToggleTodo, c),
        KeyBinding::new("cmd-enter", crate::delu_reader::CheckMe, c),
        // Your own annotations (src/delu_reader/own.rs). Y for yellow, K for a note; ⌘⇧H is Replace.
        KeyBinding::new("cmd-shift-y", crate::delu_reader::Highlight, c),
        KeyBinding::new("cmd-shift-k", crate::delu_reader::MarginNote, c),
        KeyBinding::new("tab", Tab, c),
        KeyBinding::new("shift-tab", ShiftTab, c),
        KeyBinding::new("cmd-x", Cut, c),
        KeyBinding::new("cmd-v", Paste, c),
        KeyBinding::new("cmd-shift-v", PastePlain, c),
        KeyBinding::new("cmd-shift-c", CopyMarkdown, c),
        KeyBinding::new("cmd-z", Undo, c),
        KeyBinding::new("cmd-shift-z", Redo, c),
        KeyBinding::new("cmd-y", Redo, c),
        KeyBinding::new("cmd-b", Bold, c),
        KeyBinding::new("cmd-i", Italic, c),
        KeyBinding::new("cmd-u", Underline, c),
        KeyBinding::new("cmd-shift-x", Strike, c),
        KeyBinding::new("cmd-ctrl-c", InlineCode, c),
        // Link has no key: ⌘⇧K is "add your own margin note" and the brief gives it none. It stays in the toolbar and menus.
        KeyBinding::new("cmd-alt-h", ApplyLastColor, c),
        KeyBinding::new("cmd-alt-w", InsertReminder, c),
        KeyBinding::new("cmd-alt-0", TurnText, c),
        KeyBinding::new("cmd-alt-1", TurnH1, c),
        KeyBinding::new("cmd-alt-2", TurnH2, c),
        KeyBinding::new("cmd-alt-3", TurnH3, c),
        KeyBinding::new("cmd-alt-4", TurnH4, c),
        KeyBinding::new("cmd-alt-5", TurnH5, c),
        KeyBinding::new("cmd-alt-6", TurnH6, c),
        KeyBinding::new("cmd-alt-7", TurnH7, c),
        KeyBinding::new("cmd-alt-8", TurnH8, c),
        KeyBinding::new("cmd-alt-9", TurnH9, c),
        KeyBinding::new("cmd-shift-7", TurnOrdered, c),
        KeyBinding::new("cmd-&", TurnOrdered, c),
        KeyBinding::new("cmd-shift-8", TurnBullet, c),
        KeyBinding::new("cmd-*", TurnBullet, c),
        KeyBinding::new("cmd-alt-t", TurnTodo, c),
        KeyBinding::new("cmd-/", TurnInto, c),
        KeyBinding::new("cmd-alt-c", TurnCode, c),
        KeyBinding::new("cmd-shift-.", TurnQuote, c),
        KeyBinding::new("cmd->", TurnQuote, c),
        KeyBinding::new("cmd-alt-s", InsertDivider, c),
        KeyBinding::new("cmd-alt-a", InsertTable, c),
        KeyBinding::new("cmd-shift-l", AlignLeft, c),
        KeyBinding::new("cmd-shift-e", AlignCenter, c),
        KeyBinding::new("cmd-shift-r", AlignRight, c),
        KeyBinding::new("alt-up", MoveBlockUp, c),
        KeyBinding::new("alt-down", MoveBlockDown, c),
        KeyBinding::new("ctrl-shift-up", MoveBlockUp, c),
        KeyBinding::new("ctrl-shift-down", MoveBlockDown, c),
        KeyBinding::new("cmd-alt-up", MoveSelectionUp, c),
        KeyBinding::new("cmd-alt-down", MoveSelectionDown, c),
        KeyBinding::new("ctrl-alt-up", MoveSelectionUp, c),
        KeyBinding::new("ctrl-alt-down", MoveSelectionDown, c),
    ]);
    // 代码编辑器快捷键: the editor's root
    // context is "Editor EditorCode" while the setting is on, so the standard
    // table still matches through "Editor" and these, bound after it at the same
    // depth, take the shared strokes. Zed's keys are the source of truth.
    let code = Some("EditorCode");
    cx.bind_keys([
        KeyBinding::new("alt-up", MoveLinesUp, code),
        KeyBinding::new("alt-down", MoveLinesDown, code),
        KeyBinding::new("shift-alt-up", DuplicateLinesUp, code),
        KeyBinding::new("shift-alt-down", DuplicateLinesDown, code),
        KeyBinding::new("cmd-shift-k", DeleteLine, code),
        KeyBinding::new("cmd-enter", InsertLineBelow, code),
        KeyBinding::new("cmd-shift-enter", InsertLineAbove, code),
        KeyBinding::new("cmd-l", SelectLine, code),
        KeyBinding::new("ctrl-j", JoinLines, code),
        KeyBinding::new("cmd-]", IndentLines, code),
        KeyBinding::new("cmd-[", OutdentLines, code),
        // No Zed default; free in both keymaps, VS Code's transformToUppercase
        // family is Cmd+Shift+U on the Mac.
        KeyBinding::new("cmd-shift-u", ToggleCase, code),
        KeyBinding::new("cmd-d", SelectNextOccurrence, code),
        KeyBinding::new("cmd-shift-l", SelectAllOccurrences, code),
        // Skip's chord lives in app::bind_keys, after ⌘K 搜索文档: the keymap
        // only keeps a longer binding pending when it was added after the
        // complete one it shares its first stroke with.
        KeyBinding::new("cmd-u", UndoSelection, code),
        KeyBinding::new("cmd-alt-up", AddCaretAbove, code),
        KeyBinding::new("cmd-alt-down", AddCaretBelow, code),
        KeyBinding::new("ctrl-shift-right", ExpandSelection, code),
        KeyBinding::new("ctrl-shift-left", ShrinkSelection, code),
    ]);
    // Vim's Ctrl keys, bound so that the window's own (Ctrl+O 打开 off the Mac, Ctrl+[ 后退) don't
    // take them first; `shortcuts::pc_binding` leaves them as written.
    let v = Some("EditorVim");
    cx.bind_keys([
        KeyBinding::new("cmd-z", Undo, v),
        KeyBinding::new("cmd-shift-z", Redo, v),
        KeyBinding::new("cmd-y", Redo, v),
        KeyBinding::new("ctrl-[", Escape, v),
        KeyBinding::new("ctrl-r", VimCtrlR, v),
        KeyBinding::new("ctrl-d", VimCtrlD, v),
        KeyBinding::new("ctrl-u", VimCtrlU, v),
        KeyBinding::new("ctrl-o", VimCtrlO, v),
        KeyBinding::new("ctrl-i", VimCtrlI, v),
        KeyBinding::new("ctrl-f", VimCtrlF, v),
        KeyBinding::new("ctrl-b", VimCtrlB, v),
    ]);
    // PC clipboard keys (Ctrl+Insert after `shortcuts::pc_binding`).
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("shift-delete", Cut, c),
        KeyBinding::new("cmd-insert", Copy, c),
        KeyBinding::new("shift-insert", Paste, c),
    ]);
    // Android hardware keyboards send Ctrl, not Cmd (design-notes 11.9: every shortcut
    // works there, Ctrl on Android): Undo/Redo get their Ctrl chords under that runtime
    // identity, so they bind whether or not `shortcuts::init`'s PC mapping ran. Desktop
    // keeps its own path above (Cmd on the Mac, the mapping off it).
    if cx.platform_info().os == OperatingSystem::Android {
        cx.bind_keys([
            KeyBinding::new("ctrl-z", Undo, Some("Editor")),
            KeyBinding::new("ctrl-shift-z", Redo, Some("Editor")),
            KeyBinding::new("ctrl-z", Undo, v),
            KeyBinding::new("ctrl-shift-z", Redo, v),
        ]);
    }
}

#[cfg(test)]
mod tests {
    // `gpui::*` has a `test` attribute of its own, which a glob here would bring in.
    use super::page_bindings;
    use gpui::Keystroke;

    /// What `key` runs in `context` with a Mac's bindings or the others'.
    fn runs(mac: bool, key: &'static str, context: &str) -> Option<&'static str> {
        let stroke = Keystroke::parse(key).expect("a key");
        page_bindings(mac)
            .iter()
            .filter(|b| b.predicate().is_some_and(|p| p.to_string() == context))
            .find(|b| b.match_keystrokes(std::slice::from_ref(&stroke)) == Some(false))
            .map(|b| b.action().name())
    }

    /// The Mac scrolls on Page Up and Down and moves the caret with ⌥; Windows, Linux and Android
    /// move the caret; Vim's Normal and Visual modes move it everywhere.
    #[test]
    fn page_keys_are_each_platforms_own() {
        for context in ["Editor", "EditorRO"] {
            let mac = |key| runs(true, key, context);
            assert_eq!(mac("pageup"), Some("editor::ScrollPageUp"));
            assert_eq!(mac("pagedown"), Some("editor::ScrollPageDown"));
            assert_eq!(mac("alt-pageup"), Some("editor::MovePageUp"));
            assert_eq!(mac("alt-pagedown"), Some("editor::MovePageDown"));
            assert_eq!(mac("shift-pageup"), Some("editor::SelectPageUp"));
            assert_eq!(mac("shift-pagedown"), Some("editor::SelectPageDown"));
            let pc = |key| runs(false, key, context);
            assert_eq!(pc("pageup"), Some("editor::MovePageUp"));
            assert_eq!(pc("pagedown"), Some("editor::MovePageDown"));
            assert_eq!(pc("shift-pageup"), Some("editor::SelectPageUp"));
            assert_eq!(pc("shift-pagedown"), Some("editor::SelectPageDown"));
            assert_eq!(pc("alt-pagedown"), None);
        }
        for mac in [true, false] {
            assert_eq!(runs(mac, "pageup", "EditorVim"), Some("editor::MovePageUp"));
            assert_eq!(
                runs(mac, "pagedown", "EditorVim"),
                Some("editor::MovePageDown")
            );
        }
    }
}
