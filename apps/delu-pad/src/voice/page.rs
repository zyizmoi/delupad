//! Settings › Voice (spec §12.4, design/voice/desktop-settings-voice.png): every switch is off or
//! cheap by default, and each row says where the audio and the words go.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px,
};

use super::prefs::LENGTHS;
use crate::app::Workspace;
use crate::settings::{button, desc, group, prefs, row, switch};

impl Workspace {
    /// The page's rows, from the saved preferences.
    pub(crate) fn voice_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = prefs().voice;
        let n = self.voice.unfiled_count;
        let length = LENGTHS
            .iter()
            .position(|m| *m == p.max_minutes)
            .unwrap_or(2);
        let step = |dir: isize| {
            move |p: &mut crate::settings::Preferences| {
                let at = LENGTHS
                    .iter()
                    .position(|m| *m == p.voice.max_minutes)
                    .unwrap_or(2);
                let to = (at as isize + dir).clamp(0, LENGTHS.len() as isize - 1) as usize;
                p.voice.max_minutes = LENGTHS[to];
            }
        };
        let maker = crate::voice::Maker::current();
        let col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(crate::design::geo().section_gap))
            .child(group(
                "group-voice-engine",
                None,
                vec![
                    row(
                        "Speech to text",
                        desc(if cfg!(target_family = "wasm") {
                            "Your voice is turned into text on this device where the browser can do that. Delu keeps no recording and never rewrites a word."
                        } else {
                            "Voice notes aren't available in this build yet. Dictation in the editor still works through your system keyboard."
                        }),
                        div().text_size(px(12.5)).child(if cfg!(target_family = "wasm") {
                            "on this device"
                        } else {
                            "not yet"
                        }),
                    )
                    .into_any_element(),
                    row(
                        maker.row_label(),
                        desc(maker.row_description()),
                        if p.cloud_consent {
                            button("voice-forget-cloud", "Forget my choice")
                                .on_click(cx.listener(|w, _, _, cx| {
                                    w.set_pref(|p| p.voice.cloud_consent = false, cx)
                                }))
                                .into_any_element()
                        } else {
                            div().text_size(px(12.5)).child("Not used").into_any_element()
                        },
                    )
                    .into_any_element(),
                ],
            ))
            .child(div().px(px(4.)).text_size(px(12.)).text_color(crate::delu_theme::color(
                crate::delu_theme::Token::Ink3,
            )).child("Voice audio goes to the engine above, only while you speak. It never goes to Delu."))
            .child(group(
                "group-voice-filing",
                Some("Filing"),
                vec![
                    row(
                        "Put voice notes straight into Inbox",
                        desc("Skips the card. Each one goes to the end of Inbox.md with an Undo, and no model is asked."),
                        switch("voice-quick", p.quick_inbox).on_click(cx.listener(|w, _, _, cx| {
                            w.set_pref(|p| p.voice.quick_inbox = !p.voice.quick_inbox, cx)
                        })),
                    )
                    .into_any_element(),
                    row(
                        "Ask your model which note",
                        desc("Sends the words and up to eight note titles, never whole notes. Off: Delu ranks on this device."),
                        switch("voice-ai", p.ai_routing).on_click(cx.listener(|w, _, _, cx| {
                            w.set_pref(|p| p.voice.ai_routing = !p.voice.ai_routing, cx)
                        })),
                    )
                    .into_any_element(),
                    row(
                        "Delu suggests a title for a new note",
                        desc("Made of your own words, and never used until you press Use it."),
                        switch("voice-title", p.suggest_title).on_click(cx.listener(|w, _, _, cx| {
                            w.set_pref(|p| p.voice.suggest_title = !p.voice.suggest_title, cx)
                        })),
                    )
                    .into_any_element(),
                    row(
                        "Delu reads voice notes after filing",
                        desc("Once, on the new paragraphs only, like any paragraph you finish. It counts in the hourly limit and may run on battery."),
                        switch("voice-read", p.read_after_filing).on_click(cx.listener(|w, _, _, cx| {
                            w.set_pref(|p| p.voice.read_after_filing = !p.voice.read_after_filing, cx)
                        })),
                    )
                    .into_any_element(),
                    row(
                        "Unfiled",
                        Some(format!("{} not in any note yet", crate::plural::counted(n, "voice note")).into()),
                        button("voice-open-unfiled", "Open").on_click(cx.listener(|w, _, _, cx| {
                            w.voice_show_unfiled(cx);
                        })),
                    )
                    .into_any_element(),
                ],
            ))
            .child(group(
                "group-voice-text",
                Some("The words"),
                vec![
                    row(
                        "Leave out um and uh",
                        desc("A fixed word list, only where the engine marks them as words on their own. \u{201c}Show what I said\u{201d} keeps the original."),
                        switch("voice-fillers", p.remove_fillers).on_click(cx.listener(|w, _, _, cx| {
                            w.set_pref(|p| p.voice.remove_fillers = !p.voice.remove_fillers, cx)
                        })),
                    )
                    .into_any_element(),
                    row(
                        "Longest voice note",
                        desc("2, 5, 10 or 30 minutes"),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                button("voice-len-minus", "\u{2212}")
                                    .on_click(cx.listener(move |w, _, _, cx| w.set_pref(step(-1), cx))),
                            )
                            .child(
                                div()
                                    .min_w(px(56.))
                                    .flex()
                                    .justify_center()
                                    .child(format!("{} min", LENGTHS[length])),
                            )
                            .child(
                                button("voice-len-plus", "+")
                                    .on_click(cx.listener(move |w, _, _, cx| w.set_pref(step(1), cx))),
                            ),
                    )
                    .into_any_element(),
                ],
            ))
            .child(group(
                "group-voice-audio",
                Some("Audio"),
                vec![row(
                    "Keep the recording",
                    desc(if cfg!(target_family = "wasm") {
                        "No recording is kept on the web: the browser's speech recognition gives the words but not the recording."
                    } else {
                        "Voice notes aren't available in this build yet, so there is no recording to keep."
                    }),
                    switch(
                        "voice-audio",
                        p.keep_audio && !cfg!(target_family = "wasm"),
                    )
                    .on_click(cx.listener(|w, _, _, cx| {
                        // the web has no recording to keep: the switch does nothing there
                        if !cfg!(target_family = "wasm") {
                            w.set_pref(|p| p.voice.keep_audio = !p.voice.keep_audio, cx)
                        }
                    })),
                )
                .into_any_element()],
            ))
            .child(div().px(px(4.)).text_size(px(12.)).child(
                "Nothing is heard until you press Speak. The words are saved in this library under .delu/voice the moment they exist, so a closed tab never loses them.",
            ));
        col.into_any_element()
    }
}
