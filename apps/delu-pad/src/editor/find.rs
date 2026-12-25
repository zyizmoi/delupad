//! 查找和替换 (⌘F / ⌘⇧H): the floating box at the top right of the page,
//! match search over every visible text line and the replace commands.

use super::core::{Core, EditKind, Pos, Selection, TITLE, units_with_folds_open};
use super::view::Editor;
use crate::design::{Button, ButtonSize, ButtonVariant, Field, FieldSize, Popover};
use crate::editor_ui::{TipExt, TipSide};
use crate::feishu_theme::Theme;
use crate::input::TextField;
use crate::model::*;
use gpui::{prelude::FluentBuilder, *};
use regex::Regex;
use std::ops::Range;

pub struct Find {
    /// 替换 tab selected.
    pub replace: bool,
    /// `.*` on: the query is a regular expression (remembered in the preferences).
    pub regex: bool,
    /// The regular expression does not compile.
    pub invalid: bool,
    /// Collecting stopped at `MAX_HITS`.
    pub capped: bool,
    /// Hits in document order.
    pub matches: Vec<(BlockId, Range<usize>)>,
    pub current: Option<usize>,
}

/// Whether either version of the clash block `id` holds a match. A clash is one match, the whole
/// of it: it has no words of its own for a caret or a replace to reach.
fn clash_says(core: &Core, id: BlockId, q: &str, re: Option<&Regex>) -> bool {
    let Some(BlockKind::Clash(clash)) = core.block(id).map(|b| &b.kind) else {
        return false;
    };
    let mut found = false;
    let versions = Document {
        blocks: clash.blocks(),
        ..Default::default()
    };
    versions.for_each_block(|b| {
        found = found
            || match re {
                Some(re) => !find_re(&b.text, re, 1).is_empty(),
                None => !find_in(&b.text, q).is_empty(),
            };
    });
    found
}

/// The matching and replacing itself: `delu_doc::find`, which `delu replace-text` uses too.
pub use delu_doc::find::{MAX_HITS, compile, expand_all, find_in, find_re, replace_in};

/// The first hit of `q` below the title, on a line the page shows: where a
/// 搜索 result found in the body opens (#64).
pub fn first_body_hit(core: &Core, q: &str) -> Option<(BlockId, Range<usize>)> {
    units_with_folds_open(&core.doc)
        .iter()
        .filter(|u| u.id != TITLE)
        .find_map(|u| {
            if !u.text {
                return clash_says(core, u.id, q, None).then_some((u.id, 0..0));
            }
            let r = find_in(core.text_of(u.id)?, q).into_iter().next()?;
            Some((u.id, r))
        })
}

/// The panel's width, and its buttons'; both grow with a longer label (#487: French
/// “Occurrence précédente”, English “Previous match” overran 80).
const BOX_W: f32 = 404.;
const BTN_W: f32 = 80.;

impl Editor {
    pub fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Seed the query with a single-line selection, like the browser find bar.
        let (a, b) = self.core.ordered();
        if !self.core.in_block_mode() && a.block == b.block && a.offset < b.offset {
            let s = self
                .core
                .text_of(a.block)
                .and_then(|t| t.text.get(a.offset..b.offset))
                .unwrap_or("")
                .to_string();
            if !s.contains('\n') {
                self.find_field.update(cx, |f, cx| f.set_text(&s, cx));
            }
        }
        let regex = crate::settings::prefs().find_regex;
        self.find = Some(Find {
            replace,
            regex,
            invalid: false,
            capped: false,
            matches: vec![],
            current: None,
        });
        self.slash = None;
        self.menu = None;
        // 13pt inputs (the fields are made with the 14pt default).
        for f in [&self.find_field, &self.replace_field] {
            f.update(cx, |f, _| {
                f.size = 13.;
                f.line_height = 20.;
            });
        }
        self.refresh_find(true, cx);
        let field = self.find_field.clone();
        window.focus(&field.focus_handle(cx), cx);
        field.update(cx, |f, cx| f.select_all_text(cx));
        self.scroll_to_current(window, cx);
        cx.notify();
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.find.take() else { return };
        // Leave the current hit selected.
        if let Some((id, r)) = f.current.and_then(|i| f.matches.get(i).cloned()) {
            // (folded again while the bar was open: it opens, the caret goes in)
            self.open_folds_around(id, cx);
            self.select_hit(id, &r);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Select the first body hit of `q` and bring it into view (centred like
    /// a find hit), instead of the remembered reading position; false when
    /// the page shows none. 搜索 opens a body hit this way (#64).
    pub fn reveal_body_hit(
        &mut self,
        q: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((id, r)) = first_body_hit(&self.core, q) else {
            return false;
        };
        self.open_folds_around(id, cx);
        self.select_hit(id, &r);
        self.restore_top = None;
        self.reveal = Some((super::render::Reveal::Find(Pos::new(id, r.start)), 0));
        window.refresh();
        cx.notify();
        true
    }

    /// Select the first exact `needle` in the `ordinal`th block (the `for_each_block`
    /// order `open_at` walks), and report whether it was found. The Connections
    /// preview's Open uses it to highlight the quoted words it showed: the selection
    /// is the highlight, and dies with the next caret move. A needle that is no
    /// longer there (the passage was edited since) leaves the selection alone and
    /// reports false, so the caller scrolls only.
    pub fn select_exact_in_block(&mut self, ordinal: usize, needle: &str) -> bool {
        let needle = needle.trim();
        if needle.is_empty() {
            return false;
        }
        let mut n = 0;
        let mut target = None;
        self.core.doc.for_each_block(|b| {
            if n == ordinal {
                target = Some(b.id);
            }
            n += 1;
        });
        let Some(id) = target else {
            return false;
        };
        let Some(text) = self.core.text_of(id) else {
            return false;
        };
        let Some(r) = find_in(text, needle).into_iter().next() else {
            return false;
        };
        self.select_hit(id, &r);
        true
    }

    /// Selects `words` where they stand between `before` and `after`, and scrolls to them: the
    /// place a line on the lines page ends at. A link to a note is one object here, whatever it is
    /// called: it is found by what stands beside it. False when none of it is here.
    pub(crate) fn select_words(
        &mut self,
        words: &str,
        before: &str,
        after: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::delu_reader::anchor::locate_multi;
        let mut blocks: Vec<(BlockId, String)> = Vec::new();
        self.core.doc.for_each_block(|b| {
            if b.kind.has_text() {
                blocks.push((b.id, b.text.text.to_string()));
            }
        });
        let texts: Vec<&str> = blocks.iter().map(|b| b.1.as_str()).collect();
        let find = |s: &str| locate_multi(&texts, s, before, after).map(|(_, hits)| hits);
        let first = |s: &str| find(s).and_then(|h| h.into_iter().next());
        // a letter or two beside it would fit any link
        let near = |(i, r): &(usize, Range<usize>)| {
            let text = texts[*i];
            let last: String = {
                let n = before.chars().count();
                before.chars().skip(n.saturating_sub(6)).collect()
            };
            let next: String = after.chars().take(6).collect();
            last.is_empty() && next.is_empty()
                || !last.is_empty() && text[..r.start].ends_with(&last)
                || !next.is_empty() && text[r.end..].starts_with(&next)
        };
        let hit = first(words.trim()).or_else(|| first("\u{fffc}").filter(near));
        let beside = || {
            [before, after]
                .into_iter()
                .filter(|s| s.trim().chars().count() > 3)
                .find_map(|s| first(s.trim()))
        };
        let Some(i) = hit.as_ref().map(|h| h.0).or_else(|| Some(beside()?.0)) else {
            return false;
        };
        let id = blocks[i].0;
        // the scroll puts the caret at the block's start, so the words are selected after it
        self.scroll_to_block(id, cx);
        if let Some((_, r)) = hit {
            self.select_hit(id, &r);
        }
        cx.notify();
        true
    }

    /// The selection is a hit's words, and nothing else is selected.
    fn select_hit(&mut self, id: BlockId, r: &Range<usize>) {
        self.core.block_sel = None;
        self.core.cell_sel = None;
        self.core.clear_extras();
        self.core.sel = Selection {
            anchor: Pos::new(id, r.start),
            head: Pos::new(id, r.end),
        };
        self.toolbar_hidden = true;
    }

    /// Recompute hits. `from_caret` picks the first hit at or after the caret,
    /// otherwise the current hit stays where it was in the document.
    pub fn refresh_find(&mut self, from_caret: bool, cx: &App) {
        let Some(old) = self.find.take() else { return };
        let q = self.find_field.read(cx).text.clone();
        // Folded words are read too: going to a hit opens its fold.
        let units = units_with_folds_open(&self.core.doc);
        let re = if old.regex { compile(&q) } else { Ok(None) };
        let invalid = re.is_err();
        let re = re.ok().flatten();
        let mut matches = vec![];
        for u in &units {
            if matches.len() > MAX_HITS {
                break;
            }
            if let Some(t) = self.core.text_of(u.id).filter(|_| u.text) {
                let hits = match &re {
                    Some(re) => find_re(t, re, MAX_HITS + 1 - matches.len()),
                    None if old.regex => vec![],
                    None => find_in(t, &q),
                };
                matches.extend(hits.into_iter().map(|r| (u.id, r)));
            } else if (!old.regex || re.is_some())
                && !q.is_empty()
                && clash_says(&self.core, u.id, &q, re.as_ref())
            {
                matches.push((u.id, 0..0));
            }
        }
        let capped = matches.len() > MAX_HITS;
        matches.truncate(MAX_HITS);
        let order = |id: BlockId| units.iter().position(|u| u.id == id).unwrap_or(usize::MAX);
        let anchor = if from_caret {
            let h = self.core.ordered().0;
            Some((order(h.block), h.offset))
        } else {
            old.current
                .and_then(|i| old.matches.get(i))
                .map(|(id, r)| (order(*id), r.start))
        };
        let current = (!matches.is_empty()).then(|| {
            anchor
                .and_then(|a| {
                    matches
                        .iter()
                        .position(|(id, r)| (order(*id), r.start) >= a)
                })
                .unwrap_or(0)
        });
        self.find = Some(Find {
            replace: old.replace,
            regex: old.regex,
            invalid,
            capped,
            matches,
            current,
        });
    }

    /// Hits inside one text line, for painting.
    pub fn find_hits(&self, id: BlockId) -> Vec<(Range<usize>, bool)> {
        let Some(f) = &self.find else { return vec![] };
        f.matches
            .iter()
            .enumerate()
            .filter(|(_, (b, _))| *b == id)
            .map(|(i, (_, r))| (r.clone(), f.current == Some(i)))
            .collect()
    }

    pub(super) fn step_find(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.find else { return };
        let n = f.matches.len();
        if n == 0 {
            return;
        }
        f.current = Some(match f.current {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None => 0,
        });
        self.scroll_to_current(window, cx);
        cx.notify();
    }

    /// Bring the current hit into view (centered when it was off screen).
    fn scroll_to_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, r)) = self
            .find
            .as_ref()
            .and_then(|f| f.matches.get(f.current?).cloned())
        else {
            return;
        };
        self.open_folds_around(id, cx);
        self.reveal = Some((super::render::Reveal::Find(Pos::new(id, r.start)), 0));
        window.refresh();
    }

    fn replace_range(&mut self, id: BlockId, r: Range<usize>, with: &str) {
        let Some(t) = self.core.text_mut(id) else {
            return;
        };
        replace_in(t, r, with, id == TITLE);
    }

    /// The compiled query while `.*` is on.
    fn find_regex(&self, cx: &App) -> Option<Regex> {
        self.find.as_ref().filter(|f| f.regex)?;
        compile(&self.find_field.read(cx).text).ok().flatten()
    }

    /// What replaces each hit of block `id`: the field's text, with groups filled in regex mode.
    fn replacements(
        &self,
        id: BlockId,
        hits: &[Range<usize>],
        with: &str,
        cx: &App,
    ) -> Vec<String> {
        match (self.find_regex(cx), self.core.text_of(id)) {
            (Some(re), Some(t)) => expand_all(&t.text, &re, hits, with),
            _ => hits.iter().map(|_| with.to_string()).collect(),
        }
    }

    fn toggle_regex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.find else { return };
        f.regex = !f.regex;
        let mut p = crate::settings::prefs();
        p.find_regex = f.regex;
        let _ = crate::settings::save(&p);
        self.refresh_find(true, cx);
        self.scroll_to_current(window, cx);
        let field = self.find_field.clone();
        window.focus(&field.focus_handle(cx), cx);
        cx.notify();
    }

    fn after_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.core.fix_selection();
        if self.core.dirty {
            self.core.dirty = false;
            cx.emit(super::view::EditorEvent::Changed);
        }
        self.refresh_find(false, cx);
        self.scroll_to_current(window, cx);
        cx.notify();
    }

    /// Every hit of `q` in the text units, in document order, at most `limit`:
    /// a regex when `regex` (none while it does not compile).
    pub(super) fn hits_of(
        &self,
        q: &str,
        regex: bool,
        limit: usize,
    ) -> Vec<(BlockId, Range<usize>)> {
        let re = if regex {
            match compile(q) {
                Ok(re) => re,
                Err(_) => return vec![],
            }
        } else {
            None
        };
        let mut out = vec![];
        for u in &units_with_folds_open(&self.core.doc) {
            if out.len() >= limit {
                break;
            }
            if let Some(t) = self.core.text_of(u.id).filter(|_| u.text) {
                let hits = match &re {
                    Some(re) => find_re(t, re, limit - out.len()),
                    None if regex => vec![],
                    None => find_in(t, q),
                };
                out.extend(hits.into_iter().map(|r| (u.id, r)));
            } else if (!regex || re.is_some())
                && !q.is_empty()
                && clash_says(&self.core, u.id, q, re.as_ref())
            {
                out.push((u.id, 0..0));
            }
        }
        out.truncate(limit);
        out
    }

    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Said up front, rather than undone by the read-only revert (A04-06).
        if self.read_only {
            return self.read_only_toast(cx);
        }
        let Some((id, r)) = self
            .find
            .as_ref()
            .and_then(|f| f.matches.get(f.current?).cloned())
        else {
            return;
        };
        // A clash is found, never replaced in: on to the next.
        if self.core.is_clash(id) {
            return self.step_find(true, window, cx);
        }
        let with = self.replace_field.read(cx).text.clone();
        let with = self
            .replacements(id, std::slice::from_ref(&r), &with, cx)
            .pop()
            .unwrap_or(with);
        self.core.checkpoint(EditKind::Other);
        self.replace_range(id, r.clone(), &with);
        // Keep "current" on the hit that followed the replaced one.
        if let Some(f) = &mut self.find {
            let next = f.current.map_or(0, |i| i + 1);
            f.current = f.matches.get(next).map(|_| next).or(f.current);
            let delta = with.len() as isize - r.len() as isize;
            for (b, m) in f.matches.iter_mut() {
                if *b == id && m.start >= r.end {
                    *m = (m.start as isize + delta) as usize..(m.end as isize + delta) as usize;
                }
            }
        }
        self.after_replace(window, cx);
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return self.read_only_toast(cx);
        }
        let Some(f) = &self.find else { return };
        if f.matches.is_empty() {
            return;
        }
        // The bar lists at most MAX_HITS; Replace All means every one (A04-04).
        let matches = if f.capped {
            let q = self.find_field.read(cx).text.clone();
            self.hits_of(&q, f.regex, usize::MAX)
        } else {
            f.matches.clone()
        };
        let matches: Vec<_> = matches
            .into_iter()
            .filter(|(id, _)| !self.core.is_clash(*id))
            .collect();
        if matches.is_empty() {
            return;
        }
        let with = self.replace_field.read(cx).text.clone();
        // Fill in every hit's groups before the text changes.
        let mut edits = vec![];
        for chunk in matches.chunk_by(|a, b| a.0 == b.0) {
            let hits: Vec<Range<usize>> = chunk.iter().map(|(_, r)| r.clone()).collect();
            let texts = self.replacements(chunk[0].0, &hits, &with, cx);
            edits.extend(hits.into_iter().zip(texts).map(|(r, s)| (chunk[0].0, r, s)));
        }
        self.core.checkpoint(EditKind::Other);
        for (id, r, s) in edits.into_iter().rev() {
            self.replace_range(id, r, &s);
        }
        self.after_replace(window, cx);
    }

    pub(super) fn on_find_event(
        &mut self,
        ev: &crate::input::TextFieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::input::TextFieldEvent as E;
        match ev {
            E::Changed => {
                self.refresh_find(true, cx);
                self.scroll_to_current(window, cx);
                cx.notify();
            }
            // next and previous match: held, they go on
            E::Submit => {
                crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
                self.step_find(true, window, cx)
            }
            E::ShiftSubmit => {
                crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
                self.step_find(false, window, cx)
            }
            E::Cancel => self.close_find(window, cx),
            _ => {}
        }
    }

    pub(super) fn find_box(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.find.as_ref()?;
        let n = f.matches.len();
        let more = if f.capped { "+" } else { "" };
        let counter = match f.current {
            _ if f.invalid => crate::settings::text("正则有误").to_string(),
            Some(i) if n > 0 => format!("{} / {n}{more}", i + 1),
            _ => "0 / 0".to_string(),
        };
        let (invalid, regex) = (f.invalid, f.regex);
        let replace = f.replace;
        // Tabs: the chosen one semibold in the accent over a 2pt accent bar.
        let tab = |id: &'static str, label: &'static str, active: bool, to_replace: bool| {
            crate::design::focus::touch_target_close(div())
                .id(id)
                .relative()
                .h_full()
                .flex()
                .items_center()
                .cursor_default()
                .text_size(px(15.))
                .text_color(if active {
                    crate::design::color::foreground()
                } else {
                    Theme::text_caption()
                })
                .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(!active, |d| d.hover(|s| s.text_color(Theme::text())))
                .child(label)
                .when(active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .rounded(px(1.))
                            .bg(crate::design::color::foreground()),
                    )
                })
                .on_click(cx.listener(move |e, _, window, cx| {
                    if let Some(f) = &mut e.find {
                        f.replace = to_replace;
                    }
                    let field = e.find_field.clone();
                    window.focus(&field.focus_handle(cx), cx);
                    cx.notify();
                }))
        };
        // The input: a small field.
        let input = |id: &'static str,
                     field: &Entity<TextField>,
                     suffix: Option<String>,
                     toggle: Option<AnyElement>| {
            let focused = field.read(cx).is_focused(window);
            Field::new(id)
                .sized(FieldSize::Sm)
                .focused(focused)
                .gap(px(8.))
                .child(field.clone())
                .children(suffix.map(|s| {
                    let color = if invalid {
                        Theme::danger()
                    } else {
                        Theme::text_caption()
                    };
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .line_height(px(20.))
                        .text_color(color)
                        .child(s)
                }))
                .children(toggle)
        };
        // `.*`: regular expressions, accent-filled while on.
        let regex_toggle = Button::ghost("find-regex")
            .sized(ButtonSize::Xs)
            .selected(regex)
            .mr(px(-6.))
            .w(px(24.))
            .font_weight(FontWeight::SEMIBOLD)
            .label(".*")
            .tip_label(crate::settings::text("正则表达式").into(), TipSide::Above)
            .on_click(cx.listener(|e, _, window, cx| e.toggle_regex(window, cx)))
            .into_any_element();
        let label = |s: &'static str| {
            div()
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(Theme::text())
                .child(s)
        };
        let enabled = n > 0;
        // Primary or outline, small; disabled with nothing found.
        let button = |id: &'static str, text: &'static str, primary: bool| {
            Button::new(
                id,
                if primary {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Outline
                },
            )
            .sized(ButtonSize::Sm)
            .min_w(px(BTN_W))
            .disabled(!enabled)
            .label(text)
        };
        let prev = button("find-prev", crate::settings::text("上一处"), false)
            .tip_label("Shift + Enter".into(), TipSide::Above)
            .on_click(cx.listener(|e, _, window, cx| e.step_find(false, window, cx)));
        let next = button("find-next", crate::settings::text("下一处"), false)
            .tip_label("Enter".into(), TipSide::Above)
            .on_click(cx.listener(|e, _, window, cx| e.step_find(true, window, cx)));
        let body = div()
            .px(px(20.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .child(
                div()
                    .mt(px(16.))
                    .flex()
                    .flex_col()
                    .when(replace, |d| d.child(label(crate::settings::text("查找"))))
                    .child(div().when(replace, |d| d.mt(px(6.))).child(input(
                        "find-field",
                        &self.find_field,
                        Some(counter),
                        Some(regex_toggle),
                    ))),
            )
            .when(replace, |d| {
                d.child(
                    div()
                        .mt(px(14.))
                        .flex()
                        .flex_col()
                        .child(label(crate::settings::text("替换为")))
                        .child(div().mt(px(6.)).child(input(
                            "replace-field",
                            &self.replace_field,
                            None,
                            None,
                        ))),
                )
            })
            .child(
                div()
                    .mt(px(20.))
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(8.))
                    .when(replace, |d| {
                        d.child(
                            button("find-replace-all", crate::settings::text("全部替换"), true)
                                .on_click(
                                    cx.listener(|e, _, window, cx| e.replace_all(window, cx)),
                                ),
                        )
                        .child(
                            button("find-replace", crate::settings::text("替换"), false).on_click(
                                cx.listener(|e, _, window, cx| e.replace_one(window, cx)),
                            ),
                        )
                    })
                    .child(prev)
                    .child(next),
            );
        // The popover.
        let width = f32::from(crate::window_frame::content(window).size.width);
        // Where the comments are icons beside the text, the box ends with the text: their column
        // is painted over the page, so nothing of the page's may stand in it.
        let right = if crate::delu_mobile::metrics::current_shape()
            == crate::delu_mobile::metrics::MarginShape::Gutter
        {
            (f32::from(self.page.viewport_bounds().right()) - self.text_column().1).max(16.)
        } else {
            16.
        };
        let room = width - 16. - right;
        let el = Popover::new("find-box")
            .absolute()
            .top(px(8.))
            .right(px(right))
            .min_w(px(BOX_W.min(room)))
            .max_w(px(room))
            .cursor(CursorStyle::Arrow)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(super::text::covers_caret(&self.caret_sink))
            .child(
                div()
                    .relative()
                    .h(px(44.))
                    .px(px(20.))
                    .flex()
                    .gap(px(24.))
                    .border_b_1()
                    .border_color(Theme::line_divider())
                    .child(tab(
                        "find-tab",
                        crate::settings::text("查找"),
                        !replace,
                        false,
                    ))
                    .child(tab(
                        "replace-tab",
                        crate::settings::text("替换"),
                        replace,
                        true,
                    ))
                    .child(
                        Button::ghost("find-close")
                            .sized(ButtonSize::Xs)
                            .icon("x")
                            .aria_label("Close find")
                            .absolute()
                            .top(px(10.))
                            .right(px(10.))
                            .on_click(cx.listener(|e, _, window, cx| e.close_find(window, cx))),
                    ),
            )
            .child(body);
        Some(el.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_HITS, compile, expand_all, find_in, find_re, first_body_hit, replace_in};
    use crate::model::*;

    fn re(q: &str) -> regex::Regex {
        compile(q).unwrap().unwrap()
    }

    #[test]
    fn regex_groups_fill_the_replacement() {
        let t = RichText::plain("2026-11-21 and 1999-01-02");
        let r = re(r"(\d{4})-(?P<m>\d\d)-(\d\d)");
        let hits = find_re(&t, &r, MAX_HITS);
        assert_eq!(hits, vec![0..10, 15..25]);
        assert_eq!(
            expand_all(&t.text, &r, &hits, "$3/${m}/$1 $$"),
            vec!["21/11/2026 $", "02/01/1999 $"]
        );
        // Only some of the hits (replace one): the others are skipped over.
        assert_eq!(expand_all(&t.text, &r, &hits[1..], "${m}"), vec!["01"]);
        // Case-insensitive like the plain search, `(?-i)` opts out.
        assert_eq!(
            find_re(&RichText::plain("Ab ab"), &re("ab"), 9),
            vec![0..2, 3..5]
        );
        assert_eq!(
            find_re(&RichText::plain("Ab ab"), &re("(?-i)ab"), 9),
            vec![3..5]
        );
    }

    #[test]
    fn bad_and_empty_patterns() {
        assert!(compile("(").is_err());
        assert!(compile("[a-").is_err());
        assert!(compile("").unwrap().is_none());
        // Empty matches are skipped and never loop.
        let t = RichText::plain("baaa\nb");
        assert!(find_re(&t, &re("^"), MAX_HITS).is_empty());
        assert!(find_re(&t, &re("$"), MAX_HITS).is_empty());
        assert_eq!(find_re(&t, &re("a*"), MAX_HITS), vec![1..4]);
        // `^` and `$` see the line breaks of a code block, never another block.
        assert_eq!(find_re(&t, &re("^b"), MAX_HITS), vec![0..1, 5..6]);
        // The cap.
        assert_eq!(
            find_re(&RichText::plain("x".repeat(50)), &re("x"), 7).len(),
            7
        );
    }

    #[test]
    fn regex_skips_inline_objects_and_keeps_styles() {
        let mut t = RichText::default();
        let bold = Marks {
            bold: true,
            ..Default::default()
        };
        t.push("foo", bold.clone());
        t.push("bar ", Marks::default());
        t.push(
            "\u{fffc}",
            Marks {
                inline: Some(Inline {
                    kind: InlineKind::Other { tag: "x".into() },
                    xml: "<x/>".into(),
                }),
                ..Default::default()
            },
        );
        t.push("baz", Marks::default());
        let r = re(r"(fo+)(bar)|.\w+");
        let hits = find_re(&t, &r, MAX_HITS);
        assert_eq!(hits, vec![0..6], "a hit over the inline object is dropped");
        let with = expand_all(&t.text, &r, &hits, "$2$1");
        // Across bold and plain: the replacement takes the first run's style.
        replace_in(&mut t, hits[0].clone(), &with[0], false);
        assert!(t.text.starts_with("barfoo "));
        assert_eq!(t.slice(0..6).runs.len(), 1);
        assert!(t.slice(0..6).runs[0].marks.bold);
        assert!(!t.slice(6..7).runs[0].marks.bold);
        // The title stays plain.
        replace_in(&mut t, 0..3, "x", true);
        assert!(!t.slice(0..1).runs[0].marks.bold);
    }

    #[test]
    fn find_ignores_case_and_inline_objects() {
        let mut t = RichText::plain("Hello hello ");
        t.push(
            "\u{fffc}",
            Marks {
                inline: Some(Inline {
                    kind: InlineKind::Other { tag: "x".into() },
                    xml: "<x/>".into(),
                }),
                ..Default::default()
            },
        );
        t.push("中文中文", Marks::default());
        assert_eq!(find_in(&t, "HELLO"), vec![0..5, 6..11]);
        assert_eq!(find_in(&t, "中文"), vec![15..21, 21..27]);
        assert!(find_in(&t, "\u{fffc}").is_empty());
        assert_eq!(find_in(&RichText::plain("aaa"), "aa"), vec![0..2]);
    }

    #[test]
    fn body_hit_skips_the_title_and_reads_inside_folds() {
        let doc = crate::docxml::parse("<title>Apple notes</title>\n<h2 folded=\"true\">Fold</h2>\n<p>hidden APPLE</p>\n<h2>Open</h2>\n<p>a <b>red</b> Apple, an apple</p>\n").unwrap();
        let core = crate::editor::core::Core::new(doc);
        let (id, r) = first_body_hit(&core, "red apple").unwrap();
        assert_eq!(&core.text_of(id).unwrap().text[r], "red Apple");
        assert_eq!(core.text_of(id).unwrap().text, "a red Apple, an apple");
        // Only the title holds it: no body hit. A folded section is read, to open on the hit.
        assert!(first_body_hit(&core, "notes").is_none());
        let (id, _) = first_body_hit(&core, "hidden").unwrap();
        assert!(core.is_hidden(id));
        assert!(first_body_hit(&core, "").is_none());
    }
}
