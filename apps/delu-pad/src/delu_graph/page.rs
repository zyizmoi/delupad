//! The "Connections and graph" page of Settings (connections-settings spec §5–§6):
//! status as state, one master switch for notes about the same thing with the
//! download offered in place, suggested relations demoted to plain words, and a
//! legend preview of the line styles the switches buy.

use gpui::Focusable as _;
use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, Context, Hsla, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Subscription, canvas, div, fill, point, px, size,
};

use crate::app::Workspace;
use crate::delu_sync::EmbedPhase;
use crate::input::{TextField, TextFieldEvent};
use crate::settings::{button, desc, group, prefs, row, row_off, switch};

/// The folder-name field of "Folders left out", created on first draw.
struct FolderUi {
    field: gpui::Entity<TextField>,
    adding: bool,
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
                let name = f.read(cx).text.trim().trim_matches('/').to_owned();
                if !name.is_empty() {
                    w.set_pref(
                        |p| {
                            if !p.graph.ignore_folders.iter().any(|x| x == &name) {
                                p.graph.ignore_folders.push(name);
                            }
                        },
                        cx,
                    );
                }
                f.update(cx, |f, cx| f.set_text("", cx));
                cx.global_mut::<FolderUi>().adding = false;
                cx.notify();
            }
            TextFieldEvent::Cancel => {
                cx.global_mut::<FolderUi>().adding = false;
                cx.notify();
            }
            _ => {}
        }),
    ];
    cx.set_global(FolderUi {
        field,
        adding: false,
        _subs: subs,
    });
}

/// One legend line sample: 0 dotted, 1 solid, 2 double (plum), 3 dashed.
fn legend_line(kind: u8, color: Hsla) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let w = f32::from(b.size.width);
            let y = |dy: f32| b.origin.y + px(dy);
            let mut rect = |x: f32, dy: f32, rw: f32, rh: f32| {
                window.paint_quad(fill(
                    Bounds::new(point(b.origin.x + px(x), y(dy)), size(px(rw), px(rh))),
                    color,
                ));
            };
            match kind {
                0 => {
                    let mut x = 0.0;
                    while x + 2.0 <= w {
                        rect(x, 3.0, 2.0, 2.0);
                        x += 5.0;
                    }
                }
                2 => {
                    rect(0.0, 1.5, w, 1.5);
                    rect(0.0, 5.0, w, 1.5);
                }
                3 => {
                    let mut x = 0.0;
                    while x + 5.0 <= w {
                        rect(x, 3.0, 5.0, 1.5);
                        x += 8.0;
                    }
                }
                _ => rect(0.0, 3.0, w, 1.5),
            }
        },
    )
    .flex_none()
    .w(px(44.))
    .h(px(8.))
    .into_any_element()
}

/// The master switch's one-line status while search is on, from the model
/// phase. The Off arm is the honest pair (items 15/38): armed (the
/// Download tap happened this session) reads as downloading, never as
/// "tap Download" over a control row with no Download button; unarmed
/// reads as not downloaded, beside the button that starts it.
fn master_status(
    phase: &EmbedPhase,
    armed: bool,
    host: &str,
    pct: Option<u8>,
    verifying: bool,
) -> String {
    match phase {
        EmbedPhase::Ready => {
            if host.is_empty() {
                "Ready. Search works on this device.".to_owned()
            } else {
                format!(
                    "Ready. Search works on this device. Matched passages can go with a Delu read to {host}."
                )
            }
        }
        EmbedPhase::Downloading => match pct {
            Some(pc) if verifying => {
                format!("Checking the model on this device\u{2026} {pc}%")
            }
            Some(pc) => format!("Downloading from huggingface.co\u{2026} {pc}%"),
            None => "Downloading from huggingface.co\u{2026}".to_owned(),
        },
        EmbedPhase::Verifying => "Checking the model on this device\u{2026}".to_owned(),
        EmbedPhase::Loading => "Loading the model on this device\u{2026}".to_owned(),
        EmbedPhase::Failed(e) => crate::delu_sync::embed::failed_copy(e),
        EmbedPhase::Off if armed => "Downloading from huggingface.co\u{2026}".to_owned(),
        EmbedPhase::Off => {
            "The search model is not downloaded yet. Tap Download to start (30 MB, once)."
                .to_owned()
        }
    }
}

/// The page's state line: whether automatic relation checks go ahead, and if not, why.
fn checks_status(held: &str) -> String {
    match held {
        "" => "Ready".to_owned(),
        "off" => "Delu's automatic checks are off".to_owned(),
        h if h == crate::delu_reader::state::say::PERMISSION => h.to_owned(),
        h => format!("Paused: {h}"),
    }
}

/// Whether a "Folders left out" name is a folder this library actually
/// has (item 16): a saved Journal/ in a library with no Journal folder
/// is not listed there. The saved list itself is untouched, so another
/// library that does have the folder still shows it.
fn folder_left_out_present(name: &str, rels: &[String]) -> bool {
    let prefix = format!("{name}/");
    rels.iter().any(|r| r == name || r.starts_with(&prefix))
}

impl Workspace {
    /// The page's rows, from the saved preferences and the model's status.
    pub(crate) fn graph_page(&self, cx: &mut Context<Self>) -> AnyElement {
        ensure_folder_ui(cx);
        let p = prefs().graph;
        let capability = crate::delu_sync::capability::meaning_search(self);
        let ready = capability == crate::delu_sync::capability::MeaningSearch::Ready;
        let desktop_only = capability == crate::delu_sync::capability::MeaningSearch::DesktopOnly;
        let meaning_on = crate::delu_sync::prefs::get().meaning_search;
        let armed = self.sync.embed_armed;
        let phase = self.sync.embed.clone();
        // Detail rows live only once the model is usable here: downloaded
        // and loaded, or armed (the demo's hashing stand-in counts only
        // after the tap, so master and details never disagree).
        let usable = ready && (armed || phase == EmbedPhase::Ready);
        let waiting_download = meaning_on && !usable && !desktop_only;
        let st = self.graph.read(cx).status();
        let (calls, cost) = self.graph.read(cx).library_estimate();

        let counter = |id: &'static str,
                       n: String,
                       held: bool,
                       minus: fn(&mut crate::settings::Preferences),
                       plus: fn(&mut crate::settings::Preferences),
                       cx: &mut Context<Self>| {
            let less = button(format!("{id}-minus"), "\u{2212}");
            let more = button(format!("{id}-plus"), "+");
            let less = if held {
                less
            } else {
                less.on_click(cx.listener(move |w, _, _, cx| w.set_pref(minus, cx)))
            };
            let more = if held {
                more
            } else {
                more.on_click(cx.listener(move |w, _, _, cx| w.set_pref(plus, cx)))
            };
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(less)
                .child(div().min_w(px(20.)).flex().justify_center().child(n))
                .child(more)
        };

        // State as one line under the heading, never a settings row.
        let areas = if st.areas > 0 {
            format!(" \u{b7} {} areas", st.areas)
        } else {
            String::new()
        };
        let state_head = if waiting_download {
            "Waiting for one download".to_owned()
        } else {
            checks_status(st.held)
        };
        let state_line = format!(
            "{state_head} \u{b7} {}{areas} \u{b7} {} proposed{}",
            crate::plural::counted(st.notes, "note"),
            st.proposed,
            if st.stale {
                " \u{b7} an update is waiting"
            } else {
                ""
            }
        );

        // The master's one-line status, from the download phase.
        let reader = crate::settings::prefs().reader;
        let host = if reader.provider.is_remote() {
            reader.provider.host().to_owned()
        } else {
            String::new()
        };
        let pct =
            crate::delu_sync::embed::percent_of(self.sync.embed_received, self.sync.embed_total);
        let master_desc: String = if desktop_only {
            "Notes that mean something similar, and questions you asked twice. Only in the desktop app and on Android.".to_owned()
        } else if !meaning_on {
            "Notes that mean something similar, and questions you asked twice. Found here, no network.".to_owned()
        } else {
            master_status(&phase, armed, &host, pct, self.sync.embed_verifying)
        };
        let master_control: AnyElement = {
            // The button and the switch wrap onto lines of their own when the row is too narrow
            // for both (the phone's largest text size), never past the column's edge.
            let mut ctl = div()
                .flex()
                .flex_wrap()
                .max_w_full()
                .items_center()
                .gap(px(8.));
            if desktop_only {
                ctl = ctl.child(
                    switch("graph-meaning", false)
                        .disabled(true)
                        .into_any_element(),
                );
            } else if !meaning_on {
                ctl = ctl
                    .child(
                        button("graph-meaning-on", "Turn on")
                            .debug_name("graph-meaning-on")
                            .on_click(
                                cx.listener(|w, _, _, cx| w.sync_set_meaning_search(true, cx)),
                            )
                            .into_any_element(),
                    )
                    .child(
                        switch("graph-meaning", false)
                            .on_click(
                                cx.listener(|w, _, _, cx| w.sync_set_meaning_search(true, cx)),
                            )
                            .into_any_element(),
                    );
            } else if matches!(phase, EmbedPhase::Off) && !armed {
                ctl = ctl
                    .child(
                        button("graph-meaning-download", "Download (30 MB, once)")
                            .debug_name("graph-meaning-download")
                            .on_click(
                                cx.listener(|w, _, _, cx| w.sync_set_meaning_search(true, cx)),
                            )
                            .into_any_element(),
                    )
                    .child(
                        switch("graph-meaning", true)
                            .on_click(
                                cx.listener(|w, _, _, cx| w.sync_set_meaning_search(true, cx)),
                            )
                            .into_any_element(),
                    );
            } else if matches!(phase, EmbedPhase::Failed(_)) {
                ctl = ctl
                    .child(
                        button("graph-meaning-retry", "Try again")
                            .debug_name("graph-meaning-retry")
                            .on_click(
                                cx.listener(|w, _, _, cx| w.sync_set_meaning_search(true, cx)),
                            )
                            .into_any_element(),
                    )
                    .child(
                        switch("graph-meaning", true)
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.sync_set_meaning_search(
                                    !crate::delu_sync::prefs::get().meaning_search,
                                    cx,
                                )
                            }))
                            .into_any_element(),
                    );
            } else {
                ctl = ctl.child(
                    switch("graph-meaning", meaning_on)
                        .on_click(cx.listener(|w, _, _, cx| {
                            let cur = crate::delu_sync::prefs::get().meaning_search;
                            let arm_only = cur
                                && matches!(w.sync.embed, EmbedPhase::Off)
                                && !w.sync.embed_armed;
                            w.sync_set_meaning_search(!cur || arm_only, cx)
                        }))
                        .into_any_element(),
                );
            }
            ctl.into_any_element()
        };

        let detail = |title: &'static str,
                      help: &'static str,
                      id: &'static str,
                      on: bool,
                      cx: &mut Context<Self>| {
            if usable {
                row(
                    title,
                    desc(help),
                    switch(id, on).on_click(cx.listener(move |w, _, _, cx| {
                        let flip = match id {
                            "graph-similar" => |p: &mut crate::settings::Preferences| {
                                p.graph.similar = !p.graph.similar
                            },
                            _ => |p: &mut crate::settings::Preferences| {
                                p.graph.same_question = !p.graph.same_question
                            },
                        };
                        w.set_pref(flip, cx)
                    })),
                )
                .into_any_element()
            } else {
                let why = if waiting_download {
                    format!("{help} Available after the download.")
                } else {
                    help.to_owned()
                };
                row_off(
                    title,
                    Some(why.into()),
                    switch(id, false).disabled(true).into_any_element(),
                )
                .into_any_element()
            }
        };

        let folder_ui = cx.global::<FolderUi>();
        let adding = folder_ui.adding;
        let mut folder_ctl = div().flex().items_center().gap(px(8.)).flex_wrap();
        let rels: Vec<String> = self.entries.iter().map(|e| e.meta.rel.clone()).collect();
        for (i, f) in p
            .ignore_folders
            .iter()
            .filter(|f| folder_left_out_present(f, &rels))
            .enumerate()
        {
            let name = f.clone();
            folder_ctl = folder_ctl.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().text_size(px(12.5)).child(format!("{f}/")))
                    .child(
                        button(format!("graph-folder-remove-{i}"), "\u{00d7}")
                            .on_click(cx.listener(move |w, _, _, cx| {
                                let name = name.clone();
                                w.set_pref(|p| p.graph.ignore_folders.retain(|x| x != &name), cx)
                            }))
                            .into_any_element(),
                    ),
            );
        }
        if adding {
            folder_ctl = folder_ctl
                .child(crate::delu_sync::ui::field(
                    "graph-folder-field",
                    &folder_ui.field,
                    160.,
                ))
                .child(
                    button("graph-folder-add-confirm", "Add")
                        .on_click(cx.listener(|w, _, _, cx| {
                            let name = w
                                .graph_folder_field_text(cx)
                                .trim()
                                .trim_matches('/')
                                .to_owned();
                            if !name.is_empty() {
                                w.set_pref(
                                    |p| {
                                        if !p.graph.ignore_folders.iter().any(|x| x == &name) {
                                            p.graph.ignore_folders.push(name);
                                        }
                                    },
                                    cx,
                                );
                            }
                            cx.global_mut::<FolderUi>().adding = false;
                            cx.notify();
                        }))
                        .into_any_element(),
                );
        } else {
            folder_ctl = folder_ctl.child(
                button("graph-folder-add", "Add folder")
                    .on_click(cx.listener(|_, _, window, cx| {
                        ensure_folder_ui(cx);
                        cx.global_mut::<FolderUi>().adding = true;
                        let f = cx.global::<FolderUi>().field.clone();
                        window.focus(&f.read(cx).focus_handle(cx), cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let plum = crate::delu_reader::kinds::style(delu_annot::Kind::Contradiction)
            .hue()
            .line;
        let legend = |kind: u8, color: Hsla, label: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(legend_line(kind, color))
                .child(
                    div()
                        // wraps between words at a large text size, never off the right edge
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink2))
                        .child(label),
                )
                .into_any_element()
        };
        let preview = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pt(px(10.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink3))
                    .child("What it looks like"),
            )
            .child(legend(
                0,
                crate::delu_theme::color(crate::delu_theme::Token::Rule3),
                "Similar · notes about the same topic",
            ))
            .child(legend(
                1,
                crate::delu_theme::color(crate::delu_theme::Token::Ink3),
                "Same question · asked again in different words",
            ))
            .child(legend(
                2,
                plum,
                "Pulls against · suggested by Delu, confirmed by you",
            ))
            .child(legend(
                3,
                crate::delu_theme::color(crate::delu_theme::Token::Ink4),
                "Proposed · Delu suggests, not yet confirmed",
            ))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink3))
                    .child("Delu only checks pairs that are already similar."),
            );

        let connected = reader.provider != crate::delu_settings::Provider::NotConnected;
        let local = reader.provider.is_local();
        let estimate = if calls == 0 {
            "No pairs to compare (it never starts on its own)".to_owned()
        } else if local {
            format!("About {calls} pairs, on this computer (it never starts on its own)")
        } else {
            format!("About {calls} pairs, up to {cost} (it never starts on its own)")
        };

        let looks_rows: Vec<AnyElement> = vec![
            row("Find notes about the same thing", Some(master_desc.into()), master_control).into_any_element(),
            detail("Similar", "Notes about the same topic, in different words.", "graph-similar", p.similar, cx),
            detail("Same question", "Questions asked again in different words (sentences ending in ?).", "graph-question", p.same_question, cx),
            if usable {
                row("How many similar notes per note", desc("Closest matches shown for each note, 3 to 10."),
                    counter("graph-per-note", p.per_note().to_string(), false, |x| x.graph.step_per_note(-1), |x| x.graph.step_per_note(1), cx)).into_any_element()
            } else {
                row_off("How many similar notes per note", Some(if waiting_download { "Closest matches shown for each note, 3 to 10. Available after the download.".into() } else { "Closest matches shown for each note, 3 to 10.".into() }),
                    counter("graph-per-note", p.per_note().to_string(), true, |x| x.graph.step_per_note(-1), |x| x.graph.step_per_note(1), cx)).into_any_element()
            },
            row("Folders left out", desc("These notes still appear on the Graph by links. They get no similar or same-question lines."),
                folder_ctl).into_any_element(),
        ];

        let col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(crate::settings::SECTION_GAP))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_family(crate::theme::MONO_FONT)
                    .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink3))
                    .child(state_line),
            )
            .child(group(
                "group-graph-looks",
                Some("Notes about the same thing"),
                looks_rows,
            ))
            .child(preview)
            .child(group(
                "group-graph-model",
                Some("How notes relate"),
                vec![
                    if connected {
                        row("Suggest how notes relate", desc(if local {
                            "First, notes must be about the same thing (above). Then Delu proposes how they relate: backs up, expands on, pulls against. You confirm; nothing is added until you do. Delu compares the pairs on this computer too."
                        } else {
                            "First, notes must be about the same thing (above). Then Delu proposes how they relate: backs up, expands on, pulls against. You confirm; nothing is added until you do."
                        }),
                            switch("graph-ai", p.ai_relations_on()).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.set_ai_relations(!p.graph.ai_relations_on()), cx)))).into_any_element()
                    } else {
                        row("Suggest how notes relate", desc("First, notes must be about the same thing (above). Then Delu proposes how they relate: backs up, expands on, pulls against. You confirm; nothing is added until you do."),
                            button("graph-ai-connect", "Connect Delu AI").debug_name("graph-ai-connect").on_click(cx.listener(|w, _, _, cx| w.open_settings(crate::settings::Page::Reader, cx))).into_any_element()).into_any_element()
                    },
                    if p.ai_relations_on() {
                        row("Pairs compared per hour", desc(if local {
                            "Delu compares at most this many pairs each hour, on this computer. There is no cost to count."
                        } else {
                            "Delu compares at most this many pairs each hour. The cost counts toward Delu's daily limit in Settings › Delu AI."
                        }),
                            counter("graph-checks", p.hourly_cap().to_string(), false, |x| x.graph.step_checks(-1), |x| x.graph.step_checks(1), cx)).into_any_element()
                    } else {
                        row_off("Pairs compared per hour", desc(if local {
                            "Turn on above to set this. Delu does this on this computer, at no cost."
                        } else {
                            "Turn on above to set this. The cost counts toward Delu's daily limit in Settings › Delu AI."
                        }),
                            counter("graph-checks", p.hourly_cap().to_string(), true, |x| x.graph.step_checks(-1), |x| x.graph.step_checks(1), cx)).into_any_element()
                    },
                    row("Check the whole library", Some(estimate.into()),
                        button("graph-pass", "Check pairs").on_click(cx.listener(|w, _, _, cx| {
                            let asked_by = cx.entity_id();
                            w.graph.update(cx, |g, cx| g.start_library_pass(asked_by, cx))
                        }))).into_any_element(),
                ],
            ))
            .child(
                div()
                    .px(px(4.))
                    .text_size(px(12.))
                    .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink3))
                    .child("When you confirm a suggestion, Delupad adds one line to that note's header (for example supports:). Your sentences are never changed. You can undo."),
            )
            .child(group(
                "group-graph-graph",
                Some("The graph"),
                vec![
                    row("Show connections count in the top bar", desc("\u{201c}12 connections \u{b7} 1 tension\u{201d}, in the top bar."),
                        switch("graph-count", p.show_count).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.show_count = !p.graph.show_count, cx)))).into_any_element(),
                    row("First lines when zoomed in", desc("The first two lines of a note under its label, close up."),
                        switch("graph-excerpts", p.excerpts).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.excerpts = !p.graph.excerpts, cx)))).into_any_element(),
                    row("Ideas in the Graph", desc("Inside a zoomed-in note, its ideas as discs on a ring. Labels are the note's own first words"),
                        switch("graph-ideas", p.idea_nodes).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.idea_nodes = !p.graph.idea_nodes, cx)))).into_any_element(),
                    row("Tidy the graph on battery power", desc("Off: new notes appear beside their neighbours until you press Tidy on the Graph."),
                        switch("graph-battery", p.layout_on_battery).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.layout_on_battery = !p.graph.layout_on_battery, cx)))).into_any_element(),
                    row("Rebuild the graph", desc("Deletes Delupad's saved working copy and rebuilds it from your notes. Your notes and decisions are kept."),
                        button("graph-rebuild", "Rebuild").on_click(cx.listener(|w, _, _, cx| w.graph.update(cx, |g, cx| g.rebuild(cx))))).into_any_element(),
                ],
            ))
            .child(
                div()
                    .px(px(4.))
                    .text_size(px(12.))
                    .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink3))
                    .child("Links and tags are worked out on this device. Nothing leaves this device here."),
            );
        col.into_any_element()
    }

    fn graph_folder_field_text(&self, cx: &mut Context<Self>) -> String {
        if cx.has_global::<FolderUi>() {
            cx.global::<FolderUi>().field.read(cx).text.clone()
        } else {
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{checks_status, folder_left_out_present, master_status};
    use crate::delu_sync::EmbedPhase;

    /// Plain words for someone new to the app: no "held", no "runs".
    #[test]
    fn the_status_lines_use_plain_words() {
        assert_eq!(checks_status(""), "Ready");
        assert_eq!(checks_status("on battery"), "Paused: on battery");
        assert_eq!(
            checks_status(crate::delu_reader::state::say::PERMISSION),
            crate::delu_reader::state::say::PERMISSION
        );
        assert_eq!(
            master_status(&EmbedPhase::Ready, true, "", None, false),
            "Ready. Search works on this device."
        );
    }

    /// Items 15/38: the status line and the control row must tell the
    /// same story in every phase.
    #[test]
    fn the_master_status_never_says_tap_download_without_the_button() {
        // Armed but still Off (the tap happened): downloading, not the
        // tap-Download sentence that belongs beside the button.
        let armed = master_status(&EmbedPhase::Off, true, "", None, false);
        assert!(
            armed.contains("Downloading"),
            "armed Off reads as downloading: {armed}"
        );
        // Unarmed Off: the tap-Download sentence, beside its button.
        let idle = master_status(&EmbedPhase::Off, false, "", None, false);
        assert!(
            idle.contains("Tap Download"),
            "unarmed Off keeps the invitation: {idle}"
        );
        // Ready and failed keep their own words.
        assert!(master_status(&EmbedPhase::Ready, false, "", None, false).contains("Ready"));
        assert!(
            master_status(&EmbedPhase::Failed("offline".into()), true, "", None, false)
                .contains("offline")
                || !master_status(&EmbedPhase::Failed("offline".into()), true, "", None, false)
                    .contains("Tap Download")
        );
    }

    /// Item 16: a left-out folder the library does not have is not listed.
    #[test]
    fn a_left_out_folder_the_library_lacks_is_not_present() {
        let rels = vec![
            "Essays".to_owned(),
            "Essays/Parking".to_owned(),
            "Ideas".to_owned(),
        ];
        assert!(!folder_left_out_present("Journal", &rels));
        assert!(folder_left_out_present("Essays", &rels));
        assert!(folder_left_out_present("Ideas", &rels));
        assert!(!folder_left_out_present("Essay", &rels), "no prefix hits");
        assert!(!folder_left_out_present("Journal", &[]));
    }
}
