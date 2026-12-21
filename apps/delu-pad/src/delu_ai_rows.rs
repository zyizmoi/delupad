//! The three rows of Settings › Delu AI: what each one says is on, and what a press on it
//! saves. Pure state first, so the
//! page, the gates and the tests read one rule.

use futures::StreamExt as _;
use gpui::{AsyncApp, Context, Global, WeakEntity};

use crate::app::Workspace;
use crate::delu_reader::state::say;
use crate::delu_sync::capability::MeaningSearch;
use crate::delu_sync::link::{self, Link, Wait};
use crate::delu_sync::prefs::Owed;
use crate::delu_sync::{EmbedPhase, SimilarFiles};
use crate::settings::Preferences;

/// The tension kind's place in [`crate::delu_settings::KINDS`].
pub(crate) const TENSION_KIND: usize = 4;

/// The window that fetches: one at a time, or two would write the same files.
struct Fetcher(WeakEntity<Workspace>);

impl Global for Fetcher {}

/// After a download broke off, how long a save or a window coming forward leaves it alone.
/// A change of the connection itself does not wait.
const RETRY_AFTER_MS: u64 = 60_000;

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
    /// Why a download that is owed has not started.
    pub(crate) hold: Option<Wait>,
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
    /// On; the download waits for Wi-Fi or a connection and starts by itself then.
    Held(Wait),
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
        let off_and_absent =
            self.phase == EmbedPhase::Off && !usable && self.files != SimilarFiles::Kept;
        if let Some(wait) = self.hold.filter(|_| off_and_absent) {
            return SimilarRow::Held(wait);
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
        self.similar_facts_in(&crate::settings::prefs())
    }

    /// [`Self::similar_facts`] for a caller that holds the preferences already.
    pub(crate) fn similar_facts_in(&self, p: &Preferences) -> Similar {
        let sync = crate::delu_sync::prefs::get();
        Similar {
            wanted: sync.meaning_search && (p.graph.similar || p.graph.same_question),
            started: sync.similar_started,
            files: self.sync.similar_files,
            phase: self.sync.embed.clone(),
            armed: self.sync.embed_armed,
            device: crate::delu_sync::capability::meaning_search(self),
            hold: self.sync.hold,
        }
    }

    /// A press on the switch or its button, which names the size: the files are fetched at
    /// once on any connection. Off stops a running download and frees what it fetched.
    pub(crate) fn similar_pressed(&mut self, on: bool, cx: &mut Context<Self>) {
        let owed = if on && self.sync.similar_files != SimilarFiles::Kept {
            Owed::ByPress
        } else {
            Owed::No
        };
        let _ = crate::delu_sync::prefs::update(|p| {
            p.meaning_search = on;
            p.similar_started |= on;
            p.similar_owed = owed;
        });
        self.sync.hold = None;
        self.sync.broke_at_ms = 0;
        if on {
            let me = cx.entity().downgrade();
            cx.set_global(Fetcher(me));
            self.watch_link(cx);
            self.gx_similar_switched_on();
        } else {
            self.similar_stop_download();
        }
        self.gx_line_settle(cx);
    }

    /// The consent sheet's yes. `named`: the sheet named the download, which then starts by
    /// itself, waiting for Wi-Fi on a limited connection.
    pub(crate) fn similar_after_yes(&mut self, named: bool, cx: &mut Context<Self>) {
        let facts = self.similar_facts();
        if named {
            let _ = crate::delu_sync::prefs::update(|p| {
                p.similar_started = true;
                p.similar_owed = Owed::ByYes;
            });
        } else if facts.wanted && facts.files == SimilarFiles::Kept {
            let _ = crate::delu_sync::prefs::update(|p| p.similar_started = true);
        }
        self.similar_drive(false, cx);
    }

    /// Starts the download the yes or a press is still owed, or says what it waits for.
    /// Called when something that could change the answer happens; nothing polls.
    /// `link_changed`: the connection itself changed, so a download that broke off goes at
    /// once.
    pub(crate) fn similar_drive(&mut self, link_changed: bool, cx: &mut Context<Self>) {
        let owed = crate::delu_sync::prefs::get().similar_owed;
        if owed == Owed::No {
            self.set_hold(None, cx);
            return;
        }
        let facts = self.similar_facts();
        let allowed = owed == Owed::ByPress || crate::settings::prefs().reader.is_confirmed();
        if !facts.wanted || facts.device == MeaningSearch::DesktopOnly || !allowed {
            self.set_hold(None, cx);
            return;
        }
        if facts.phase != EmbedPhase::Off || facts.armed {
            return;
        }
        if crate::delu_sync::similar_model::ready(cx).is_some() {
            self.sync.similar_files = SimilarFiles::Kept;
        }
        match self.sync.similar_files {
            // The look drives again when it lands.
            SimilarFiles::Unchecked => return self.similar_check(cx),
            SimilarFiles::Checking => return,
            SimilarFiles::Kept => {
                self.similar_settled();
                self.set_hold(None, cx);
                return;
            }
            SimilarFiles::Missing => {}
        }
        if !link_changed
            && crate::time::now_ms().saturating_sub(self.sync.broke_at_ms) < RETRY_AFTER_MS
        {
            return;
        }
        if self.another_window_fetches(cx) {
            return;
        }
        self.watch_link(cx);
        let link = link::current();
        let pressed = owed == Owed::ByPress;
        // The system has not said yet: its answer comes back here.
        if link == Link::Pending && !pressed {
            return;
        }
        let phone = cfg!(target_os = "android")
            || crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let wait = link::wait_for(link, phone, pressed);
        self.set_hold(wait, cx);
        if wait.is_none() {
            let me = cx.entity().downgrade();
            cx.set_global(Fetcher(me));
            self.sync.embed_armed = true;
            self.sync_poke();
            #[cfg(target_family = "wasm")]
            self.web_embed_kick(cx);
        }
    }

    /// What the foot of Connections says about the similar-notes download while there is
    /// something to say, and whether it is moving.
    pub(crate) fn download_line(&self) -> Option<(String, bool)> {
        match self.similar_facts().row() {
            SimilarRow::Fetching if self.sync.embed_verifying => {
                Some(("Checking the files on this device\u{2026}".to_owned(), true))
            }
            SimilarRow::Fetching => {
                let total = self
                    .sync
                    .embed_total
                    .unwrap_or_else(crate::delu_sync::embed::total_bytes);
                Some((
                    format!(
                        "Downloading {} of {} MB",
                        self.sync.embed_received / 1_000_000,
                        total / 1_000_000
                    ),
                    true,
                ))
            }
            SimilarRow::Held(Wait::Wifi) => Some(("Waiting for Wi-Fi".to_owned(), false)),
            SimilarRow::Held(Wait::Connection) => {
                Some(("Waiting for a connection".to_owned(), false))
            }
            _ => None,
        }
    }

    /// One window downloads at a time: two would write the same files.
    fn another_window_fetches(&self, cx: &mut Context<Self>) -> bool {
        let me = cx.entity_id();
        cx.try_global::<Fetcher>()
            .and_then(|f| f.0.upgrade())
            .filter(|w| w.entity_id() != me)
            .is_some_and(|w| {
                let other = &w.read(cx).sync;
                other.embed_armed && other.embed != EmbedPhase::Ready
                    || other.embed == EmbedPhase::Downloading
            })
    }

    fn set_hold(&mut self, hold: Option<Wait>, cx: &mut Context<Self>) {
        if self.sync.hold != hold {
            self.sync.hold = hold;
            cx.notify();
        }
    }

    /// Nothing more is owed: the files are here, the row went off or the download failed for
    /// a reason another try would not change.
    pub(crate) fn similar_settled(&mut self) {
        if crate::delu_sync::prefs::get().similar_owed != Owed::No {
            let _ = crate::delu_sync::prefs::update(|p| p.similar_owed = Owed::No);
        }
        self.sync.hold = None;
    }

    /// Stops the running download, which removes what it wrote.
    pub(crate) fn similar_stop_download(&mut self) {
        if let Some(download) = self.sync.download.take() {
            download.cancel();
        }
    }

    /// The connection gave way: the download stays owed and goes on when there is one.
    pub(crate) fn similar_broke(&mut self, cx: &mut Context<Self>) {
        self.sync.embed = EmbedPhase::Off;
        self.sync.embed_armed = false;
        self.sync.embed_verifying = false;
        self.sync.broke_at_ms = crate::time::now_ms();
        self.sync.hold = Some(Wait::Connection);
        self.watch_link(cx);
        cx.notify();
    }

    /// Listens for changes of the connection, once for this window.
    fn watch_link(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.sync.link_watching, true) {
            return;
        }
        let mut changes = link::watch();
        cx.spawn(async move |this, cx| {
            while changes.next().await.is_some() {
                if this.update(cx, |w, cx| w.similar_drive(true, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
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
                w.similar_drive(false, cx);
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

    /// Both single switches are off: the model goes now, not at the next start.
    pub(crate) fn similar_unused(&mut self, cx: &mut Context<Self>) {
        crate::delu_sync::similar_model::release(cx);
        self.similar_stop_download();
        self.similar_settled();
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
            hold: None,
        }
    }

    #[test]
    fn a_download_that_waits_shows_the_row_on() {
        for wait in [Wait::Wifi, Wait::Connection] {
            let held = Similar {
                started: true,
                hold: Some(wait),
                ..facts()
            };
            assert_eq!(held.row(), SimilarRow::Held(wait));
            assert!(held.row().on());
            // Switched off, or with the files here, there is nothing to wait for.
            let off = Similar {
                wanted: false,
                ..held.clone()
            };
            assert!(!off.row().on());
            let kept = Similar {
                files: SimilarFiles::Kept,
                ..held
            };
            assert_eq!(kept.row(), SimilarRow::On { download: false });
        }
    }

    /// The rule of the six switches, for all 64 combinations, with no window: the Find
    /// similar notes row is on only when its press is on and a single switch is on; the
    /// agree row and the comparing follow from that. The UI test in `similar_off` keeps a
    /// pairwise set of these through the real screens.
    #[test]
    fn the_six_switches_agree_in_every_combination() {
        for n in 0..64u32 {
            let bit = |i: u32| n & (1 << i) != 0;
            let [row, topic, question, compare, ai, permission] =
                [bit(0), bit(1), bit(2), bit(3), bit(4), bit(5)];
            let case = format!(
                "row {row}, topic {topic}, question {question}, compare {compare}, AI {ai}, \
                 permission {permission}"
            );
            let mut p = Preferences::default();
            p.graph.similar = topic;
            p.graph.same_question = question;
            p.graph.set_ai_relations(compare);
            p.reader.tensions_row = true;
            p.reader.questions_enabled = false;
            // Compared on both rows: the pairs half decides when questions are off.
            assert_eq!(agree_on(&p), compare, "agree, pairs half only: {case}");
            assert_eq!(comparing_on(&p), compare, "comparing: {case}");
            p.reader.tensions_row = false;
            assert!(
                !agree_on(&p) && !comparing_on(&p),
                "row off mutes both: {case}"
            );

            // The similar row: wanted needs the press and a single switch; the device is
            // one that has the files, so nothing else changes the answer.
            let similar = Similar {
                wanted: row && (topic || question),
                files: SimilarFiles::Kept,
                device: MeaningSearch::Ready,
                ..facts()
            };
            let on = similar.row().on();
            assert_eq!(on, row && (topic || question), "the switch: {case}");

            // The agree row says: no AI, needs similar, or the switch itself.
            let mut p = Preferences::default();
            p.graph.set_ai_relations(compare);
            p.reader.tensions_row = true;
            p.reader.questions_enabled = false;
            let expected = match (ai, on) {
                (false, _) => AgreeRow::NoAi,
                (true, false) => AgreeRow::NeedsSimilar { on: compare },
                (true, true) => AgreeRow::Set { on: compare },
            };
            assert_eq!(
                agree_row(ai, similar.row(), &p),
                expected,
                "agree row: {case}"
            );
            // Nothing is sent unless every switch allows it.
            let sends = row && topic && compare && ai && permission;
            let allowed = on && topic && comparing_on(&p) && ai && permission;
            assert_eq!(allowed, sends, "sends: {case}");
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
