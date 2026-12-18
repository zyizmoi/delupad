//! What a model and the person do to the card beyond the local ranking: the choice call, the
//! title proposal and its field, and the picker's search (docs/spec/specs/voice-capture.md §7.3,
//! §7.5). Every call here is optional and fails open: the local ranking and the first words stand.
//!
//! Nothing in this file writes a note. A model's answer can only re-rank the options the app built,
//! or become a checked, dashed suggestion that reaches a file name only through *Use it*.

use std::time::Duration;

use delu_ai::{ModelRef, Thinking, TitleAnswer, Usage};
use delu_voice::{
    NoteKey, ScoredOption, Signals, Suggestion, Target, Title, TitleIndex, TitleMiss,
    TitleProposal, TitleSource, VoiceNoteId,
};
use futures::future::{Either, select};
use gpui::{AppContext, Context, Window};

use super::flow::local_minute;
use super::{Surface, TitleState, store};
use crate::app::Workspace;
use crate::delu_theme::{Token, color};
use crate::input::{TextField, TextFieldEvent};

/// How long the choice call may take before the local ranking stands (like the gate).
const ROUTE_LIMIT: Duration = Duration::from_secs(2);
/// The most notes the search lists.
const MAX_HITS: usize = 6;

/// How the choice question is asked.
enum How {
    /// The decision model (Jev): one forward pass, no text. The gated HTTP client, the address and
    /// the key.
    Jev(
        crate::delu_egress::SharedClient,
        String,
        crate::delu_reader::decide::GateKey,
    ),
    /// The user's own model, thinking off.
    Model(crate::delu_egress::SharedClient, ModelRef),
}

type Routed = (Result<Suggestion, String>, Usage, Option<u64>, String);

/// The model a voice chat call runs on: the session's model, except that no pick was made
/// (an empty id, see `reader_choice`) resolves through the tier map's read default, so an
/// empty id is never sent. The Light default, not Decision: this chat fallback runs only
/// when no Jev gate is configured, and Jev's endpoint takes no chat request.
fn voice_model(base: &ModelRef, builtin_key: bool) -> ModelRef {
    if !base.model.is_empty() {
        return base.clone();
    }
    match base
        .provider
        .tier_model_for(delu_ai::AiTask::Critique.default_tier(), "", builtin_key)
    {
        Some(m) => ModelRef {
            provider: base.provider.clone(),
            model: m.model,
        },
        None => base.clone(),
    }
}

impl Workspace {
    /// Counts one call in the spend ledger and the usage log (it does not count toward the reader's
    /// hourly cap, only the daily dollar cap).
    fn voice_account(
        &mut self,
        task: &'static str,
        model: &str,
        ms: u64,
        usage: Usage,
        cost_micro: Option<u64>,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let cost = cost_micro
            .unwrap_or_else(|| crate::delu_reader::runtime::logged_cost(model, &usage, false));
        if !self.reader.test_double && usage.input > 0 {
            self.reader_spend(model, &usage, cx);
        }
        crate::delu_reader::decide::log_call(crate::delu_reader::decide::Call {
            at_ms: crate::delu_reader::clock::now_ms(),
            task,
            model: model.to_owned(),
            ms,
            first_card_ms: None,
            usage,
            cost_micro: cost,
            error,
        });
    }

    /// Asks the model which note, when "Ask your model which note" is on and a provider is ready.
    /// The local card is already up; a late answer re-ranks it only if nothing was touched.
    pub(crate) fn voice_route_ai(&mut self, cx: &mut Context<Self>) {
        if !crate::settings::prefs().voice.ai_routing || self.voice.fixture {
            return;
        }
        let (Some(local), Some(t), Some(id)) = (
            self.voice.session.suggestion().cloned(),
            self.voice.session.transcript().cloned(),
            self.voice.record.clone(),
        ) else {
            return;
        };
        self.reader_sync_client(cx);
        // The sheet covers voice routing too: until it is confirmed the local card stands.
        if crate::delu_consent::request_auto(crate::delu_consent::Action::VoiceRoute, cx) {
            return;
        }
        if crate::delu_consent::live_held(cx) {
            return;
        }
        let Some((egress, session_model)) = self.reader.llm.clone() else {
            return;
        };
        let session_model = voice_model(
            &session_model,
            self.reader.choice.as_ref().is_some_and(|c| c.builtin_key),
        );
        let how = if let Some(d) = self.reader.decider.as_ref() {
            How::Jev(egress, d.gate.url.clone(), d.key.clone())
        } else if !self.reader.test_double && self.reader.refusal.is_none() {
            How::Model(egress, session_model)
        } else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let t0 = crate::delu_reader::clock::now_ms();
            // Set when the key store did not answer: the same stop a request would raise.
            let key_unreachable = std::cell::Cell::new(false);
            let background = cx.background_executor().clone();
            let ask = async {
                match how {
                    How::Jev(egress, url, key) => {
                        let q = delu_voice::choice_question(&local, &t);
                        // The key is read here, when the question goes out, off the UI thread.
                        let key = match key.get_in_background(&background).await {
                            Ok(Some(key)) => key,
                            Ok(None) => {
                                return (
                                    Err("no key for the decision model".to_owned()),
                                    Usage::default(),
                                    None,
                                    delu_ai::GO_DECISION_MODEL.to_owned(),
                                );
                            }
                            Err(_) => {
                                key_unreachable.set(true);
                                return (
                                    Err("couldn't open the saved key".to_owned()),
                                    Usage::default(),
                                    None,
                                    delu_ai::GO_DECISION_MODEL.to_owned(),
                                );
                            }
                        };
                        let (r, u) = delu_ai::JevChoice::ask_at(&*egress, &url, &key, &q).await;
                        let usage = u
                            .as_ref()
                            .map(crate::delu_reader::decide::as_usage)
                            .unwrap_or_default();
                        let cost = u.map(|u| (u.list_cost_usd * 1_000_000.0).round() as u64);
                        (
                            r.map(|a| delu_voice::with_model(&local, &a)),
                            usage,
                            cost,
                            delu_ai::GO_DECISION_MODEL.to_owned(),
                        )
                    }
                    How::Model(client, model) => {
                        let (r, u, served) =
                            delu_voice::ask_route(&*client, &model, &local, &t).await;
                        (r, u, None, served)
                    }
                }
            };
            let limit = cx.background_executor().timer(ROUTE_LIMIT);
            let out: Routed = match select(Box::pin(ask), Box::pin(limit)).await {
                Either::Left((r, _)) => r,
                Either::Right(_) => (
                    Err("the model took too long".to_owned()),
                    Usage::default(),
                    None,
                    String::new(),
                ),
            };
            let ms = crate::delu_reader::clock::now_ms().saturating_sub(t0);
            let unreachable = key_unreachable.get();
            let _ = this.update(cx, |w, cx| {
                if unreachable {
                    w.reader_gate_key_unreachable(cx);
                }
                w.voice_routed(id, out, ms, cx)
            });
        })
        .detach();
    }

    fn voice_routed(&mut self, id: VoiceNoteId, out: Routed, ms: u64, cx: &mut Context<Self>) {
        let (result, usage, cost, model) = out;
        self.voice_account(
            "route",
            &model,
            ms,
            usage,
            cost,
            result.as_ref().err().cloned(),
            cx,
        );
        let Ok(s) = result else {
            return;
        };
        // A late answer is ignored once the card was touched, and only logged (spec §7.3).
        if self.voice.surface != Surface::Card
            || self.voice.record.as_ref() != Some(&id)
            || self.voice.card.touched
            || self.voice.card.picker
        {
            return;
        }
        self.voice.session.set_suggestion(s);
        self.voice_apply_band(cx);
    }

    // ---- the title

    fn voice_new_taken(&self) -> bool {
        self.voice
            .card
            .selected
            .and_then(|i| {
                self.voice
                    .session
                    .suggestion()
                    .and_then(|s| s.options.get(i))
            })
            .is_some_and(|o| o.target == Target::NewNote)
    }

    /// Asks for a title proposal once, when the card offers a new note (spec §7.5).
    pub(crate) fn voice_maybe_title(&mut self, cx: &mut Context<Self>) {
        if !crate::settings::prefs().voice.suggest_title
            || self.voice.card.asked
            || self.voice.card.title_state != TitleState::Idle
            || !self.voice_new_taken()
        {
            return;
        }
        let Some(t) = self.voice.session.transcript().cloned() else {
            return;
        };
        let first = Title::from_first_words(&t, local_minute());
        let taken = TitleIndex::of_notes(&self.voice.notes);
        // Opening the card again does not ask again: the record keeps the answer.
        if let Some(rec) = &self.voice.rec {
            if let Some(sp) = &rec.title_proposal
                && let Ok(p) = TitleProposal::try_check(
                    &TitleAnswer {
                        title: sp.text.clone(),
                    },
                    &t,
                    &taken,
                    &first,
                )
            {
                self.voice.card.asked = true;
                self.voice.card.proposal = Some(p);
                self.voice.card.title_state = TitleState::Proposed;
                return;
            }
            if rec.title_asked {
                self.voice.card.asked = true;
                return;
            }
        }
        if self.voice.fixture {
            let Some(text) = super::fixture::title(self.voice.presses.saturating_sub(1)) else {
                return;
            };
            self.voice.card.asked = true;
            self.voice.card.title_state = TitleState::Thinking;
            let Some(id) = self.voice.record.clone() else {
                return;
            };
            let answer = TitleAnswer {
                title: text.to_owned(),
            };
            let checked = TitleProposal::try_check(&answer, &t, &taken, &first);
            self.voice.tasks.push(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(700))
                    .await;
                let _ = this.update(cx, |w, cx| {
                    w.voice_titled(
                        id,
                        checked.map_err(TitleMiss::Rejected),
                        Usage::default(),
                        "fixture".to_owned(),
                        0,
                        cx,
                    )
                });
            }));
            return;
        }
        self.reader_sync_client(cx);
        // Nothing leaves the device while the consent sheet is unanswered; the sheet is the ask.
        if crate::delu_consent::request_auto(crate::delu_consent::Action::VoiceTitle, cx) {
            return;
        }
        if crate::delu_consent::live_held(cx) {
            return;
        }
        if self.reader.test_double || self.reader.refusal.is_some() {
            return;
        }
        let (Some((client, base)), Some(id)) = (self.reader.llm.clone(), self.voice.record.clone())
        else {
            return;
        };
        // Light tier, thinking off: `hy4-flash` on OpenCode Go, the user's own model elsewhere.
        let (model, thinking) = match delu_ai::title_model(&base.provider) {
            Some(m) => (
                ModelRef {
                    provider: base.provider.clone(),
                    model: m.model.clone(),
                },
                m.thinking,
            ),
            None => (
                voice_model(
                    &base,
                    self.reader.choice.as_ref().is_some_and(|c| c.builtin_key),
                ),
                Thinking::Off,
            ),
        };
        self.voice.card.asked = true;
        self.voice.card.title_state = TitleState::Thinking;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let t0 = crate::delu_reader::clock::now_ms();
            let name = model.model.clone();
            let ask = delu_voice::ask_title(&*client, &model, thinking, &t, &taken, &first);
            let limit = cx
                .background_executor()
                .timer(Duration::from_millis(delu_ai::TITLE_TIMEOUT_MS));
            let (result, usage, served) = match select(Box::pin(ask), Box::pin(limit)).await {
                Either::Left((r, _)) => r,
                Either::Right(_) => (
                    Err(TitleMiss::Call("the model took too long".to_owned())),
                    Usage::default(),
                    name.clone(),
                ),
            };
            let ms = crate::delu_reader::clock::now_ms().saturating_sub(t0);
            let _ = this.update(cx, |w, cx| {
                w.voice_titled(id, result, usage, served, ms, cx)
            });
        })
        .detach();
    }

    fn voice_titled(
        &mut self,
        id: VoiceNoteId,
        result: Result<TitleProposal, TitleMiss>,
        usage: Usage,
        model: String,
        ms: u64,
        cx: &mut Context<Self>,
    ) {
        if !self.voice.fixture {
            self.voice_account(
                "title",
                &model,
                ms,
                usage,
                None,
                result.as_ref().err().map(ToString::to_string),
                cx,
            );
        }
        if self.voice.record.as_ref() != Some(&id) || self.voice.surface != Surface::Card {
            return;
        }
        match result {
            Ok(p) => {
                if let Some(rec) = self.voice.rec.as_mut() {
                    rec.title_proposal = Some(delu_voice::StoredProposal {
                        text: p.text().to_owned(),
                        model,
                    });
                }
                self.voice.card.proposal = Some(p);
                self.voice.card.title_state = TitleState::Proposed;
            }
            Err(TitleMiss::Rejected(_)) => {
                // Nothing is shown and nothing is said: the first words stand.
                if let Some(rec) = self.voice.rec.as_mut() {
                    rec.title_asked = true;
                }
                self.voice.card.title_state = TitleState::Idle;
            }
            Err(_) => {
                // A failed or late call is not "asked": the card may ask once more when reopened.
                self.voice.card.title_state = TitleState::Idle;
            }
        }
        if let (Some(root), Some(rec)) = (self.voice_root(), self.voice.rec.as_ref()) {
            store::save_record(&root, rec);
        }
        cx.notify();
    }

    /// *Use it*: Delu's suggestion goes into the title field, where it is the person's to edit.
    pub(crate) fn voice_use_title(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.voice.card.proposal.clone() else {
            return;
        };
        if self.voice.card.title_state != TitleState::Proposed {
            return;
        }
        let title = Title::adopt(&p);
        self.voice.card.title = title.as_str().to_owned();
        self.voice.card.title_source = Some(title.source());
        self.voice.card.title_state = TitleState::Taken;
        self.voice.card.touched = true;
        self.voice_set_title_text(cx);
    }

    /// *Undo* on a taken suggestion: the first words come back.
    pub(crate) fn voice_undo_title(&mut self, cx: &mut Context<Self>) {
        if self.voice.card.title_state != TitleState::Taken {
            return;
        }
        self.voice.card.title = self.voice.card.first_words.clone();
        self.voice.card.title_source = None;
        self.voice.card.title_state = TitleState::Proposed;
        self.voice_set_title_text(cx);
    }

    fn voice_set_title_text(&mut self, cx: &mut Context<Self>) {
        let text = self.voice.card.title.clone();
        if let Some(f) = self.voice.title_field.clone() {
            f.update(cx, |f, cx| f.set_text(&text, cx));
        }
        cx.notify();
    }

    /// The person typed in the title field: from here on it is their own.
    fn voice_title_typed(&mut self, text: String, cx: &mut Context<Self>) {
        if text == self.voice.card.title {
            return;
        }
        self.voice.card.title = text;
        self.voice.card.touched = true;
        self.voice.card.title_source = Some(match self.voice.card.title_state {
            TitleState::Taken => TitleSource::DeluEdited,
            _ => TitleSource::Typed,
        });
        cx.notify();
    }

    // ---- the fields (made when drawn, dropped when not needed)

    /// The title field while the card offers a new note, the search field while the picker is open.
    pub(super) fn voice_ensure_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let want_title = self.voice.surface == Surface::Card && !self.voice.card.picker;
        if want_title && self.voice.title_field.is_none() {
            let text = self.voice.card.title.clone();
            let field = cx.new(|cx| {
                let mut f = TextField::new("Title", cx);
                f.size = 15.;
                f.line_height = 22.;
                f.placeholder_color = color(Token::Ink3);
                f.max_len = Some(delu_voice::MAX_TITLE_CHARS);
                f.set_text(&text, cx);
                f
            });
            self.voice.title_sub = Some(cx.subscribe_in(
                &field,
                window,
                |w, f, ev: &TextFieldEvent, window, cx| match ev {
                    TextFieldEvent::Changed => {
                        let text = f.read(cx).text.clone();
                        w.voice_title_typed(text, cx);
                    }
                    TextFieldEvent::Submit => w.voice_put_here(window, cx),
                    TextFieldEvent::Cancel => w.voice_dismiss(cx),
                    _ => {}
                },
            ));
            self.voice.title_field = Some(field);
        }
        if self.voice.surface == Surface::Card && self.voice.card.picker {
            if self.voice.search_field.is_none() {
                let field = cx.new(|cx| {
                    let mut f = TextField::new("Search your notes", cx);
                    f.size = 14.;
                    f.line_height = 20.;
                    f.placeholder_color = color(Token::Ink3);
                    f
                });
                self.voice.search_sub = Some(cx.subscribe_in(
                    &field,
                    window,
                    |w, f, ev: &TextFieldEvent, _window, cx| match ev {
                        TextFieldEvent::Changed => cx.notify(),
                        TextFieldEvent::Submit => {
                            let q = f.read(cx).text.clone();
                            if let Some(hit) = w.voice_search_hits(&q).into_iter().next() {
                                w.voice_pick_note(hit, cx);
                            }
                        }
                        TextFieldEvent::Cancel => w.voice_dismiss(cx),
                        _ => {}
                    },
                ));
                window.focus(&gpui::Focusable::focus_handle(&field, cx), cx);
                self.voice.search_field = Some(field);
            }
        } else if self.voice.search_field.is_some() {
            self.voice.search_field = None;
            self.voice.search_sub = None;
        }
        if !want_title && self.voice.title_field.is_some() {
            self.voice.title_field = None;
            self.voice.title_sub = None;
        }
    }

    /// True while a text field of the card has the keys, so single-letter shortcuts stay typing.
    pub(super) fn voice_typing(&self, window: &Window, cx: &gpui::App) -> bool {
        [&self.voice.title_field, &self.voice.search_field]
            .into_iter()
            .flatten()
            .any(|f| f.read(cx).is_focused(window))
    }

    // ---- the picker's search

    /// Notes whose title or folder matches `query`, best first: a prefix, then a word start, then
    /// every letter in order. Over the library read for routing, so nothing more is read.
    pub(crate) fn voice_search_hits(&self, query: &str) -> Vec<(NoteKey, String, String)> {
        let q: Vec<char> = query
            .to_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if q.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(u32, &delu_voice::NoteText)> = self
            .voice
            .notes
            .iter()
            .filter_map(|n| {
                let hay = format!("{} {}", n.title, n.folder).to_lowercase();
                let title = n.title.to_lowercase();
                let score = if title.starts_with(&query.trim().to_lowercase()) {
                    3
                } else if hay.contains(query.trim().to_lowercase().as_str()) {
                    2
                } else if in_order(&q, &hay) {
                    1
                } else {
                    return None;
                };
                Some((score, n))
            })
            .collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        hits.into_iter()
            .take(MAX_HITS)
            .map(|(_, n)| (n.key.clone(), n.title.clone(), n.folder.clone()))
            .collect()
    }

    /// A note picked from the search: it goes first among the options and is taken.
    pub(crate) fn voice_pick_note(
        &mut self,
        hit: (NoteKey, String, String),
        cx: &mut Context<Self>,
    ) {
        let (key, title, folder) = hit;
        let Some(mut s) = self.voice.session.suggestion().cloned() else {
            return;
        };
        let at = match s
            .options
            .iter()
            .position(|o| o.target == Target::Note(key.clone()))
        {
            Some(i) => i,
            None => {
                s.options.insert(
                    0,
                    ScoredOption {
                        target: Target::Note(key),
                        p: s.p1(),
                        signals: Signals::default(),
                        evidence: None,
                        title,
                        folder,
                    },
                );
                self.voice.session.set_suggestion(s);
                0
            }
        };
        self.voice.card.picker = false;
        self.voice_choose(Some(at), cx);
    }
}

/// True when every letter of `q` occurs in `hay`, in order.
fn in_order(q: &[char], hay: &str) -> bool {
    let mut it = hay.chars();
    q.iter().all(|c| it.any(|h| h == *c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_letters_in_order() {
        let q: Vec<char> = "rntl".chars().collect();
        assert!(in_order(&q, "rent control"));
        assert!(!in_order(&q, "lantern"));
    }
}
