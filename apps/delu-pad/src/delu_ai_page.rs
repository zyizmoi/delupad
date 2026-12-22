//! What Settings › Delu AI draws below the providers: the three rows with their pictures,
//! the daily bar, the folders and the single switches (design/mockup-ai-connections.html). The rules they follow are in [`crate::delu_ai_rows`].

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Div, Entity, FocusHandle, Focusable as _, FontWeight, IntoElement,
    ParentElement, SharedString, Styled, Subscription, canvas, div, fill, point, px, relative,
    size,
};

use crate::app::Workspace;
use crate::delu_ai_rows::{AgreeRow, SimilarRow, agree_row, set_agree};
use crate::delu_consent::{Action, Row};
use crate::delu_sync::EmbedPhase;
use crate::delu_sync::link::Wait;
use crate::delu_theme::{Token, color};
use crate::input::{TextField, TextFieldEvent};
use crate::settings::{Preferences, switch_labeled};

const ASK_TITLE: &str = "Ask questions about my writing";
pub(crate) const SIMILAR_TITLE: &str = "Find similar notes";
const AGREE_TITLE: &str = "Spot where notes agree or disagree";
const SIMILAR_DOES: &str = "Finds notes on the same subject, on this device without AI.";
const AGREE_DOES: &str = "Delu compares similar notes and says whether they agree.";
/// The row on while comparing is off under More: what still runs, before where the rest is.
const READS_STILL: &str = "Delu checks the paragraph you write.";
const NEEDS_SIMILAR: &str = "Turn on Find similar notes first.";
const NEEDS_AGREE: &str = "Turn on Spot where notes agree or disagree first.";
const NEEDS_AI: &str = "Needs an AI.";

/// The folder-name field of the folders list, created on first draw.
struct FolderUi {
    field: Entity<TextField>,
    adding: bool,
    /// The keys go to "Add folder" on the next draw: what had them is gone.
    refocus: bool,
    _subs: Vec<Subscription>,
}

impl gpui::Global for FolderUi {}

fn ensure_folder_ui(cx: &mut Context<Workspace>) {
    if cx.has_global::<FolderUi>() {
        return;
    }
    let field = cx.new(|cx| {
        let mut f = TextField::new("Folder name, e.g. Journal", cx);
        f.size = 12.5;
        f
    });
    let subs = vec![
        cx.subscribe(&field, |w, f, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Submit => {
                let name = f.read(cx).text.clone();
                w.add_skipped_folder(&name, cx);
            }
            TextFieldEvent::Cancel => {
                let ui = cx.global_mut::<FolderUi>();
                ui.adding = false;
                ui.refocus = true;
                cx.notify();
            }
            _ => {}
        }),
    ];
    cx.set_global(FolderUi {
        field,
        adding: false,
        refocus: false,
        _subs: subs,
    });
}

/// What the rows need to know about the window they are drawn in.
#[derive(Clone)]
pub(crate) struct PageShape {
    /// A provider is in use.
    pub(crate) ai: bool,
    /// Phone widths: the picture goes on top, the sentence under the title.
    pub(crate) compact: bool,
    /// Below 900 px the picture column narrows.
    pub(crate) narrow: bool,
    /// Just above the provider list: Set up puts the keys there and moves on to the first one.
    pub(crate) providers: FocusHandle,
}

fn touch() -> bool {
    crate::delu_mobile::touch_targets()
}

fn radius() -> f32 {
    if touch() { 10. } else { 6. }
}

/// A button on this page: "Add key"'s face, in the tab order.
fn action(id: &'static str, label: &'static str) -> crate::design::focus::Focusable {
    let face = crate::delu_settings::page_button(id, label).debug_selector(move || id.to_owned());
    crate::design::focus::focusable(face, radius()).report_bounds()
}

/// Whether a left-out folder name is a folder this library has: a saved Journal in a
/// library with no Journal folder is not listed. The saved list itself is untouched, so
/// another library that does have the folder still shows it.
fn folder_left_out_present(name: &str, rels: &[String]) -> bool {
    let prefix = format!("{name}/");
    rels.iter().any(|r| r == name || r.starts_with(&prefix))
}

/// A group's caption over its hairline.
pub(crate) fn group_head(title: &'static str) -> Div {
    div()
        .debug_selector(move || title.to_owned())
        .pb(px(6.))
        .border_b_1()
        .border_color(color(Token::Rule))
        .text_size(px(if touch() { 13. } else { 12.5 }))
        .line_height(px(17.5))
        .font_weight(FontWeight(650.))
        .text_color(color(Token::Ink3))
        .child(title)
}

/// One sentence under a title, findable by its own words.
fn sentence(text: String) -> Div {
    let words = text.clone();
    div()
        .debug_selector(move || words)
        .mt(px(3.))
        .text_size(px(if touch() { 13.5 } else { 12.5 }))
        .line_height(px(if touch() { 19.5 } else { 18. }))
        .text_color(color(Token::Ink3))
        .child(text)
}

fn sign(word: &'static str) -> Div {
    div()
        .debug_selector(move || word.to_owned())
        .flex_none()
        .px(px(9.))
        .py(px(2.))
        .rounded_full()
        .border_1()
        .border_color(color(Token::Rule2))
        .bg(color(Token::Paper))
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(11.))
        .line_height(px(15.))
        .whitespace_nowrap()
        .text_color(color(Token::Ink3))
        .child(word)
}

/// The picture tile: what the feature leaves behind.
fn tile(id: &'static str) -> Div {
    div()
        .debug_selector(move || id.to_owned())
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(4.))
        .min_h(px(64.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(color(Token::Rule2))
        .bg(color(Token::Well))
        .text_size(px(12.))
        .text_color(color(Token::Ink2))
}

fn prose() -> Div {
    div()
        .font_family(crate::theme::PROSE_FONT)
        .text_size(px(14.5))
        .line_height(px(20.))
        .text_color(color(Token::Ink2))
}

fn mono_line(text: &'static str) -> Div {
    div()
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(10.5))
        .line_height(px(15.))
        .text_color(color(Token::Ink3))
        .child(text)
}

/// "Rent rises because landlords can.", the last clause under the question's dashed line.
fn marked_sentence(marked: bool) -> Div {
    if !marked {
        return prose().child("Rent rises because landlords can.");
    }
    let line = crate::delu_reader::kinds::style(delu_annot::Kind::Contradiction)
        .hue()
        .line;
    // Dashes are painted: a dashed border on a short word breaks into crumbs.
    let under = move |words: &'static str| {
        let dashes = canvas(
            |_, _, _| {},
            move |b, (), window, _| {
                let mut x = b.left();
                while x < b.right() {
                    let w = px(5.).min(b.right() - x);
                    let at = point(x, b.bottom() - px(2.));
                    window.paint_quad(fill(gpui::Bounds::new(at, size(w, px(2.))), line));
                    x += px(8.);
                }
            },
        );
        div()
            .relative()
            .child(words)
            .child(dashes.absolute().inset_0())
    };
    // In pieces, so the sentence wraps and each piece keeps its underline.
    prose()
        .flex()
        .flex_wrap()
        .child("Rent\u{a0}")
        .child("rises\u{a0}")
        .child(under("because\u{a0}"))
        .child(div().flex().child(under("landlords can")).child("."))
}

/// Two note titles joined by a dotted line, the Graph's mark for similar notes. One above
/// the other: side by side they don't fit the tile.
fn two_notes() -> Div {
    let dots = canvas(
        |_, _, _| {},
        |b, (), window, _| {
            let mut y = b.top() + px(1.5);
            while y + px(2.5) <= b.bottom() {
                let at = point(b.left(), y);
                let dot = gpui::Bounds::new(at, size(px(2.5), px(2.5)));
                window.paint_quad(fill(dot, color(Token::Rule3)).corner_radii(px(1.25)));
                y += px(5.);
            }
        },
    )
    .w(px(2.5))
    .h(px(15.))
    .ml(px(12.));
    let title = |id: &'static str, words: &'static str| {
        div()
            .debug_selector(move || id.to_owned())
            .whitespace_nowrap()
            .font_weight(FontWeight(600.))
            .child(words)
    };
    div()
        .flex()
        .flex_col()
        .items_start()
        .child(title("reader-pic-note-a", "Parking reform"))
        .child(dots)
        .child(title("reader-pic-note-b", "Flat hunt"))
}

/// A pill-shaped track filled to `part` of its width.
pub(crate) fn bar(id: &'static str, part: f32) -> Div {
    div()
        .debug_selector(move || id.to_owned())
        .w_full()
        .h(px(8.))
        .rounded_full()
        .border_1()
        .border_color(color(Token::Rule2))
        .bg(color(Token::Paper3))
        .overflow_hidden()
        .child(
            div()
                .debug_selector(move || format!("{id}-fill"))
                .h_full()
                .w(relative(part.clamp(0., 1.)))
                .bg(color(Token::Ink)),
        )
}

/// One row: picture, title and sentence, then the control over its sign. On a phone the
/// picture is on top, the control beside the title and the sentence across the full width.
fn do_row(
    id: &'static str,
    shape: &PageShape,
    picture: Div,
    title: &'static str,
    says: String,
    control: AnyElement,
    signed: Option<&'static str>,
) -> Div {
    let name = title;
    let title = div()
        .text_size(px(15.))
        .line_height(px(20.))
        .font_weight(FontWeight::BOLD)
        .text_color(color(Token::Ink))
        .child(title);
    let right = div()
        .flex()
        .flex_col()
        .flex_none()
        .items_end()
        .gap(px(8.))
        .child(control)
        .children(signed.map(sign));
    let row = div()
        // a button that says only "Set up" or "Retry" is called by the row too
        .a11y_field(name)
        .debug_selector(move || id.to_owned())
        .w_full()
        .border_b_1()
        .border_color(color(Token::Rule));
    if shape.compact {
        row.flex()
            .flex_col()
            .gap(px(4.))
            .py(px(14.))
            .child(picture.mb(px(8.)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(title.flex_1().min_w_0())
                    .child(right),
            )
            .child(sentence(says))
    } else {
        row.flex()
            .items_center()
            .gap(px(18.))
            .py(px(16.))
            .child(
                picture
                    .flex_none()
                    .w(px(if shape.narrow { 120. } else { 150. })),
            )
            .child(div().flex_1().min_w_0().child(title).child(sentence(says)))
            .child(right)
    }
}

/// The switch of a row, or of a single feature. A held one keeps its place at 45%.
fn row_switch(
    id: &'static str,
    label: &'static str,
    on: bool,
    held: bool,
    press: impl Fn(&mut Workspace, &mut Context<Workspace>) + 'static,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let mut s = switch_labeled(id, on, label).disabled(held);
    if !held {
        s = s.on_click(cx.listener(move |w, _, _, cx| press(w, cx)));
    }
    div()
        .flex_none()
        .when(held, |d| d.opacity(0.45))
        .child(s)
        .into_any_element()
}

/// "Set up": up to the providers on this page, the keys on the first one.
fn set_up(id: &'static str, shape: &PageShape, cx: &mut Context<Workspace>) -> AnyElement {
    let top = shape.providers.clone();
    action(id, "Set up")
        .on_click(cx.listener(move |_, _, window, cx| {
            window.focus(&top, cx);
            window.focus_next(cx);
            crate::design::focus::show(window);
            cx.notify();
        }))
        .into_any_element()
}

impl Workspace {
    /// Adds a folder to the skipped list and closes the field.
    fn add_skipped_folder(&mut self, typed: &str, cx: &mut Context<Self>) {
        let name = typed.trim().trim_matches('/').to_owned();
        if !name.is_empty() {
            self.set_pref(
                |p| {
                    if !p.graph.ignore_folders.iter().any(|x| x == &name) {
                        p.graph.ignore_folders.push(name);
                    }
                },
                cx,
            );
        }
        if cx.has_global::<FolderUi>() {
            let ui = cx.global_mut::<FolderUi>();
            ui.adding = false;
            ui.refocus = true;
            let field = ui.field.clone();
            field.update(cx, |f, cx| f.set_text("", cx));
        }
        cx.notify();
    }

    /// "What Delu does": the three rows.
    pub(crate) fn ai_rows(&self, shape: &PageShape, cx: &mut Context<Self>) -> AnyElement {
        // Look once for the files, so the row says what is true about them.
        if self.sync.similar_files == crate::delu_sync::SimilarFiles::Unchecked {
            let ws = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                let _ = ws.update(cx, |w, cx| w.similar_check(cx));
            })
            .detach();
        }
        let p = crate::settings::prefs();
        let similar = self.similar_facts().row();
        let agree = agree_row(shape.ai, similar, &p);
        div()
            .flex()
            .flex_col()
            .child(group_head("What Delu does"))
            .child(self.ask_row(&p, shape, cx))
            .child(self.similar_row_view(similar, agree, shape, cx))
            .child(self.agree_row_view(agree, shape, cx))
            .into_any_element()
    }

    fn ask_row(&self, p: &Preferences, shape: &PageShape, cx: &mut Context<Self>) -> AnyElement {
        // Before the yes nothing that needs the AI is on, and the switch asks for it.
        let held = shape.ai && crate::delu_consent::live_held(cx);
        let on = !held && p.reader.questions_enabled;
        let picture = tile("reader-pic-ask")
            .child(marked_sentence(!shape.ai || on))
            .when(shape.ai && on, |d| {
                d.child(
                    div()
                        .font_weight(FontWeight(650.))
                        .text_size(px(12.5))
                        .text_color(color(Token::Ink))
                        .child("Who carries the cost?"),
                )
            })
            .when(!shape.ai, |d| d.opacity(0.55));
        let (says, control) = if shape.ai {
            (
                "Delu underlines and asks about the paragraph you just wrote. It never writes.",
                row_switch(
                    "reader-ask",
                    ASK_TITLE,
                    on,
                    false,
                    move |w, cx| {
                        if held {
                            crate::delu_consent::request(Action::TurnOn(Row::Ask), cx);
                        } else {
                            w.set_pref(|p| p.reader.questions_enabled = !on, cx);
                        }
                    },
                    cx,
                ),
            )
        } else {
            (NEEDS_AI, set_up("reader-ask-setup", shape, cx))
        };
        do_row(
            "reader-row-ask",
            shape,
            picture,
            ASK_TITLE,
            says.to_owned(),
            control,
            // with no AI, Set up is the one thing the row says
            shape.ai.then_some("Your AI"),
        )
        .into_any_element()
    }

    fn similar_row_view(
        &self,
        row: SimilarRow,
        agree: AgreeRow,
        shape: &PageShape,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let retry = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            action(id, label)
                .on_click(cx.listener(|w, _, _, cx| w.set_similar_row(true, cx)))
                .into_any_element()
        };
        let received = self.sync.embed_received;
        let total = self
            .sync
            .embed_total
            .unwrap_or_else(crate::delu_sync::embed::total_bytes);
        let base = tile("reader-pic-similar").overflow_hidden();
        let picture = match row {
            SimilarRow::Fetching => base.child(bar(
                "reader-similar-bar",
                (received as f64 / total.max(1) as f64) as f32,
            )),
            SimilarRow::Waiting | SimilarRow::Held(Wait::Wifi) => {
                base.items_start()
                    .child(retry("reader-similar-download", "Download now", cx))
            }
            SimilarRow::Held(Wait::Connection) => base.child(mono_line("links only")),
            SimilarRow::Failed => {
                base.items_start()
                    .child(retry("reader-similar-retry", "Try again", cx))
            }
            SimilarRow::Off { .. } | SimilarRow::Desktop => base.child(mono_line("links only")),
            SimilarRow::On { .. } => base.child(two_notes()),
        };
        let agreeing = matches!(agree, AgreeRow::Set { on: true });
        let tail = if agreeing {
            ""
        } else {
            " To see whether they agree, use the option below."
        };
        let says = match row {
            SimilarRow::Desktop => {
                format!("{SIMILAR_DOES} Only in the desktop app and on Android.")
            }
            SimilarRow::Fetching | SimilarRow::Held(Wait::Connection) => self
                .download_line()
                .map(|(line, _)| line)
                .unwrap_or_default(),
            SimilarRow::Failed => match &self.sync.embed {
                EmbedPhase::Failed(e) => crate::delu_sync::embed::failed_copy(e),
                _ => format!("{SIMILAR_DOES}{tail}"),
            },
            SimilarRow::Waiting => format!("{SIMILAR_DOES} One 30 MB download.{tail}"),
            SimilarRow::Held(Wait::Wifi) => {
                "Downloads 30 MB when you\u{2019}re on Wi-Fi.".to_owned()
            }
            SimilarRow::Off { download } | SimilarRow::On { download } => {
                let once = if download { " One 30 MB download." } else { "" };
                format!("{SIMILAR_DOES}{once}{tail}")
            }
        };
        let on = row.on();
        let control = row_switch(
            "reader-similar",
            SIMILAR_TITLE,
            on,
            row == SimilarRow::Desktop,
            move |w, cx| w.set_similar_row(!on, cx),
            cx,
        );
        do_row(
            "reader-row-similar",
            shape,
            picture,
            SIMILAR_TITLE,
            says,
            control,
            Some("This device"),
        )
        .into_any_element()
    }

    fn agree_row_view(
        &self,
        row: AgreeRow,
        shape: &PageShape,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Before the yes the switch stands off, and pressing it asks.
        let unasked = row != AgreeRow::NoAi && crate::delu_consent::live_held(cx);
        let row = match row {
            AgreeRow::Set { .. } if unasked => AgreeRow::Set { on: false },
            AgreeRow::NeedsSimilar { .. } if unasked => AgreeRow::NeedsSimilar { on: false },
            row => row,
        };
        let reading_only = row == (AgreeRow::Set { on: true })
            && !crate::settings::prefs().graph.ai_relations_on();
        let both = !reading_only && matches!(row, AgreeRow::NoAi | AgreeRow::Set { on: true });
        let picture = tile("reader-pic-agree")
            .child(prose().child("\u{201c}Talent is a rumour.\u{201d}"))
            .when(both, |d| {
                d.child(mono_line(
                    "\u{2260} \u{201c}Talent shows in the work.\u{201d}",
                ))
            })
            .when(row == AgreeRow::NoAi, |d| d.opacity(0.55));
        let switch = |on: bool, held: bool, cx: &mut Context<Self>| {
            row_switch(
                "reader-agree",
                AGREE_TITLE,
                on,
                held,
                move |w, cx| {
                    if unasked {
                        crate::delu_consent::request(Action::TurnOn(Row::Agree), cx);
                    } else {
                        w.set_pref(|p| set_agree(p, !on), cx);
                    }
                },
                cx,
            )
        };
        let (says, control) = match row {
            AgreeRow::NoAi => (
                format!("{AGREE_DOES} {NEEDS_AI}"),
                set_up("reader-agree-setup", shape, cx),
            ),
            AgreeRow::NeedsSimilar { on } => (NEEDS_SIMILAR.to_owned(), switch(on, true, cx)),
            AgreeRow::Set { on } if reading_only => (
                format!(
                    "{READS_STILL} {}.",
                    crate::delu_reader::state::say::COMPARE_OFF
                ),
                switch(on, false, cx),
            ),
            AgreeRow::Set { on } => (format!("{AGREE_DOES} Uses your AI."), switch(on, false, cx)),
        };
        do_row(
            "reader-row-agree",
            shape,
            picture,
            AGREE_TITLE,
            says,
            control,
            shape.ai.then_some("Your AI"),
        )
        .when(matches!(row, AgreeRow::NeedsSimilar { .. }), |d| {
            d.opacity(0.55)
        })
        .into_any_element()
    }

    /// The single switches under More: what each row is made of.
    pub(crate) fn single_features(&self, ai: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = crate::settings::prefs();
        let similar = self.similar_facts().row().on();
        let no_similar = (!similar).then_some(NEEDS_SIMILAR);
        let compare_why = (!ai)
            .then_some(NEEDS_AI)
            .or(no_similar)
            .or((!p.reader.tensions_row).then_some(NEEDS_AGREE));
        let line = |id: &'static str,
                    title: &'static str,
                    why: Option<&'static str>,
                    first: bool,
                    on: bool,
                    press: fn(&mut Preferences),
                    cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_h(px(if touch() { 48. } else { 36. }))
                .text_size(px(if touch() { 15. } else { 13. }))
                .when(!first, |d| d.border_t_1().border_color(color(Token::Rule)))
                .child(div().flex_1().min_w_0().child(title).children(why.map(|w| {
                    div()
                        .debug_selector(move || w.to_owned())
                        .text_size(px(12.))
                        .line_height(px(17.))
                        .text_color(color(Token::Ink3))
                        .child(w)
                })))
                .child(row_switch(
                    id,
                    title,
                    on,
                    why.is_some(),
                    move |w, cx| w.set_pref(press, cx),
                    cx,
                ))
        };
        div()
            .flex()
            .flex_col()
            .child(group_head("Single features"))
            .child(line(
                "reader-similar-topic",
                "Similar topic",
                no_similar,
                true,
                p.graph.similar,
                |p| p.graph.similar = !p.graph.similar,
                cx,
            ))
            .child(line(
                "reader-same-question",
                "Same question",
                no_similar,
                false,
                p.graph.same_question,
                |p| p.graph.same_question = !p.graph.same_question,
                cx,
            ))
            .child(line(
                "reader-compare",
                "Compare similar notes",
                compare_why,
                false,
                p.graph.ai_relations_on(),
                |p| p.graph.set_ai_relations(!p.graph.ai_relations_on()),
                cx,
            ))
            .into_any_element()
    }

    /// The folders Delu skips (§4.2), as chips, with what skipping stops. Phone widths take the
    /// design's shorter line.
    pub(crate) fn skipped_folders(
        &self,
        compact: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        ensure_folder_ui(cx);
        let folders = crate::settings::prefs().graph.ignore_folders;
        let (field, adding) = {
            let ui = cx.global::<FolderUi>();
            (ui.field.clone(), ui.adding)
        };
        let mut chips = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .pt(px(12.))
            .pb(px(4.));
        let rels: Vec<String> = self.entries.iter().map(|e| e.meta.rel.clone()).collect();
        let shown: Vec<String> = folders
            .into_iter()
            .filter(|f| folder_left_out_present(f, &rels))
            .collect();
        let last = shown.len().saturating_sub(1);
        for (i, folder) in shown.into_iter().enumerate() {
            let name = folder.clone();
            let remove = crate::design::focus::control(
                div()
                    .id(SharedString::from(format!("reader-folder-remove-{i}")))
                    .debug_selector(move || format!("reader-folder-remove-{i}"))
                    .flex_none()
                    .size(px(if touch() { 44. } else { 18. }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .text_color(color(Token::Ink3))
                    .hover(|s| s.text_color(color(Token::Ink)))
                    .child("\u{00d7}"),
                9.,
                false,
                false,
                true,
                window,
                cx,
            )
            .role(gpui::Role::Button)
            .aria_label(format!("Remove {folder}"))
            .on_click(cx.listener(move |w, _, _, cx| {
                // The last chip's × goes with it; the others' place takes the next one.
                if i == last {
                    cx.global_mut::<FolderUi>().refocus = true;
                }
                w.set_pref(|p| p.graph.ignore_folders.retain(|x| x != &name), cx)
            }));
            chips = chips.child(
                div()
                    .debug_selector(move || format!("reader-folder-{i}"))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    // a 44 pt target on touch, as the buttons beside it
                    .min_h(px(if touch() { 44. } else { 26. }))
                    .pl(px(if touch() { 14. } else { 10. }))
                    .pr(px(if touch() { 0. } else { 4. }))
                    .rounded_full()
                    .border_1()
                    .border_color(color(Token::Rule2))
                    .bg(color(Token::Paper3))
                    .text_size(px(12.))
                    .font_weight(FontWeight(600.))
                    .text_color(color(Token::Ink2))
                    .child(folder)
                    .child(remove),
            );
        }
        chips = if adding {
            chips
                .child(crate::delu_sync::ui::field(
                    "reader-folder-field",
                    &field,
                    180.,
                ))
                .child(action("reader-folder-confirm", "Add").on_click(cx.listener(
                    move |w, _, _, cx| {
                        let typed = cx.global::<FolderUi>().field.read(cx).text.clone();
                        w.add_skipped_folder(&typed, cx);
                    },
                )))
        } else {
            let add = crate::design::focus::control(
                crate::delu_settings::page_button("reader-folder-add", "Add folder")
                    .debug_selector(|| "reader-folder-add".into()),
                radius(),
                true,
                false,
                true,
                window,
                cx,
            )
            .on_click(cx.listener(|_, _, window, cx| {
                ensure_folder_ui(cx);
                cx.global_mut::<FolderUi>().adding = true;
                let f = cx.global::<FolderUi>().field.clone();
                window.focus(&f.read(cx).focus_handle(cx), cx);
                cx.notify();
            }));
            // Where the keys go once the field shuts or the last folder is taken off.
            if std::mem::take(&mut cx.global_mut::<FolderUi>().refocus) {
                let handle = crate::design::focus::handle(&"reader-folder-add".into(), window, cx);
                window.focus(&handle, cx);
            }
            chips.child(add)
        };
        let line = if compact {
            "Delu never reads a note in these folders by itself. Pressing Check me inside one \
             still works for that note."
        } else {
            "Delu never reads a note in these folders by itself: no questions while you write, \
             no similar notes, no quotes from them in a check of another note. Pressing Check me \
             inside one still works for that note."
        };
        div()
            .flex()
            .flex_col()
            .child(group_head("Folders Delu skips"))
            .child(chips)
            .child(
                div()
                    .debug_selector(move || line.to_owned())
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(color(Token::Ink3))
                    .child(line),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::folder_left_out_present;

    #[test]
    fn a_left_out_folder_the_library_lacks_is_not_present() {
        let rels = ["Essays", "Essays/Parking", "Ideas"].map(str::to_owned);
        assert!(!folder_left_out_present("Journal", &rels));
        assert!(folder_left_out_present("Essays", &rels));
        assert!(folder_left_out_present("Ideas", &rels));
        assert!(!folder_left_out_present("Essay", &rels), "no prefix hits");
        assert!(!folder_left_out_present("Journal", &[]));
    }
}
