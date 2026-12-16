//! The three rows of Settings › Delu AI: what each one says is on, and what a press on it
//! saves (docs/spec/specs/ai-connections.md §4.1, §4.3 and §7). Pure state first, so the
//! page, the gates and the tests read one rule.

use gpui::{AsyncApp, Context};

use crate::app::Workspace;
use crate::delu_reader::state::say;
use crate::delu_sync::capability::MeaningSearch;
use crate::delu_sync::{EmbedPhase, SimilarFiles};
use crate::settings::Preferences;

/// The tension kind's place in [`crate::delu_settings::KINDS`].
pub(crate) const TENSION_KIND: usize = 4;

/// Whether pairs of similar notes may be compared: the agree row and its single switch.
pub(crate) fn comparing_on(p: &Preferences) -> bool {
    p.reader.tensions_row && p.graph.ai_relations_on()
}

/// Whether the agree row is on: either half runs (your note as you write, pairs of notes).
/// With Ask questions off nothing reads your paragraph, so only the comparing counts.
pub(crate) fn agree_on(p: &Preferences) -> bool {
    let paragraph = p.reader.questions_enabled && p.reader.kinds[TENSION_KIND];
    p.reader.tensions_row && (paragraph || p.graph.ai_relations_on())
}

/// A press on the agree row. Off mutes both halves and keeps their own switches; on turns
/// both on.
pub(crate) fn set_agree(p: &mut Preferences, on: bool) {
    p.reader.tensions_row = on;
    if on {
        p.reader.kinds[TENSION_KIND] = true;
        p.graph.set_ai_relations(true);
    }
}

/// Everything the Find similar notes row reads.
#[derive(Debug, Clone)]
pub(crate) struct Similar {
    /// Earlier-note search is wanted and at least one of its two results is.
    pub(crate) wanted: bool,
    /// A press asked for the files once, or they were found here.
    pub(crate) started: bool,
    /// What this window knows about the files.
    pub(crate) files: SimilarFiles,
    /// Where the files are in this session.
    pub(crate) phase: EmbedPhase,
    /// A press this session asked for them.
    pub(crate) armed: bool,
    /// What this build can do.
    pub(crate) device: MeaningSearch,
}

/// What the Find similar notes row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SimilarRow {
    /// This build cannot run it.
    Desktop,
    /// Off; `download` when a press would fetch the files.
    Off { download: bool },
    /// On; `download` while the files are known to be missing.
    On { download: bool },
    /// On, and the files are on their way.
    Fetching,
    /// On, asked for before, the files are gone and nothing is fetching them.
    Waiting,
    /// On, and fetching or loading failed.
    Failed,
}

impl SimilarRow {
    /// Where the switch stands.
    pub(crate) fn on(self) -> bool {
        !matches!(self, Self::Desktop | Self::Off { .. })
    }
}

impl Similar {
    /// The row. A switch never says off for something that runs, nor on for something that
    /// was never asked for and is not on the device.
    pub(crate) fn row(&self) -> SimilarRow {
        if self.device == MeaningSearch::DesktopOnly {
            return SimilarRow::Desktop;
        }
        let missing = self.files == SimilarFiles::Missing;
        let usable = self.device == MeaningSearch::Ready;
        if !self.wanted {
            return SimilarRow::Off {
                download: missing && !usable,
            };
        }
        match self.phase {
            EmbedPhase::Failed(_) => SimilarRow::Failed,
            EmbedPhase::Downloading => SimilarRow::Fetching,
            EmbedPhase::Verifying | EmbedPhase::Loading | EmbedPhase::Ready => {
                SimilarRow::On { download: false }
            }
            EmbedPhase::Off if usable || self.files == SimilarFiles::Kept => {
                SimilarRow::On { download: false }
            }
            EmbedPhase::Off if self.armed => SimilarRow::On { download: missing },
            EmbedPhase::Off if self.started && missing => SimilarRow::Waiting,
            EmbedPhase::Off if self.started => SimilarRow::On { download: false },
            EmbedPhase::Off => SimilarRow::Off { download: missing },
        }
    }
}

/// What the agree row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgreeRow {
    /// No provider: the row offers to set one up.
    NoAi,
    /// Similar notes are off, so there is nothing to compare. The switch keeps its place.
    NeedsSimilar {
        /// Where the held switch stands.
        on: bool,
    },
    /// The switch.
    Set {
        /// Where it stands.
        on: bool,
    },
}

/// What is off about comparing notes, where a surface says so: the whole row, or only the
/// comparing under More. `None` while pairs of notes are compared.
pub(crate) fn comparing_off_words(p: &Preferences) -> Option<&'static str> {
    if comparing_on(p) {
        None
    } else if agree_on(p) {
        Some(say::COMPARE_OFF)
    } else {
        Some(say::AGREE_OFF)
    }
}

/// The agree row from the two things above it and the saved choices.
pub(crate) fn agree_row(ai: bool, similar: SimilarRow, p: &Preferences) -> AgreeRow {
    let on = agree_on(p);
    if !ai {
        AgreeRow::NoAi
    } else if !similar.on() {
        AgreeRow::NeedsSimilar { on }
    } else {
        AgreeRow::Set { on }
    }
}

/// Check me with questions off: says so, with the way to switch them on.
pub(crate) fn say_questions_off(cx: &mut Context<Workspace>) {
    let ws = cx.entity();
    cx.defer(move |cx| {
        let back = ws.downgrade();
        ws.update(cx, |w, cx| {
            let toast =
                crate::design::Toast::new(crate::design::ToastTone::Info, say::QUESTIONS_OFF)
                    .action("Turn on", move |_, cx| {
                        let _ = back.update(cx, |w, cx| {
                            w.set_pref(|p| p.reader.questions_enabled = true, cx);
                        });
                    })
                    .lingering();
            w.show_toast_with(toast, cx);
        });
    });
}

impl Workspace {
    /// The row's facts, read now.
    pub(crate) fn similar_facts(&self) -> Similar {
        let p = crate::settings::prefs();
        let sync = crate::delu_sync::prefs::get();
        Similar {
            wanted: sync.meaning_search && (p.graph.similar || p.graph.same_question),
            started: sync.similar_started,
            files: self.sync.similar_files,
            phase: self.sync.embed.clone(),
            armed: self.sync.embed_armed,
            device: crate::delu_sync::capability::meaning_search(self),
        }
    }

    /// A press on Find similar notes (or its Turn on).
    pub(crate) fn set_similar_row(&mut self, on: bool, cx: &mut Context<Self>) {
        if on {
            let p = crate::settings::prefs();
            if !p.graph.similar && !p.graph.same_question {
                self.set_pref(
                    |p| {
                        p.graph.similar = true;
                        p.graph.same_question = true;
                    },
                    cx,
                );
            }
        }
        self.sync_set_meaning_search(on, cx);
    }

    /// Once per window, looks whether the similar-notes files are already on this device.
    /// Nothing is loaded unless something is waiting to use them, and nothing is ever
    /// fetched here: a missing file stays missing until a press asks for it.
    pub(crate) fn similar_check(&mut self, cx: &mut Context<Self>) {
        if self.sync.similar_files != SimilarFiles::Unchecked {
            return;
        }
        self.sync.similar_files = SimilarFiles::Checking;
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let kept = files_kept(cx).await;
            let _ = this.update(cx, |w, cx| {
                // A download that finished meanwhile knows better.
                if w.sync.similar_files != SimilarFiles::Checking {
                    return;
                }
                w.sync.similar_files = if kept {
                    SimilarFiles::Kept
                } else {
                    SimilarFiles::Missing
                };
                let needed = std::mem::take(&mut w.sync.similar_needed);
                if kept && w.similar_facts().wanted {
                    let _ = crate::delu_sync::prefs::update(|p| p.similar_started = true);
                    if needed && w.sync.embed == EmbedPhase::Off {
                        w.similar_load_kept(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether a surface that shows similar notes has to ask for them: they are wanted and
    /// the model is neither on its way nor in memory.
    pub(crate) fn similar_wants_load(&self, cx: &gpui::App) -> bool {
        let loaded = || crate::delu_sync::similar_model::ready(cx);
        let waiting = match self.sync.embed {
            EmbedPhase::Off => {
                !self.sync.similar_needed && self.sync.similar_files != SimilarFiles::Missing
            }
            EmbedPhase::Ready => loaded().is_none_or(|m| !m.in_memory()),
            _ => false,
        };
        waiting && self.similar_facts().wanted
    }

    /// Similar notes are wanted and on their way: being looked for, fetched or read. Nothing
    /// says they are missing meanwhile.
    pub(crate) fn similar_coming(&self) -> bool {
        let facts = self.similar_facts();
        facts.wanted
            && facts.device != MeaningSearch::DesktopOnly
            && match facts.phase {
                EmbedPhase::Off => facts.files != SimilarFiles::Missing,
                EmbedPhase::Failed(_) => false,
                _ => true,
            }
    }

    /// Both single switches are off: the model goes now, not at the next start.
    pub(crate) fn similar_unused(&mut self, cx: &mut Context<Self>) {
        crate::delu_sync::similar_model::release(cx);
        self.sync.embed_armed = false;
        self.similar_drop_closed(cx);
        self.gx_live_clear();
        self.sync_poke();
    }

    /// Something needs similar notes: Connections or the Graph is open (`opened`, a
    /// person's doing), or a comparison is due. Loads the files kept here, once for every
    /// window; missing files are left missing.
    pub(crate) fn similar_need(&mut self, opened: bool, cx: &mut Context<Self>) {
        self.sync.similar_opened |= opened;
        self.similar_drop_closed(cx);
        let facts = self.similar_facts();
        if !facts.wanted || facts.device == MeaningSearch::DesktopOnly {
            return;
        }
        match (crate::delu_sync::similar_model::ready(cx), &self.sync.embed) {
            // Freed after standing idle: read it back before it is asked for.
            (Some(model), EmbedPhase::Ready) if !model.in_memory() => cx
                .background_executor()
                .spawn(async move { model.warm() })
                .detach(),
            (Some(model), EmbedPhase::Off) => {
                self.similar_take(model);
                self.graph_push_embedder(cx);
                cx.notify();
            }
            (None, EmbedPhase::Off) => match self.sync.similar_files {
                SimilarFiles::Unchecked | SimilarFiles::Checking => {
                    self.sync.similar_needed = true;
                    self.similar_check(cx);
                }
                SimilarFiles::Kept => self.similar_load_kept(cx),
                SimilarFiles::Missing => {}
            },
            _ => {}
        }
    }
}

/// Whether the files are here. Tests never read this machine's cache.
#[cfg(test)]
async fn files_kept(_cx: &mut AsyncApp) -> bool {
    crate::delu_sync::capability::similar_files_for_test()
}

#[cfg(all(not(test), not(target_family = "wasm")))]
async fn files_kept(cx: &mut AsyncApp) -> bool {
    cx.background_executor()
        .spawn(async {
            crate::delu_sync::embed::present(
                &crate::delu_sync::embed::cache_dir(),
                &crate::delu_sync::embed::MODEL_FILES,
            )
        })
        .await
}

#[cfg(all(not(test), target_family = "wasm"))]
async fn files_kept(_cx: &mut AsyncApp) -> bool {
    crate::delu_sync::web_files_kept().await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Similar {
        Similar {
            wanted: true,
            started: false,
            files: SimilarFiles::Missing,
            phase: EmbedPhase::Off,
            armed: false,
            device: MeaningSearch::NeedsDownload,
        }
    }

    #[test]
    fn the_tension_kind_is_the_contradiction() {
        assert_eq!(
            crate::delu_settings::KINDS[TENSION_KIND].0,
            delu_annot::Kind::Contradiction
        );
    }

    #[test]
    fn similar_is_off_until_asked_for_or_found() {
        assert_eq!(facts().row(), SimilarRow::Off { download: true });
        let kept = Similar {
            files: SimilarFiles::Kept,
            ..facts()
        };
        assert_eq!(kept.row(), SimilarRow::On { download: false });
        let gone = Similar {
            started: true,
            ..facts()
        };
        assert_eq!(gone.row(), SimilarRow::Waiting);
        let pressed = Similar {
            armed: true,
            ..facts()
        };
        assert_eq!(pressed.row(), SimilarRow::On { download: true });
        // Nothing is claimed about the files before the look lands.
        let unknown = Similar {
            files: SimilarFiles::Checking,
            ..facts()
        };
        assert_eq!(unknown.row(), SimilarRow::Off { download: false });
    }

    #[test]
    fn a_saved_off_stays_off() {
        for files in [SimilarFiles::Kept, SimilarFiles::Missing] {
            let off = Similar {
                wanted: false,
                started: true,
                files,
                ..facts()
            };
            assert!(!off.row().on());
        }
    }

    #[test]
    fn the_session_states_of_the_files() {
        let at = |phase| Similar { phase, ..facts() }.row();
        assert_eq!(at(EmbedPhase::Downloading), SimilarRow::Fetching);
        assert_eq!(at(EmbedPhase::Loading), SimilarRow::On { download: false });
        assert_eq!(at(EmbedPhase::Failed("no".into())), SimilarRow::Failed);
        let desktop = Similar {
            device: MeaningSearch::DesktopOnly,
            ..facts()
        };
        assert_eq!(desktop.row(), SimilarRow::Desktop);
    }

    #[test]
    fn the_agree_row_follows_the_two_things_above_it() {
        let p = Preferences::default();
        let on = SimilarRow::On { download: false };
        let off = SimilarRow::Off { download: true };
        assert_eq!(agree_row(false, off, &p), AgreeRow::NoAi);
        assert_eq!(
            agree_row(true, off, &p),
            AgreeRow::NeedsSimilar { on: true }
        );
        assert_eq!(agree_row(true, on, &p), AgreeRow::Set { on: true });
    }

    #[test]
    fn a_tension_kind_saved_off_still_leaves_the_row_on_while_pairs_are_compared() {
        let mut p = Preferences::default();
        p.reader.kinds[TENSION_KIND] = false;
        assert!(agree_on(&p));
        set_agree(&mut p, false);
        assert!(!agree_on(&p) && !comparing_on(&p));
        set_agree(&mut p, true);
        assert!(comparing_on(&p));
        assert!(p.reader.kinds[TENSION_KIND], "off and on turns both on");
    }

    #[test]
    fn a_compare_switch_saved_off_still_leaves_the_row_on_while_your_note_is_read() {
        let mut p = Preferences::default();
        p.graph.set_ai_relations(false);
        assert!(agree_on(&p) && !comparing_on(&p));
        set_agree(&mut p, false);
        assert!(!p.graph.ai_relations_on(), "off keeps the switch as it was");
        set_agree(&mut p, true);
        assert!(comparing_on(&p), "off and on turns both on");
    }

    /// Every saved choice an earlier build could hold, written as that build wrote it
    /// (without the keys this one adds) and read back: each value survives, what runs is
    /// what ran before, and nothing is asked for that was not (§7, §10.2).
    #[test]
    fn old_settings_files_keep_every_choice_and_start_nothing() {
        use crate::delu_settings::Cadence;
        use crate::delu_sync::prefs::SyncPrefs;
        let bits = |n: u32, i: u32| n >> i & 1 == 1;
        let mut swept = 0;
        for n in 0..(1u32 << 9) {
            // The relations switch: never chosen, chosen off, chosen on.
            for relations in [None, Some(false), Some(true)] {
                let mut old = Preferences::default();
                old.reader.cadence = if bits(n, 0) {
                    Cadence::OnAsk
                } else {
                    Cadence::Paragraph
                };
                old.reader.on_save_check = bits(n, 1);
                old.reader.kinds[TENSION_KIND] = bits(n, 2);
                old.reader.kinds[0] = bits(n, 3);
                old.reader.battery_on_ask = bits(n, 3);
                old.reader.max_notes = if bits(n, 4) { 6 } else { 1 };
                old.reader.daily_cap_cents = if bits(n, 4) { 25 } else { 300 };
                old.graph.similar = bits(n, 5);
                old.graph.same_question = bits(n, 6);
                old.graph.show_count = bits(n, 7);
                old.graph.excerpts = bits(n, 7);
                old.graph.idea_nodes = bits(n, 7);
                old.graph.layout_on_battery = bits(n, 7);
                old.graph.ignore_folders = vec!["Journal".to_owned(), "Work".to_owned()];
                if let Some(on) = relations {
                    old.graph.set_ai_relations(on);
                }
                let mut file = serde_json::to_value(&old).unwrap();
                let reader = file["reader"].as_object_mut().unwrap();
                reader.remove("questions_enabled").unwrap();
                reader.remove("tensions_row").unwrap();
                let new: Preferences = serde_json::from_value(file).unwrap();

                assert_eq!(new.reader, old.reader);
                assert_eq!(new.graph, old.graph);
                assert!(new.reader.questions_enabled && new.reader.tensions_row);
                let run = new.reader.to_settings();
                assert_eq!(run.mode, old.reader.cadence.mode());
                assert_eq!(run.on_save, old.reader.on_save_check);
                assert_eq!(run.max_per_run, usize::from(old.reader.max_notes));
                // Each switch that is on, plus the three kinds without one, which ride
                // along while any switch is on.
                let switched = old.reader.kinds.iter().filter(|on| **on).count();
                assert_eq!(
                    run.enabled_kinds.len(),
                    if switched == 0 { 0 } else { switched + 3 }
                );
                assert_eq!(comparing_on(&new), old.graph.ai_relations_on());

                let mut sync = serde_json::to_value(SyncPrefs {
                    meaning_search: bits(n, 8),
                    ..SyncPrefs::default()
                })
                .unwrap();
                sync.as_object_mut()
                    .unwrap()
                    .remove("similar_started")
                    .unwrap();
                let sync: SyncPrefs = serde_json::from_value(sync).unwrap();
                assert_eq!(sync.meaning_search, bits(n, 8));
                assert!(!sync.similar_started);

                let wanted = sync.meaning_search && (new.graph.similar || new.graph.same_question);
                for files in [SimilarFiles::Kept, SimilarFiles::Missing] {
                    let row = Similar {
                        wanted,
                        files,
                        started: sync.similar_started,
                        ..facts()
                    }
                    .row();
                    // On exactly when it was wanted and the files are here: a switch that
                    // is off stays off, and a missing file is never fetched by the update.
                    assert_eq!(row.on(), wanted && files == SimilarFiles::Kept);
                }
                swept += 1;
            }
        }
        assert_eq!(swept, 1536);
    }

    #[test]
    fn a_surface_names_what_is_off_about_comparing() {
        let mut p = Preferences::default();
        assert_eq!(comparing_off_words(&p), None);
        p.graph.set_ai_relations(false);
        assert_eq!(comparing_off_words(&p), Some(say::COMPARE_OFF));
        set_agree(&mut p, false);
        assert_eq!(comparing_off_words(&p), Some(say::AGREE_OFF));
    }

    #[test]
    fn the_row_off_holds_the_tension_kind_even_when_it_is_the_only_one() {
        let mut p = Preferences::default();
        p.reader.kinds = [false; 5];
        p.reader.kinds[TENSION_KIND] = true;
        assert!(p.reader.any_kind_on());
        set_agree(&mut p, false);
        assert!(!p.reader.any_kind_on(), "nothing may be sent");
        assert!(p.reader.to_settings().enabled_kinds.is_empty());
    }

    #[test]
    fn both_single_switches_off_show_off_and_a_press_brings_both_back() {
        let mut p = Preferences::default();
        p.reader.kinds[TENSION_KIND] = false;
        p.graph.set_ai_relations(false);
        assert!(!agree_on(&p));
        set_agree(&mut p, true);
        assert!(p.reader.kinds[TENSION_KIND] && comparing_on(&p));
    }
}
