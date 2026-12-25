//! The sidebar's tree from the keyboard (WAI-ARIA APG's tree view, as Zed's project panel: one
//! focus for the whole tree, `Workspace::tree_focus`). It is one Tab stop; with the keys there a
//! cursor row takes ↑ ↓ Home End Page Up / Down, → opens a folder or goes to its first row, ← shuts
//! it or goes to its parent, a letter jumps to the next row starting with it, ↩ opens the row (a
//! note then has the keys), Space opens it and keeps them here, F2 renames, ⇧F10 or the menu key
//! opens its menu, which is also how the row's + and … are reached. Tab and F6 land on the open
//! page's row. The window's own focus (a folder's page) takes the same keys, without the letters.
//! The cursor row shows the focus ring while the keyboard moved last.
use crate::app::{RowMenu, View, Workspace};
use crate::store::EntryKey;
use gpui::*;

/// The keyboard's row id for a refused file, as its row draws with it (`refused:<top>:<id>`):
/// no note id has that shape, so the two kinds of row cannot be confused.
pub(crate) fn refused_key(f: &delu_doc::not_utf8::NotUtf8File) -> String {
    format!("refused:{}:{}", f.top, f.id)
}

/// Where `key` takes the cursor at `at` among rows of `depths`; `opens(i)` / `open(i)`: row `i` has
/// rows inside, and they show. `Err(true)`: open row `at`; `Err(false)`: shut it.
pub fn tree_step(
    depths: &[usize],
    at: Option<usize>,
    key: &str,
    opens: impl Fn(usize) -> bool,
    open: impl Fn(usize) -> bool,
) -> Option<Result<usize, bool>> {
    let n = depths.len();
    if n == 0 {
        return None;
    }
    let Some(i) = at.filter(|&i| i < n) else {
        return Some(Ok(if key == "end" || key == "up" {
            n - 1
        } else {
            0
        }));
    };
    const PAGE: usize = 10;
    Some(match key {
        "down" => Ok((i + 1).min(n - 1)),
        "up" => Ok(i.saturating_sub(1)),
        "home" => Ok(0),
        "end" => Ok(n - 1),
        "pagedown" => Ok((i + PAGE).min(n - 1)),
        "pageup" => Ok(i.saturating_sub(PAGE)),
        "right" if opens(i) && !open(i) => Err(true),
        "right" if opens(i) => Ok(if i + 1 < n && depths[i + 1] > depths[i] {
            i + 1
        } else {
            i
        }),
        "right" => Ok(i),
        "left" if opens(i) && open(i) => Err(false),
        "left" => Ok((0..i).rev().find(|&j| depths[j] < depths[i]).unwrap_or(i)),
        _ => return None,
    })
}

impl Workspace {
    /// The refused file a keyboard row id stands for (see [`refused_key`]).
    pub(crate) fn refused_row(&self, id: &str) -> Option<&delu_doc::not_utf8::NotUtf8File> {
        self.refused.iter().find(|f| refused_key(f) == id)
    }

    /// The row the cursor is on, among `rows`: where it was, else the open page's or folder's, else none.
    fn tree_at(&self, rows: &[(String, usize)]) -> Option<usize> {
        let top = self.tree_cursor_top.clone();
        self.tree_index(rows, self.tree_cursor.as_deref(), top.as_deref())
            .or_else(|| self.tree_open_index(rows, &self.current))
            .or_else(|| self.tree_open_index(rows, &self.folder_current))
    }

    /// The row of `id` among `rows`: the one in `folder` when two folders have the id.
    fn tree_index(
        &self,
        rows: &[(String, usize)],
        id: Option<&str>,
        folder: Option<&str>,
    ) -> Option<usize> {
        let id = id?;
        let there = |i: usize| self.sidebar_model.rows.get(i).map(|r| r.top.as_str()) == folder;
        let named = || rows.iter().enumerate().filter(|(_, r)| r.0 == id);
        named()
            .find(|(i, _)| there(*i))
            .or_else(|| named().next())
            .map(|(i, _)| i)
    }

    fn tree_open_index(&self, rows: &[(String, usize)], id: &Option<String>) -> Option<usize> {
        let folder = id.as_deref().and_then(|id| self.store.top_of(id));
        self.tree_index(rows, id.as_deref(), folder.as_deref())
    }

    /// What names row `i`: its folder and id.
    fn tree_row_key(&self, rows: &[(String, usize)], i: usize) -> EntryKey {
        let folder = self.sidebar_model.rows.get(i).map(|r| r.top.as_str());
        EntryKey::new(folder.unwrap_or_default(), &rows[i].0)
    }

    pub(crate) fn set_tree_cursor(&mut self, folder: &str, id: &str) {
        self.tree_cursor = Some(id.to_string());
        self.tree_cursor_top = Some(folder.to_string());
    }

    fn move_tree_cursor(&mut self, rows: &[(String, usize)], i: usize) {
        let key = self.tree_row_key(rows, i);
        self.set_tree_cursor(key.folder(), key.id());
    }

    /// Whether the keyboard's ring is on row `id` of `folder`.
    pub(crate) fn tree_ringed(&self, folder: &str, id: &str) -> bool {
        self.tree_lit.as_deref() == Some(id)
            && self.tree_lit_top.as_deref().is_none_or(|t| t == folder)
    }

    /// The keys are the tree's: its own Tab stop, or the window's root.
    pub(crate) fn tree_has_keys(&self, window: &Window) -> bool {
        self.tree_focus.is_focused(window) || self.focus.is_focused(window)
    }

    /// Gives the keys to the sidebar's tree where it is drawn, else to the window's root.
    pub(crate) fn focus_tree(&self, window: &mut Window, cx: &mut App) {
        let drawn = self.tree_focus.is_rendered(window);
        window.focus(if drawn { &self.tree_focus } else { &self.focus }, cx);
    }

    /// The cursor's row among `rows`; on the tree's own Tab stop, the first when there is none.
    pub(crate) fn tree_cursor_row(
        &self,
        rows: &[(String, usize)],
        window: &Window,
    ) -> Option<usize> {
        self.tree_at(rows)
            .or((self.tree_focus.is_focused(window) && !rows.is_empty()).then_some(0))
    }

    /// The next row after `at` whose title starts with `letter`, round the end (APG's type-ahead).
    fn tree_typed(&self, at: Option<usize>, letter: &str) -> Option<usize> {
        let names: Vec<Option<&str>> = self
            .sidebar_model
            .rows
            .iter()
            .map(|r| r.hidden.is_none().then_some(&*r.title))
            .chain(self.refused.iter().map(|f| Some(f.rel.as_str())))
            .collect();
        crate::design::menu::typed_row(&names, at, letter)
    }

    /// F6 into the sidebar: the keys here, the cursor on the open page's row, as VS Code's F6 to
    /// the Explorer lands on the current file — a row the arrow keys walked earlier is where the
    /// keys resume, not where they start (QA 48 C10: the first F6 ringed a stale row).
    pub(crate) fn enter_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // the open note's folders unfold, as the Explorer does for the current file: its row is
        // there to land on even when the folder was collapsed a moment ago
        if let Some(id) = self.current.clone().or_else(|| self.folder_current.clone()) {
            let up: Vec<EntryKey> = self
                .ancestors(&id)
                .into_iter()
                .map(crate::store::Entry::key)
                .collect();
            self.expanded.extend(up);
            // the rows are built in the render: build them now, so the open note's row is found
            let single = self.store.shown_tops().len() <= 1;
            self.sync_sidebar_model(single);
        }
        let rows = self.tree_rows();
        let open = self
            .tree_open_index(&rows, &self.current)
            .or_else(|| self.tree_open_index(&rows, &self.folder_current));
        let Some(i) = open
            .or_else(|| self.tree_at(&rows))
            .or((!rows.is_empty()).then_some(0))
        else {
            return false;
        };
        self.move_tree_cursor(&rows, i);
        self.tree_reveal(i);
        self.focus_tree(window, cx);
        crate::design::focus::show(window);
        cx.notify();
        true
    }

    /// A key with the keys on the sidebar: true when the tree took it.
    pub(crate) fn tree_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The drawer is the sidebar on a tablet, and has the same rows.
        if !(self.sidebar_open || self.mobile.drawer)
            || self.focus_mode.on()
            || self.rename.is_some()
            || self.row_menu.is_some()
            || self.create_menu.is_some()
        {
            return false;
        }
        let m = &k.modifiers;
        let menu =
            (k.key == "f10" && m.shift && !m.platform && !m.control && !m.alt) || k.key == "menu";
        // a printable letter (with ⇧ or without), only on the tree's own stop: the window's root
        // leaves letters to the page (the Graph's)
        let letter = k.key_char.as_deref().filter(|c| {
            !(m.platform || m.control || m.alt)
                && self.tree_focus.is_focused(window)
                && c.chars().count() == 1
                && c.chars().all(|c| !c.is_whitespace() && !c.is_control())
        });
        if !menu && letter.is_none() && (m.modified() && !(m.shift && k.key == "f10")) {
            return false;
        }
        let rows = self.tree_rows();
        let at = self.tree_cursor_row(&rows, window);
        let id_at = |i: usize| rows[i].0.clone();
        if let Some(letter) = letter {
            let Some(i) = self.tree_typed(at, letter) else {
                return false;
            };
            crate::design::focus::show(window);
            self.move_tree_cursor(&rows, i);
            self.tree_reveal(i);
            cx.notify();
            return true;
        }
        match k.key.as_str() {
            "enter" | "space" | "f2" if at.is_some() => {
                let id = id_at(at.unwrap());
                let row = self.tree_row_key(&rows, at.unwrap());
                // "Show n more" is a row of its own: it brings its folder's hidden notes in
                if let Some(folder) = id.strip_prefix("more:") {
                    if k.key != "f2" {
                        self.show_all_folders
                            .insert(EntryKey::new(row.folder(), folder));
                        self.set_tree_cursor(row.folder(), folder);
                        cx.notify();
                    }
                    return true;
                }
                // ↩ opens a page: a drawer over it closes, as at a tap in the touch drawer
                let closing = k.key == "enter" && std::mem::take(&mut self.mobile.drawer);
                if closing {
                    self.mobile.notify_layer(cx);
                }
                match k.key.as_str() {
                    "f2" => self.start_rename_row(&row, window, cx),
                    // a refused file opens its explanation, not a document (§2.3)
                    _ if self.refused_row(&id).is_some() => {
                        if let Some(path) = self
                            .refused
                            .iter()
                            .find(|f| refused_key(f) == id)
                            .map(|f| f.path.clone())
                        {
                            self.open_refused(&path, cx);
                        }
                    }
                    "space" => {
                        self.sidebar_click_row(&row, window, cx);
                        self.focus_tree(window, cx);
                    }
                    _ => {
                        self.sidebar_click_row(&row, window, cx);
                        if self.view == View::Doc && self.is_open_key(&self.note_key(&row)) {
                            // the open note: opening it again moves no keys, so hand them to it
                            self.escape_to_page(window, cx);
                        } else if !closing && self.focus.is_focused(window)
                        // a folder's page leaves the keys on the window: they stay on the tree, so
                        // Tab goes on from it (an empty folder's New note takes them itself)
                            && !self.level_entries(Some(&id)).is_empty()
                        {
                            self.focus_tree(window, cx);
                        }
                    }
                }
                cx.notify();
                return true;
            }
            _ if menu => {
                let Some(i) = at else { return false };
                let Some(b) = self.tree_row_box(i) else {
                    return false;
                };
                let pos = point(b.left(), b.bottom());
                let row = self.tree_row_key(&rows, i);
                self.row_menu = Some(RowMenu {
                    top: row.folder().to_string(),
                    id: id_at(i),
                    pos,
                    corner: Anchor::TopLeft,
                    sub: false,
                    batch: false,
                    from: None,
                });
                cx.notify();
                return true;
            }
            _ => {}
        }
        // the keyboard moved last: the cursor row shows its ring and its buttons
        crate::design::focus::show(window);
        let depths: Vec<usize> = rows.iter().map(|r| r.1).collect();
        let Some(step) = tree_step(
            &depths,
            at,
            &k.key,
            |i| self.tree_opens(&rows[i].0),
            |i| self.expanded.contains(&self.tree_row_key(&rows, i)),
        ) else {
            return false;
        };
        match step {
            Ok(i) => {
                self.move_tree_cursor(&rows, i);
                self.tree_reveal(i);
            }
            Err(open) => {
                let id = id_at(at.unwrap());
                let row = self.tree_row_key(&rows, at.unwrap());
                if open {
                    crate::folder_page::release_visits(Some(&id));
                    self.expanded.insert(row);
                } else {
                    self.expanded.remove(&row);
                }
                self.move_tree_cursor(&rows, at.unwrap());
            }
        }
        cx.notify();
        true
    }
    /// Marks the row the keyboard focus ring is on in the tree (`tree_lit`).
    pub(crate) fn sync_tree_ring(&mut self, window: &Window) {
        (self.tree_lit, self.tree_lit_top) = (None, None);
        if !crate::design::focus::visible() || !self.tree_has_keys(window) {
            return;
        }
        if self.focus.is_focused(window) {
            self.tree_lit.clone_from(&self.tree_cursor);
            self.tree_lit_top.clone_from(&self.tree_cursor_top);
            return;
        }
        let rows = self.tree_rows();
        if let Some(i) = self.tree_cursor_row(&rows, window) {
            let row = self.tree_row_key(&rows, i);
            self.tree_lit = Some(row.id().to_string());
            self.tree_lit_top = Some(row.folder().to_string()).filter(|f| !f.is_empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::tree_step;

    #[test]
    fn arrows_walk_the_tree() {
        // a/ (open) ▸ a1, a2/ (shut) ; b
        let d = [0, 1, 1, 0];
        let opens = |i: usize| i == 0 || i == 2;
        let open = |i: usize| i == 0;
        assert_eq!(tree_step(&d, Some(0), "down", opens, open), Some(Ok(1)));
        assert_eq!(
            tree_step(&d, Some(3), "down", opens, open),
            Some(Ok(3)),
            "stays at the end"
        );
        assert_eq!(
            tree_step(&d, Some(0), "right", opens, open),
            Some(Ok(1)),
            "an open folder: its first row"
        );
        assert_eq!(
            tree_step(&d, Some(2), "right", opens, open),
            Some(Err(true)),
            "a shut one opens"
        );
        assert_eq!(
            tree_step(&d, Some(0), "left", opens, open),
            Some(Err(false)),
            "an open one shuts"
        );
        assert_eq!(
            tree_step(&d, Some(1), "left", opens, open),
            Some(Ok(0)),
            "inside: to the parent"
        );
        assert_eq!(tree_step(&d, Some(3), "left", opens, open), Some(Ok(3)));
        assert_eq!(tree_step(&d, None, "down", opens, open), Some(Ok(0)));
        assert_eq!(tree_step(&d, None, "up", opens, open), Some(Ok(3)));
        assert_eq!(tree_step(&d, Some(1), "x", opens, open), None);
    }
}
