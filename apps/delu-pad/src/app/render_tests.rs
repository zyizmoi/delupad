//! Draws the main views of a real `Workspace` on GPUI's test platform, in a debug build, so the
//! debug_asserts GPUI only checks there (`.hover()` twice on one element, a second tooltip, ...)
//! fail `cargo test` instead of the owner's native debug build. The web build is release-like and
//! never trips them. The library is in memory (`TopFolders::transient`): nothing is read from or
//! written to a real library.
//!
//! `cargo test -p delu-pad --bin delu-pad app::render_tests`

mod a11y;
mod ai;

#[cfg(not(target_family = "wasm"))]
mod build_keychains;

#[cfg(not(target_family = "wasm"))]
mod build_libraries;

#[cfg(not(target_family = "wasm"))]
#[path = "render_tests/card_keys.rs"]
mod card_keys;

mod ai_page;
mod cards;

mod check_nav;
#[cfg(not(target_family = "wasm"))]
#[path = "render_tests/comment_undo.rs"]
mod comment_undo;

mod consent_press;
mod creation;

mod drag;

mod drafts;

mod drag_ink;
mod drag_layout;
mod drag_place;

mod drag_qa;

mod drag_v4;

mod dsync;

mod editor;

mod empty_states;

/// Every screen at every width, held to the fit rules (docs/development/testing.md).
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod fit;

mod formatting;

mod getting_started;
mod graph;

mod last_line;

mod held_keys;
mod held_outside;
#[path = "render_tests/held_platforms.rs"]
mod held_platforms;

mod hover_keys;
#[cfg(not(target_family = "wasm"))]
mod key_on_record;

mod history_scrub;

mod history_pick;

mod keyboard_ops;

mod merge_recovery;

mod menu_keys;

mod navigation;

mod new_note;

#[cfg(not(target_family = "wasm"))]
mod layers;

mod notes_kept;

mod one_yes;

mod overlap_marks;

mod paging;

mod palette;

#[cfg(feature = "perf-hud")]
mod perf_hud;

#[cfg(feature = "perf-hud")]
mod perf_hud_frame;

mod phone;

mod paper;
mod phone_selection;

mod reader_buttons;
mod reflow;
mod safe_areas;

#[cfg(feature = "devtools")]
mod region_counts;

mod settings;
#[cfg(not(target_os = "android"))]
mod share;

mod sidebar;
mod similar_load;
mod similar_off;

mod surfaces;

mod title_bar;
mod title_file;
mod title_travel;
mod window_controls;
mod window_frame;

use super::{OpenSettings, SaveStatus, View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::settings::Page;
use crate::shared_store::SharedStore;
use gpui::{
    Entity, KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput, TestAppContext, VisualTestContext,
    point, px, size,
};

/// How far the app's clock moves on for each frame a test draws: one refresh of a 60 Hz display.
/// A test display has no refresh of its own, and the time a draw took on the machine would make
/// every run different; the animations, the autoscroll and the holds read the clock, which moves
/// by this and by what a test advances.
const FRAME: std::time::Duration = std::time::Duration::from_millis(16);

/// A phone, a tablet and a desktop window.
const SIZES: [(f32, f32); 3] = [(390., 844.), (820., 1100.), (1360., 900.)];

thread_local! {
    /// Recent fixture libraries this thread made (A16-04): test threads are reused, so
    /// older ones are removed here instead of accumulating one per test. A test may
    /// hold several libraries at once (two top-level folders), so only dirs beyond
    /// the most recent few go — deleting the previous dir broke those tests.
    static PREVIOUS_TEST_DIRS: std::cell::RefCell<Vec<std::path::PathBuf>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Remember a just-created fixture library on this thread, removing only the
/// oldest retained ones (A16-04). Only this thread's earlier dirs go: other
/// threads and other test processes keep theirs.
fn track_test_dir(dir: &std::path::Path) {
    PREVIOUS_TEST_DIRS.with(|p| {
        let mut p = p.borrow_mut();
        p.push(dir.to_path_buf());
        while p.len() > 8 {
            let old = p.remove(0);
            // A folder a test froze and a panic left frozen cannot be
            // removed (its dirs refuse the unlink); the error was swallowed
            // and the path dropped from this list, so it stayed in the
            // shared temp dir forever and once blocked deleting a whole
            // worktree. Make it writable first (PermGuard below keeps new
            // freezes from needing this).
            make_removable(&old);
            let _ = std::fs::remove_dir_all(old);
        }
    });
}

/// Owner-writable again, recursively, so `remove_dir_all` can take the tree.
/// Never follows a link: a symlinked entry is left alone entirely (its
/// target may be a folder outside the test tree; `remove_dir_all` takes
/// the link itself without following, which is all that is wanted).
fn make_removable(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(meta) = std::fs::symlink_metadata(dir) else {
            return;
        };
        if meta.file_type().is_symlink() {
            return;
        }
        let add = if meta.is_dir() { 0o700 } else { 0o200 };
        let _ = std::fs::set_permissions(
            dir,
            std::fs::Permissions::from_mode(meta.permissions().mode() | add),
        );
        if meta.is_dir()
            && let Ok(entries) = std::fs::read_dir(dir)
        {
            for entry in entries.flatten() {
                make_removable(&entry.path());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

#[cfg(unix)]
mod make_removable_tests {
    use std::os::unix::fs::PermissionsExt;

    /// M2: a symlinked folder inside the tree being made removable keeps
    /// its target's permissions untouched (the link itself is all
    /// `remove_dir_all` takes, and it does not follow).
    #[test]
    fn make_removable_never_follows_a_symlink() {
        let base =
            std::env::temp_dir().join(format!("delu-make-removable-test-{}", std::process::id()));
        let victim = base.join("victim");
        let tree = base.join("tree");
        std::fs::create_dir_all(victim.join("sub")).expect("victim tree");
        std::fs::write(victim.join("sub/file.txt"), "x").expect("victim file");
        std::fs::create_dir_all(&tree).expect("tree");
        std::os::unix::fs::symlink(&victim, tree.join("link")).expect("the link");
        for p in [&victim, &victim.join("sub")] {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o500))
                .expect("victim dir frozen");
        }
        std::fs::set_permissions(
            victim.join("sub/file.txt"),
            std::fs::Permissions::from_mode(0o400),
        )
        .expect("victim file frozen");
        super::make_removable(&tree);
        for (p, mode) in [
            (&victim, 0o500),
            (&victim.join("sub"), 0o500),
            (&victim.join("sub/file.txt"), 0o400),
        ] {
            let got = std::fs::metadata(p)
                .expect("victim still there")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(got, mode, "{p:?} keeps its mode through the link");
        }
        super::make_removable(&base);
        std::fs::remove_dir_all(&base).expect("the tree removes");
    }
}

/// Permissions remembered and put back on drop, panic included. Unix only: Windows has no mode
/// bits and a read-only folder there still takes new files, so the tests that need a refused write
/// are `cfg(unix)`. Declare it
/// before freezing (and before anything that might panic), so the restore
/// runs when the test ends or unwinds, ahead of the temporary library's
/// removal above: a frozen folder left behind blocks deleting its tree.
#[cfg(unix)]
pub(crate) struct PermGuard {
    saved: Vec<(std::path::PathBuf, std::fs::Permissions)>,
}

#[cfg(unix)]
impl PermGuard {
    pub(crate) fn new() -> Self {
        Self { saved: Vec::new() }
    }

    /// Remember `path`'s permissions, then set `mode`.
    pub(crate) fn freeze(&mut self, path: &std::path::Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            self.saved.push((path.to_path_buf(), meta.permissions()));
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .expect("the freeze lands");
    }

    /// Put everything back now (a mid-test thaw); drop then has nothing left.
    pub(crate) fn thaw(&mut self) {
        for (path, perms) in self.saved.drain(..).rev() {
            let _ = std::fs::set_permissions(&path, perms);
        }
    }
}

#[cfg(unix)]
impl Drop for PermGuard {
    fn drop(&mut self) {
        self.thaw();
    }
}

/// What a render test changes on its own thread (the motion level, the system's reduced-motion
/// request, a frozen animation clock, a touch device), put back to the defaults when the guard goes,
/// at the end of the test or when it unwinds. These settings are thread-locals, and libtest reuses
/// its threads: a test that set one and panicked before its last line used to leave it set for the
/// next test on the thread, which then failed for no reason of its own. Only what this guard set is
/// put back, so a guard for the touch device inside a test with a frozen clock leaves the clock alone.
/// It is the RAII guard that `PermGuard` is for permissions. Make it first in the test.
#[must_use = "the settings are put back when this is dropped"]
#[derive(Default)]
pub(crate) struct Held {
    level: bool,
    reduced: bool,
    frozen: bool,
    reflow: bool,
    touch: bool,
}

impl Held {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Pin the Motion setting for this thread.
    pub(crate) fn level(mut self, level: crate::design::motion::Level) -> Self {
        crate::design::motion::set_test_level(Some(level));
        self.level = true;
        self
    }

    /// The system asks for reduced motion (or not).
    pub(crate) fn reduced(mut self, on: bool) -> Self {
        crate::design::motion::set_os_reduced(on);
        self.reduced = true;
        self
    }

    /// Every animation that begins from now on is pinned at `age` since its start.
    pub(crate) fn frozen(mut self, age: std::time::Duration) -> Self {
        crate::design::motion::freeze(Some(age));
        self.frozen = true;
        self
    }

    /// The app is a touch device (the phone shell), set before its window opens.
    pub(crate) fn touch_app(mut self, cx: &mut TestAppContext) -> Self {
        cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
        self.touch = true;
        self
    }

    /// The test sets the touch device itself, more than once; it is put back when the guard goes.
    pub(crate) fn touches(mut self) -> Self {
        self.touch = true;
        self
    }

    /// The words glide when the width changes (the animated re-wrap), which tests keep off by default.
    pub(crate) fn reflow(mut self) -> Self {
        crate::design::motion::set_reflow_for_test(true);
        self.reflow = true;
        self
    }

    /// The same, for a guard that is already held (a scene whose "phone" step comes later).
    pub(crate) fn set_touch(&mut self, cx: &mut VisualTestContext) {
        cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
        self.touch = true;
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.level {
            crate::design::motion::set_test_level(None);
        }
        if self.reduced {
            crate::design::motion::set_os_reduced(false);
        }
        if self.frozen {
            crate::design::motion::freeze(None);
        }
        if self.reflow {
            crate::design::motion::set_reflow_for_test(false);
        }
        if self.touch {
            crate::delu_mobile::clear_touch_for_test();
        }
    }
}

/// What a [`Harness`] opens with.
#[derive(Clone, Copy)]
pub(crate) struct Setup<'t> {
    /// A touch device: the phone shell.
    pub touch: bool,
    /// The Motion level, or the setting's own.
    pub level: Option<crate::design::motion::Level>,
    /// The system asks for reduced motion.
    pub reduced: bool,
    /// Animations pinned at this age since they began.
    pub frozen: Option<std::time::Duration>,
    /// The window's size, drawn once when it opens.
    pub size: (f32, f32),
    /// The note's Markdown (named Parking), or the usual one-paragraph note.
    pub note: Option<&'t str>,
}

impl Default for Setup<'_> {
    fn default() -> Self {
        Self {
            touch: false,
            level: None,
            reduced: false,
            frozen: None,
            size: (1440., 900.),
            note: None,
        }
    }
}

/// A window over a temporary library, with the thread's settings held by a [`Held`]: the one way
/// a render test opens, sets what it needs and cannot forget to put it back.
///
/// ```ignore
/// let h = Harness::open(cx, Setup { touch: true, size: (390., 844.), ..Setup::default() });
/// let (ws, cx) = (h.ws.clone(), &mut *h.cx);
/// ```
pub(crate) struct Harness<'a> {
    pub ws: Entity<Workspace>,
    pub cx: &'a mut VisualTestContext,
    _held: Held,
}

impl<'a> Harness<'a> {
    /// Sets `setup` on this thread, opens the window and draws it once at `setup.size`.
    pub(crate) fn open(cx: &'a mut TestAppContext, setup: Setup<'_>) -> Self {
        let mut held = Held::new().reduced(setup.reduced);
        if let Some(level) = setup.level {
            held = held.level(level);
        }
        if let Some(age) = setup.frozen {
            held = held.frozen(age);
        }
        if setup.touch {
            held = held.touch_app(cx);
        }
        let (ws, cx) = match setup.note {
            Some(text) => open_with_text(cx, text),
            None => open_with_note(cx),
        };
        draw(cx, &ws, setup.size);
        Self {
            ws,
            cx,
            _held: held,
        }
    }
}

#[cfg(test)]
mod held_tests {
    use super::*;
    use crate::design::motion::{self, Level};

    /// A test that sets motion state and panics leaves nothing set for the next one on its thread.
    #[test]
    fn held_state_is_put_back_when_the_test_panics() {
        let crashed = std::panic::catch_unwind(|| {
            let _held = Held::new()
                .level(Level::Off)
                .reduced(true)
                .frozen(std::time::Duration::from_millis(500));
            assert_eq!(motion::level(), Level::Off);
            panic!("a test that fails before its last line");
        });
        assert!(crashed.is_err());
        assert_ne!(
            motion::level(),
            Level::Off,
            "the setting's own level is back"
        );
    }

    /// A guard puts back only what it set: an inner one for the touch device leaves an outer
    /// guard's level alone.
    #[test]
    fn a_guard_puts_back_only_what_it_set() {
        let _outer = Held::new().level(Level::Gentle);
        drop(Held::new());
        assert_eq!(motion::level(), Level::Gentle);
    }
}

/// Widths to draw a layout at: every `step` px, and every px where the layout changes form.
///
/// A bar or a page is laid out in pieces: between two widths where it changes form (a label folds, a
/// control is dropped or comes back, a sidebar docks), every position moves by at most the change of
/// width. So a rule that holds at the ends of a piece and at a step of `step` px between holds in the
/// piece, and the risk sits at the walls between pieces (a switch point a few pixels off leaves a band
/// where a control is pushed out). `at(w)` draws the window `w` px wide, asserts what the test asserts
/// there, and returns what it drew: for each control, whether it is drawn and how wide.
///
/// Two walks, both from the narrowest width up, as a window is dragged wider: the first at every `step`
/// finds the steps between which the form changes; the second draws the steps again and every width
/// inside those. The order matters: the window keeps state between widths (the sidebar the window
/// closed for lack of room stays closed until the room is back), so a width drawn out of order, by
/// halving, is not the width a person reaches. Returns how many draws that took. A sweep of every pixel
/// drew 1,001 widths for each of the 24 mixes of the Graph's bar (24,024 draws, over a minute in one
/// test); this draws the same breakpoints, and every pixel at each, in about a tenth of that.
pub(crate) fn sweep_widths(
    lo: u32,
    hi: u32,
    step: u32,
    mut at: impl FnMut(u32) -> Vec<(bool, f32)>,
) -> usize {
    // A control drawn in one form and not in the other, or one whose width changed by more than the
    // window's own change (a flexible control grows with the window, a folded label jumps).
    fn differ(a: &[(bool, f32)], b: &[(bool, f32)], by: u32) -> bool {
        let by = f32::from(u16::try_from(by).unwrap_or(u16::MAX));
        a.len() != b.len()
            || a.iter()
                .zip(b)
                .any(|((da, wa), (db, wb))| da != db || (*da && *db && (wa - wb).abs() > by + 1.5))
    }
    let mut samples: Vec<u32> = (lo..=hi).step_by(step.max(1) as usize).collect();
    if samples.last() != Some(&hi) {
        samples.push(hi);
    }
    let mut draws = 0;
    let mut forms = Vec::with_capacity(samples.len());
    for &w in &samples {
        forms.push(at(w));
        draws += 1;
    }
    let mut widths = Vec::new();
    for (i, pair) in samples.windows(2).enumerate() {
        widths.push(pair[0]);
        if differ(&forms[i], &forms[i + 1], pair[1] - pair[0]) {
            widths.extend(pair[0] + 1..pair[1]);
        }
    }
    widths.push(hi);
    for w in widths {
        at(w);
        draws += 1;
    }
    draws
}

#[cfg(test)]
mod sweep_tests {
    use super::sweep_widths;

    /// A bar that drops its pen below 837 and folds a label below 1000 (a 40 px jump), with a
    /// flexible control that grows with the window.
    fn bar(w: u32) -> Vec<(bool, f32)> {
        vec![
            (w >= 837, 28.),
            (true, if w >= 1000 { 120. } else { 80. }),
            (true, w as f32 / 3.),
        ]
    }

    #[test]
    fn the_sweep_draws_every_width_at_each_change_of_form() {
        let mut seen = Vec::new();
        let count = sweep_widths(600, 1600, 20, |w| {
            seen.push(w);
            bar(w)
        });
        for w in (821..=837).chain(981..=1000) {
            assert!(seen.contains(&w), "{w} drawn: {seen:?}");
        }
        assert!(seen.contains(&600) && seen.contains(&1600), "both ends");
        assert_eq!(count, seen.len());
        assert!(count < 200, "a tenth of 1,001 draws, not all: {count}");
    }

    /// The window keeps state between widths, so a walk must go up, in each of its two passes.
    #[test]
    fn each_walk_goes_up_as_a_dragged_window_does() {
        let mut seen = Vec::new();
        sweep_widths(600, 1600, 20, |w| {
            seen.push(w);
            bar(w)
        });
        let (first, second) = seen.split_at(51);
        assert!(
            first.windows(2).all(|p| p[0] < p[1]),
            "the first walk: {first:?}"
        );
        assert!(second.windows(2).all(|p| p[0] < p[1]), "the second walk");
    }

    #[test]
    fn a_bar_that_never_changes_form_is_drawn_at_the_steps_only() {
        let count = sweep_widths(600, 1600, 20, |w| vec![(true, w as f32 / 2.)]);
        assert_eq!(count, 102);
    }

    #[test]
    fn the_last_step_is_the_top_even_when_it_is_not_a_multiple() {
        let mut seen = Vec::new();
        sweep_widths(600, 1010, 20, |w| {
            seen.push(w);
            vec![(true, 1.)]
        });
        assert_eq!(seen.last(), Some(&1010));
        assert_eq!(seen.iter().filter(|w| **w == 1010).count(), 2);
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    crate::test_state::fresh(cx);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
        crate::regions::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
    });
    cx.add_window_view(Workspace::new)
}

fn draw(cx: &mut VisualTestContext, ws: &Entity<Workspace>, (w, h): (f32, f32)) {
    cx.simulate_resize(size(px(w), px(h)));
    // The window draws its own root (deferred draws such as the palette need the real frame).
    ws.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    // A frame can ask for the next one (a viewport change's layout, a slide, a glide, the
    // margin's measure, a deferred relayout), and a task a frame queued can land while the next
    // frame draws. The browser's loop delivers all of them; a test's does not unless asked, so
    // deliver everything the page asked for before this helper returns. A test that measures, or
    // presses the pointer, after a single frame then reads geometry that a later frame moves,
    // which is how five text-drag render tests failed only under load: how fast the machine took
    // the frames decided which of them had landed (a deferred relayout or a reveal's scroll).
    for _ in 0..16 {
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if ran == 0 {
            break;
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    // One refresh of the display, however many frames the page asked for to settle its layout.
    crate::clock::advance(FRAME);
}

/// One frame as the app's loop draws it: only the views that were told they changed. No resize,
/// so a cached child that was never notified keeps last frame's paint (the phone's handles).
fn plain_frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    crate::clock::advance(FRAME);
}

/// Frames only as the app asks for them: a window it marked as changed is drawn (the test app does
/// that as each update ends) and its next-frame callbacks run. Nothing is notified or drawn for it.
pub(super) fn asked(cx: &mut VisualTestContext) {
    for _ in 0..64 {
        cx.run_until_parked();
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if ran == 0 {
            break;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
    }
}

/// A whole press: `simulate_keystrokes` sends only the key down, and a row is clicked on the
/// release (GPUI's keyboard click).
pub(super) fn press(cx: &mut VisualTestContext, key: &'static str) {
    let stroke = Keystroke::parse(key).expect("a keystroke");
    cx.update(|window, cx| {
        for event in [
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: stroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            PlatformInput::KeyUp(KeyUpEvent { keystroke: stroke }),
        ] {
            window.dispatch_event(event, cx);
        }
    });
    asked(cx);
}

/// Whether an open menu has the keys.
pub(super) fn menu_has_keys(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| crate::design::menu::menu_has_focus(window))
}

/// QA 49: a fixed number of draws is not a wait. The Graph builds and lays out on the background
/// executor, so a loaded machine can still be mid-build when a test reads the canvas. Draw until
/// the model is ready and its layout has landed (bounded; a 1 ms real sleep lets the layout thread
/// run between draws).
fn draw_graph_until_ready(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
    use crate::delu_graph::model::Phase;
    for _ in 0..1000 {
        draw(cx, ws, size);
        let settled = ws.read_with(cx, |w, cx| {
            let g = w.graph.read(cx);
            let st = g.status();
            // ready, and no layout running or about to (the build schedules one after install):
            // a scene from a half-laid graph draws a few labels and no more
            st.phase == Phase::Ready && !st.layout_hot && !g.positions().is_empty()
        });
        if settled {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the Graph did not build and lay out");
}

/// [`draw_graph_until_ready`] for what reads the built graph with the Graph shut, the Connections
/// panel above all: only the open Graph asks for a layout, so there is none to wait for.
fn draw_until_graph_built(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
    use crate::delu_graph::model::Phase;
    for _ in 0..1000 {
        draw(cx, ws, size);
        if ws.read_with(cx, |w, cx| w.graph.read(cx).status().phase == Phase::Ready) {
            draw(cx, ws, size);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the graph did not build");
}

/// Debug-build overflow check: the child's painted box must lie inside its parent's, with half a
/// pixel of slack for the layout's rounding. Tagged selectors only; a text run GPUI paints has no
/// box of its own, so the pair is the nearest box that clips it.
fn assert_inside(cx: &mut VisualTestContext, parent: &'static str, child: &'static str) {
    let p = cx
        .debug_bounds(parent)
        .unwrap_or_else(|| panic!("{parent} is drawn"));
    let c = cx
        .debug_bounds(child)
        .unwrap_or_else(|| panic!("{child} is drawn inside {parent}"));
    assert!(
        c.origin.x >= p.origin.x - px(0.5)
            && c.origin.y >= p.origin.y - px(0.5)
            && c.right() <= p.right() + px(0.5)
            && c.bottom() <= p.bottom() + px(0.5),
        "{child} paints outside {parent}: {c:?} in {p:?}"
    );
}

/// A note of twelve paragraphs, enough for the page to scroll.
fn long_note() -> String {
    let mut s = String::from("# Parking\n\n");
    for i in 0..12 {
        s.push_str(&format!(
            "Paragraph {i}: cities keep copying the same parking quota from each other and nobody checks the numbers.\n\n"
        ));
    }
    s
}

/// A note's selection as (anchor unit, anchor offset, head unit, head offset): block ids are new
/// on every load, so a reloaded note is compared by unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NoteSel {
    anchor: (usize, usize),
    head: (usize, usize),
}

/// The open note's selection and its top row.
fn note_place(w: &Workspace, cx: &gpui::App) -> (NoteSel, Option<(usize, f32)>) {
    let ed = w.editor.clone().expect("the note is open");
    let e = ed.read(cx);
    let at = |p: delu_doc::editor::core::Pos| {
        e.core
            .units()
            .iter()
            .position(|u| u.id == p.block)
            .map(|i| (i, p.offset))
            .unwrap_or((usize::MAX, p.offset))
    };
    (
        NoteSel {
            anchor: at(e.core.sel.anchor),
            head: at(e.core.sel.head),
        },
        e.scroll_top(),
    )
}

/// A selection across words of one paragraph, and the page scrolled to `item` (the title is 0).
fn set_note_place(ws: &Entity<Workspace>, cx: &mut VisualTestContext, words: &str, item: usize) {
    select_words(ws, cx, words);
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.page.scroll_to(gpui::ListOffset {
                item_ix: item,
                offset_in_item: px(0.),
            });
            cx.notify();
        });
    });
    ws.update(cx, |_, cx| cx.notify());
}

/// The open note's editor has the focus handle (the caret is drawn, and on Android the IME is
/// reconciled from this).
fn editor_focused(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .is_some_and(|ed| ed.read(cx).focus.is_focused(window))
        })
    })
}

/// Where a finger lands on the phone's Graph: the centre of its painted canvas (a pan), or the
/// first painted note in its last frame (a tap; the frame's points are canvas-local). Also the
/// canvas's window origin and width, so a test can check the point is inside it.
fn phone_graph_point(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    node: bool,
) -> (gpui::Point<gpui::Pixels>, gpui::Point<gpui::Pixels>, f32) {
    ws.read_with(cx, |w, _| {
        let origin = w.gx.origin.get();
        let size = w.gx.size.get();
        assert!(
            size[0] > 100. && size[1] > 100.,
            "the canvas was painted: {size:?}"
        );
        let at = if node {
            let f = w.gx.frame.borrow();
            let n = f
                .as_ref()
                .and_then(|f| f.nodes.iter().find(|n| !n.style.is_fold()))
                .expect("a painted note");
            gpui::point(px(origin[0] + n.p[0]), px(origin[1] + n.p[1]))
        } else {
            gpui::point(px(origin[0] + size[0] / 2.), px(origin[1] + size[1] / 2.))
        };
        (at, gpui::point(px(origin[0]), px(origin[1])), size[0])
    })
}

/// A render test's touch device: the phone shell, and whether a hardware keyboard has been seen
/// (a physical key pressed since the on-screen keyboard last opened, design-notes 11.9).
fn touch_device(cx: &mut TestAppContext, hardware_keyboard: bool) {
    cx.update(|cx| {
        crate::delu_mobile::set_touch_for_test(cx, true);
        if hardware_keyboard {
            let mut env = *cx.global::<crate::delu_mobile::Env>();
            env.input.physical_key();
            cx.set_global(env);
        }
    });
}

/// `n` open comments on the note, as the reader holds them: nothing is typed or saved.
fn seed_comments(ws: &Entity<Workspace>, cx: &mut VisualTestContext, n: usize) {
    ws.update(cx, |w, cx| {
        for i in 0..n {
            w.reader.cards.push(crate::delu_reader::state::Card {
                id: format!("seeded-{i}"),
                kind: delu_annot::Kind::Comment,
                label: "Note",
                fallacy: None,
                title: "A comment".into(),
                body: "One line beside the text.".into(),
                hint: None,
                question: None,
                sources: vec![],
                state: delu_annot::State::Open,
                thread: vec![],
                quote: "parking".into(),
                block: None,
                model: "mock".into(),
                at: 0,
            });
        }
        cx.notify();
    });
}

/// A window with one real note open (a temporary library, never a user's), the caret in it.
fn open_with_note(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    open_library(cx, &["Parking"])
}

/// The same with two notes.
fn open_with_two_notes(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    open_library(cx, &["Parking", "Newsletter"])
}

fn open_library<'a>(
    cx: &'a mut TestAppContext,
    names: &[&str],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let files: Vec<(String, String)> = names
        .iter()
        .map(|n| {
            (
                (*n).to_owned(),
                format!("# {n}\n\nCities copy the same parking quota.\n"),
            )
        })
        .collect();
    open_files(cx, &files)
}

/// [`open_with_note`] over a note of the given Markdown, named Parking.
fn open_with_text<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_files(cx, &[("Parking".to_owned(), text.to_owned())])
}

/// A window over a temporary library of these notes (name, Markdown), the first one open.
fn open_files<'a>(
    cx: &'a mut TestAppContext,
    files: &[(String, String)],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_files_with(cx, files, true)
}

/// [`open_files`], with the first note open or none (a window that landed on a page, as a reload does).
fn open_files_with<'a>(
    cx: &'a mut TestAppContext,
    files: &[(String, String)],
    open_first: bool,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_files_prepared(cx, files, open_first, |_| {})
}

/// [`open_files_with`], with `prepare` run on the app after the test state is fresh and before
/// the window opens: a relaunch with its settings and key store already in place.
fn open_files_prepared<'a>(
    cx: &'a mut TestAppContext,
    files: &[(String, String)],
    open_first: bool,
    prepare: impl FnOnce(&mut gpui::App),
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    crate::test_state::fresh(cx);
    let dir =
        std::env::temp_dir().join(format!("delu-voice-test-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).expect("temp library");
    track_test_dir(&dir);
    for (name, text) in files {
        // a name that starts with a dot is a library file as it is (`.delu/folder-order`)
        let path = if name.starts_with('.') || name.ends_with(".xml") {
            dir.join(name)
        } else {
            dir.join(format!("{name}.md"))
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("folder");
        }
        std::fs::write(path, text).expect("note");
    }
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
        crate::regions::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>().add_folder(&dir).expect("added");
        prepare(cx);
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    if open_first {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                let id = w
                    .entries
                    .iter()
                    .next()
                    .map(|e| e.id.clone())
                    .expect("the note is listed");
                w.open(&id, window, cx);
            })
        });
        cx.run_until_parked();
    }
    #[cfg(not(target_family = "wasm"))]
    mock_bridge(&ws, cx);
    (ws, cx)
}

#[cfg_attr(
    not(feature = "voice"),
    allow(dead_code, reason = "the voice filing tests speak this paragraph")
)]
const WORDS: &str =
    "Cities keep copying the same parking quota from each other and nobody checks the numbers.";

/// A library with one note in a subfolder, open (voice filing tests).
fn open_in_subfolder(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    &mut VisualTestContext,
    std::path::PathBuf,
) {
    open_in_subfolder_titled(cx, "Parking")
}

/// [`open_in_subfolder`] with a chosen title for the note in Essays.
fn open_in_subfolder_titled<'a>(
    cx: &'a mut TestAppContext,
    title: &str,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    std::path::PathBuf,
) {
    let root = format!("delu-voice-test-{}", uuid::Uuid::new_v4().simple());
    open_in_subfolder_root(cx, &root, title)
}

/// [`open_in_subfolder_titled`] with a chosen name for the library's top folder, the one the
/// crumb shows: the bar's width walk needs short and long ones.
fn open_in_subfolder_root<'a>(
    cx: &'a mut TestAppContext,
    root: &str,
    title: &str,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    std::path::PathBuf,
) {
    crate::test_state::fresh(cx);
    // The top folder's name is the crumb's; the parent keeps parallel tests apart.
    let parent = std::env::temp_dir().join(format!("delu-bar-{}", uuid::Uuid::new_v4().simple()));
    let dir = parent.join(root);
    std::fs::create_dir_all(dir.join("Essays")).expect("temp library");
    track_test_dir(&parent);
    // the title is the file's name in this library (a note's Markdown keeps no title in front
    // matter), so a long title means a long file name, as the demo library's fixture has
    std::fs::write(
        dir.join(format!("Essays/{title}.md")),
        format!("# {title}\n\nCities copy the same parking quota.\n"),
    )
    .expect("note");
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
        crate::regions::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>().add_folder(&dir).expect("added");
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let id = w
                .entries
                .iter()
                .find(|e| e.meta.rel.ends_with(&format!("/{title}.md")))
                .map(|e| e.id.clone())
                .expect("the note is listed");
            w.open(&id, window, cx);
        })
    });
    cx.run_until_parked();
    (ws, cx, dir)
}

/// A second press on a menu's trigger closes the menu, and the click that follows does not open it
/// again: the outside-press dismissal leaves the trigger's own press alone (`Popover::dismiss`).
fn second_press_closes(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    size: (f32, f32),
    trigger: impl Fn(&Workspace) -> Option<gpui::Bounds<gpui::Pixels>>,
    open: impl Fn(&Workspace) -> bool,
) {
    second_press_closes_by(ws, cx, size, |w, _| trigger(w), |w, _| open(w))
}

/// [`second_press_closes`] for a trigger whose state lives outside the Workspace (a global).
fn second_press_closes_by(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    size: (f32, f32),
    trigger: impl Fn(&Workspace, &gpui::App) -> Option<gpui::Bounds<gpui::Pixels>>,
    open: impl Fn(&Workspace, &gpui::App) -> bool,
) {
    // one resize, then frames at that size: a resize closes the model list (`close_model_menu`)
    draw(cx, ws, size);
    let frame = |cx: &mut VisualTestContext, ws: &Entity<Workspace>| {
        ws.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    };
    let at = ws
        .read_with(cx, |w, cx| trigger(w, cx))
        .expect("the trigger was drawn")
        .center();
    // a frame between the press and the release, as a browser draws one
    let click = |cx: &mut VisualTestContext| {
        let m = gpui::Modifiers::none();
        cx.simulate_mouse_move(at, None, m);
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, m);
        frame(cx, ws);
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, m);
        frame(cx, ws);
    };
    click(cx);
    assert!(
        ws.read_with(cx, |w, cx| open(w, cx)),
        "one press opens it, and it is still open once the click is done"
    );
    click(cx);
    assert!(
        !ws.read_with(cx, |w, cx| open(w, cx)),
        "the second press closes it and the click does not reopen it"
    );
}

fn open_page(ws: &Entity<Workspace>, cx: &mut VisualTestContext, name: &str, sidebar: bool) {
    ws.update(cx, |v, cx| {
        v.sidebar_open = sidebar;
        match name {
            "note" => v.show_view(View::Doc, cx),
            "folder" => v.show_view(View::Folder, cx),
            "trash" => v.show_view(View::Trash, cx),
            "settings" => v.open_settings(Page::General, cx),
            "graph" => v.gx_open(Mode::Graph, cx),
            "table" => v.gx_open(Mode::Table, cx),
            _ => v.gx_open(Mode::Tensions, cx),
        }
        cx.notify();
    });
}

/// Web QA 63: during the desktop sidebar's opening the breadcrumb moved right of its place and
/// printed over the reader status ("Delu · read to ¶N · N notes"). The bar's leading cluster takes
/// its travel back as a right margin, so the crumb ends where the status starts. Frame by frame at
/// one width, both directions: the crumb row (folder, chevron and title), its words and the status
/// never share a pixel.
fn crumb_frames_keep_clear_of_the_status(cx: &mut TestAppContext, width: f32) {
    let text = include_str!(
        "../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
    );
    let (ws, cx) = open_files(
        cx,
        &[(
            "Essays/Stop making cities build parking".to_owned(),
            text.to_owned(),
        )],
    );
    // the first entry of a library with a folder can be the folder's own page; open the note
    ws.update_in(cx, |w, window, cx| {
        let id = w
            .entries
            .iter()
            .find(|e| e.meta.rel.ends_with("/Stop making cities build parking.md"))
            .map(|e| e.id.clone())
            .expect("the note is listed");
        w.open(&id, window, cx);
    });
    cx.run_until_parked();
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    let at = (width, 900.);
    draw(cx, &ws, at);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
    }
    cx.run_until_parked();
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = true;
    });
    draw(cx, &ws, at);
    struct BarFrame {
        bar: Option<gpui::Bounds<gpui::Pixels>>,
        row: Option<gpui::Bounds<gpui::Pixels>>,
        folder: Option<gpui::Bounds<gpui::Pixels>>,
        title: Option<gpui::Bounds<gpui::Pixels>>,
        status: Option<gpui::Bounds<gpui::Pixels>>,
    }
    let one = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        cx.update(|window, _| {
            let get = |name: &str| window.debug_bounds(name);
            BarFrame {
                bar: get("top-bar"),
                row: get("top-bar-crumb-row"),
                folder: get("top-bar-crumb"),
                title: get("top-bar-title"),
                status: get("reader-status"),
            }
        })
    };
    let check = |f: &BarFrame, what: &str| {
        let (Some(row), Some(title), Some(status)) = (f.row, f.title, f.status) else {
            panic!(
                "{width} {what}: the bar's boxes are not all drawn: bar {:?}, crumb row {:?}, \
                 folder {:?}, title {:?}, status {:?}",
                f.bar, f.row, f.folder, f.title, f.status
            );
        };
        assert!(
            row.right() <= status.left(),
            "{width} {what}: the crumb is over the status: {row:?} vs {status:?}"
        );
        assert!(
            title.right() <= status.left(),
            "{width} {what}: the title is over the status: {title:?} vs {status:?}"
        );
        if let Some(folder) = f.folder {
            assert!(
                folder.right() <= status.left(),
                "{width} {what}: the folder is over the status: {folder:?} vs {status:?}"
            );
        }
    };
    check(&one(cx), "closed rest");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    for ms in (0..=304).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        check(&one(cx), &format!("open {ms}"));
    }
    crate::design::motion::freeze(None);
    draw(cx, &ws, at);
    check(&one(cx), "open rest");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    for ms in (0..=304).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        check(&one(cx), &format!("close {ms}"));
    }
    crate::design::motion::freeze(None);
    draw(cx, &ws, at);
    check(&one(cx), "closed again");
}

/// One frame of the sidebar's move, from what the window painted: the panel (its background is
/// the panel's own box), the page's paper, the bar's leading items and the page's content.
#[derive(Clone, Debug)]
struct SideMoveFrame {
    panel: Option<gpui::Bounds<gpui::Pixels>>,
    page: Option<gpui::Bounds<gpui::Pixels>>,
    /// The bar's controls and the page's content, by selector (the toggle has its own field).
    /// The flag says the item sits in the top bar, where the traffic lights are.
    items: Vec<(&'static str, gpui::Bounds<gpui::Pixels>, bool)>,
    toggle: Option<gpui::Bounds<gpui::Pixels>>,
    /// The bar's title, for the landing check.
    title: Option<gpui::Bounds<gpui::Pixels>>,
    /// The crumb row's origin (the folder when it shows, the title otherwise): the
    /// part that glides. The folder's own width is a plan decision and may fold.
    row: Option<gpui::Bounds<gpui::Pixels>>,
    p: f32,
    sb_w: f32,
    beside: bool,
    moving: bool,
}

/// [`the_sidebar_panel_and_the_page_move_as_one_surface`] at one width: the Pinned page
/// (`pinned=true`) or a note, the sidebar open then closed then opened, the dev clock
/// stepped 16 ms at a time.
fn sidebar_frames_keep_their_edge(cx: &mut TestAppContext, width: f32, pinned: bool) {
    let (ws, cx) = open_with_two_notes(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = true;
        if pinned {
            w.show_view(View::Quick(crate::delu_shell::Quick::Pinned), cx);
        }
    });
    cx.run_until_parked();
    draw(cx, &ws, (width, 900.));
    let at = (width, 900.);
    // (selector, in the bar where the traffic lights are)
    let selectors: &[(&'static str, bool)] = if pinned {
        &[
            ("pinned-heading", false),
            ("pinned-cols", false),
            ("page-title", true),
            ("nav-back", true),
            ("nav-fwd", true),
        ]
    } else {
        &[
            ("page-text", false),
            ("top-bar-title", true),
            ("top-bar-crumb-row", true),
            ("reader-status", true),
            ("nav-back", true),
            ("nav-fwd", true),
        ]
    };
    let title_selector = if pinned {
        "page-title"
    } else {
        "top-bar-title"
    };
    let one = |cx: &mut VisualTestContext| -> SideMoveFrame {
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        let (p, sb_w, beside, moving) = (
            crate::delu_mobile::metrics::sidebar_p(),
            crate::delu_mobile::metrics::sidebar_w(),
            crate::delu_mobile::metrics::beside(),
            crate::delu_mobile::metrics::sidebar_moving(),
        );
        let get = |cx: &mut VisualTestContext, name: &str| {
            cx.update(|window, _| window.debug_bounds(name))
        };
        let items = selectors
            .iter()
            .filter_map(|(name, bar)| get(cx, name).map(|b| (*name, b, *bar)))
            .collect();
        SideMoveFrame {
            panel: get(cx, "sidebar-panel"),
            page: get(cx, "page"),
            items,
            toggle: get(cx, "sidebar-toggle"),
            title: get(cx, title_selector),
            row: get(cx, "top-bar-crumb-row").or(get(cx, title_selector)),
            p,
            sb_w,
            beside,
            moving,
        }
    };
    let label = |what: &str| {
        format!(
            "{width} {what} ({})",
            if pinned { "Pinned" } else { "note" }
        )
    };
    let check = |f: &SideMoveFrame, what: &str| {
        let inset = crate::design::chrome::leading_inset();
        if let Some(panel) = f.panel {
            assert!(
                (f32::from(panel.size.width) - f.sb_w).abs() <= 1.5,
                "{}: the panel is not its width: {panel:?} vs {}",
                label(what),
                f.sb_w
            );
            // The drawer's edge: the panel's own background moves with the move's progress.
            let edge = if f.beside {
                f.sb_w * (1. - f.p)
            } else {
                f.sb_w * f.p
            };
            assert!(
                (f32::from(panel.right()) - edge).abs() <= 1.5,
                "{}: the panel's background is not the drawer's edge: {panel:?} against {edge:.1} (p {:.3}, beside {})",
                label(what),
                f.p,
                f.beside
            );
        }
        let page = f
            .page
            .unwrap_or_else(|| panic!("{}: the page", label(what)));
        assert!(
            (f32::from(page.right()) - width).abs() <= 1.5,
            "{}: the page ends at {page:?}, the window at {width}",
            label(what)
        );
        if let Some(panel) = f.panel {
            assert!(
                page.left() <= panel.right() + px(1.),
                "{}: the window's grey shows between the panel and the page: panel {panel:?}, page {page:?}",
                label(what)
            );
        }
        for (name, b, bar) in &f.items {
            if *bar {
                assert!(
                    f32::from(b.left()) >= inset - 0.5,
                    "{}: {name} is in the traffic lights: {b:?}, inset {inset}",
                    label(what)
                );
            }
            if let Some(panel) = f.panel {
                assert!(
                    b.left() >= panel.right() - px(0.5),
                    "{}: {name} paints over the sidebar: {b:?}, panel {panel:?}",
                    label(what)
                );
            }
        }
        if let Some(toggle) = f.toggle {
            assert!(
                (f32::from(toggle.left()) - inset).abs() <= 1.,
                "{}: the toggle left the lights' inset: {toggle:?} vs {inset}",
                label(what)
            );
        }
    };
    let walk = |cx: &mut VisualTestContext, what: &str, out: bool| {
        let mut frames: Vec<SideMoveFrame> = Vec::new();
        for ms in (0..=304).step_by(16) {
            crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
            let f = one(cx);
            check(&f, &format!("{what} {ms}"));
            if let Some(now) = f.row
                && let Some(before) = frames.last().and_then(|last| last.row)
            {
                if out {
                    assert!(
                        now.left() <= before.left() + px(0.01),
                        "{}: the title went back at {ms} ms: {before:?} -> {now:?}",
                        label(what)
                    );
                } else {
                    assert!(
                        now.left() >= before.left() - px(0.01),
                        "{}: the title went back at {ms} ms: {before:?} -> {now:?}",
                        label(what)
                    );
                }
            }
            frames.push(f);
        }
        frames
    };
    // At rest, open: the panel is the sidebar, the page starts at its edge.
    let open_rest = one(cx);
    check(&open_rest, "open rest");
    assert!(
        open_rest.panel.is_some(),
        "the open sidebar is drawn: {:?}",
        open_rest.panel
    );
    // Closing, then the landing.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let closing = walk(cx, "close", true);
    crate::design::motion::freeze(None);
    draw(cx, &ws, at);
    let closed_rest = one(cx);
    check(&closed_rest, "closed rest");
    assert_eq!(closed_rest.panel, None, "the sidebar is gone at rest");
    assert_eq!(
        closing[0].row.map(|b| b.left()),
        open_rest.row.map(|b| b.left()),
        "{}: the close moved the bar on its first frame",
        label("close 0")
    );
    let landed = closing
        .iter()
        .rev()
        .find(|f| f.moving)
        .expect("a moving frame");
    assert!(
        (landed.row.unwrap().left() - closed_rest.row.unwrap().left()).abs() <= px(1.),
        "{}: the bar's row stepped on the landing frame: {:?} -> {:?}",
        label("close"),
        landed.row,
        closed_rest.row
    );
    // Opening: the same, backwards, from where the close landed.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let opening = walk(cx, "open", false);
    crate::design::motion::freeze(None);
    draw(cx, &ws, at);
    let open_again = one(cx);
    check(&open_again, "open rest again");
    assert_eq!(
        opening[0].row.map(|b| b.left()),
        closed_rest.row.map(|b| b.left()),
        "{}: the open moved the bar on its first frame",
        label("open 0")
    );
    let landed = opening
        .iter()
        .rev()
        .find(|f| f.moving)
        .expect("a moving frame");
    assert!(
        (landed.row.unwrap().left() - open_again.row.unwrap().left()).abs() <= px(1.),
        "{}: the bar's row stepped on the landing frame: {:?} -> {:?}",
        label("open"),
        landed.row,
        open_again.row
    );
    assert_eq!(
        open_again.title,
        open_rest.title,
        "{}: opened is where it started",
        label("open")
    );
    assert_eq!(
        open_again.panel.map(|p| p.size),
        open_rest.panel.map(|p| p.size),
        "{}: the panel is back at its place and size",
        label("open")
    );
}

/// The editor's text as Markdown, as the reader's mirror gets it.
fn note_markdown(w: &Workspace, cx: &gpui::App) -> String {
    w.reader_note(cx).expect("a note is open").1
}

/// Puts the caret (or the selection) of the open editor on `words` of the body block that holds
/// them, by the editor's own block ids.
fn select_words(ws: &Entity<Workspace>, cx: &mut VisualTestContext, words: &str) {
    use delu_doc::editor::core::{Pos, Selection};
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            let mut at = None;
            e.core.doc.for_each_block(|b| {
                if let Some(i) = b.text.text.find(words) {
                    at = Some((b.id, i));
                }
            });
            let (id, i) = at.expect("the words are in a block");
            e.core.sel = Selection {
                anchor: Pos::new(id, i),
                head: Pos::new(id, i + words.len()),
            };
            cx.notify();
        });
    });
}

/// What each annotation of the open note quotes, in a fixed order.
fn quotes_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    ws.read_with(cx, |w, _| {
        let path = w.reader.path.clone().expect("a note is open");
        let mut q: Vec<_> = w
            .reader
            .bridge
            .as_ref()
            .expect("bridge")
            .annotations(&path)
            .into_iter()
            .map(|a| (a.id.to_string(), a.anchor.exact))
            .collect();
        q.sort();
        q
    })
}

/// (highlights drawn, cards in the margin, detached) of the open note.
fn shape_of(w: &Workspace) -> (usize, usize, usize) {
    (
        w.reader.highlights.len(),
        w.reader.cards.len(),
        w.reader.detached.len(),
    )
}

/// UTF-16LE with its BOM: `FF FE` is invalid UTF-8, so the library refuses the file.
fn utf16(text: &str) -> Vec<u8> {
    let mut out = vec![0xff, 0xfe];
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

/// [`open_files_with`] over bytes: a non-UTF-8 note is not a `String`.
fn open_bytes_with<'a>(
    cx: &'a mut TestAppContext,
    files: &[(&str, &[u8])],
    open_first: bool,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    crate::test_state::fresh(cx);
    let dir =
        std::env::temp_dir().join(format!("delu-voice-test-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).expect("temp library");
    track_test_dir(&dir);
    for (name, bytes) in files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("folder");
        }
        std::fs::write(path, bytes).expect("note");
    }
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>().add_folder(&dir).expect("added");
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    if open_first {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                let id = w
                    .entries
                    .iter()
                    .next()
                    .map(|e| e.id.clone())
                    .expect("the note is listed");
                w.open(&id, window, cx);
            })
        });
        cx.run_until_parked();
    }
    (ws, cx)
}

// ---- the consent sheet, the hold and its banner (privacy UX B8)

/// A note open, a remote provider picked, and a key in a throwaway store: the hold is real.
#[cfg(not(target_family = "wasm"))]
fn ready_remote_as(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    provider: crate::delu_settings::Provider,
) {
    cx.update(|_, app| {
        crate::delu_settings::use_test_secrets(app);
        crate::delu_settings::save_test_key(app, provider, "sk-test-000000000000");
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = provider;
                p.reader.model.clear();
                p.reader.consent_once = false;
                p.reader.confirmed.clear();
            },
            cx,
        );
    });
}

/// A person reads the permission sheet before they press it: it takes no press until it has
/// stood still a moment (`consent_press`).
fn read_the_sheet() {
    crate::clock::advance(std::time::Duration::from_secs(1));
}

fn ready_remote(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ready_remote_as(ws, cx, crate::delu_settings::Provider::Anthropic);
}

fn consent_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let id = ws.entity_id();
    cx.update(|_, app| crate::delu_consent::is_open(app, id))
}

fn consent_pending(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<crate::delu_consent::Action> {
    let id = ws.entity_id();
    cx.update(|_, app| crate::delu_consent::pending(app, id))
}

/// The heuristic stand-in behind the bridge, with the pacing the production mock model had:
/// for the many render tests that read a note through Check me without a provider. The app
/// itself has no stand-in any more (no provider means the refusing client), so tests install
/// this one explicitly; storing the current choice keeps `reader_sync_client` from replacing
/// it until the prefs choice actually changes.
#[cfg(not(target_family = "wasm"))]
fn mock_bridge(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    use std::sync::Arc;

    let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = Arc::new(delu_ai::MockLlm::new());
    let client = crate::delu_egress::Egress::with_fake_llm_http(
        shared,
        delu_ports::ReplayHttp::new(),
        false,
    );
    let hold = client.test_hold();
    let built = crate::delu_egress::Built {
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Anthropic,
            model: "mock".into(),
        },
        test_double: true,
        refusal: None,
        hold: hold.clone(),
    };
    ws.update(cx, |w, cx| {
        if let Some(bridge) = w.reader.bridge.as_mut() {
            bridge.set_client(&built);
        }
        w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
        w.reader.test_double = true;
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(hold);
        w.reader.consent_held = false;
    });
}

/// A counting `MockLlm` and `ReplayHttp` behind the bridge's Egress, so a run or a Jev call shows.
#[cfg(not(target_family = "wasm"))]
fn fake_bridge_http(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (std::sync::Arc<delu_ai::MockLlm>, delu_ports::ReplayHttp) {
    fake_bridge_http_with(ws, cx, std::sync::Arc::new(delu_ai::MockLlm::new()))
}

/// [`fake_bridge_http`] over a mock with answers of the test's own.
fn fake_bridge_http_with(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    mock: std::sync::Arc<delu_ai::MockLlm>,
) -> (std::sync::Arc<delu_ai::MockLlm>, delu_ports::ReplayHttp) {
    use std::sync::Arc;

    let http = delu_ports::ReplayHttp::new();
    let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
    let client = crate::delu_egress::Egress::with_fake_llm_http(shared, http.clone(), true);
    let hold = client.test_hold();
    let built = crate::delu_egress::Built {
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Anthropic,
            model: "claude-haiku-5-5".into(),
        },
        test_double: false,
        refusal: None,
        hold: hold.clone(),
    };
    ws.update(cx, |w, _| {
        let bridge = w.reader.bridge.as_mut().expect("the note has a bridge");
        bridge.set_client(&built);
        w.reader.test_double = false;
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(hold);
        assert!(w.reader.consent_held);
    });
    (mock, http)
}

// ---- QA 50: the consent sheet and the hold (Web QA 50, 5 Dec 2026)

/// A `MockLlm` run's first card id, once the margin has one: the real `check_me` path, so the
/// card has a stored annotation that Argue back can answer.
#[cfg(not(target_family = "wasm"))]
fn a_card(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..50 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.cards.is_empty()) {
            break;
        }
    }
    ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.id.clone())
            .expect("the mock reader's card")
    })
}

/// A finger's event to the window, as the recognizer dispatches it. GPUI reports a tap as a down
/// and an up on release, so the check's press and action are the touch layer's. The bool is the
/// event's `default_prevented`: true when the layer claimed a touch that began on a check.
fn finger(
    cx: &mut VisualTestContext,
    phase: gpui::TouchPhase,
    from: gpui::Point<gpui::Pixels>,
    at: gpui::Point<gpui::Pixels>,
) -> bool {
    use gpui::InputEvent as _;
    cx.update(|window, cx| {
        window
            .dispatch_event(
                gpui::TouchDragEvent {
                    phase,
                    start_position: from,
                    position: at,
                }
                .to_platform_input(),
                cx,
            )
            .default_prevented
    })
}

/// Turn the Perf HUD on for a test (developer mode and no stored corner).
#[cfg(feature = "perf-hud")]
fn show_hud(cx: &mut VisualTestContext, ws: &Entity<Workspace>, pos: Option<(f32, f32)>) {
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.developer_mode = true;
        p.perf_hud_pos = pos;
        crate::settings::set_prefs_for_test(p);
        crate::perf_hud::developer_mode_changed(true, cx);
        cx.notify();
    });
}

/// The HUD's natural size, in logical px.
#[cfg(feature = "perf-hud")]
const HUD: (f32, f32) = (344., 170.);

/// The block whose text holds `needle`: any text unit but the title, headings
/// included (the kind matrix needs them).
fn block_with_text(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    needle: &str,
) -> delu_doc::model::BlockId {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .find(|u| {
                u.text
                    && u.id != crate::editor::core::TITLE
                    && e.core
                        .text_of(u.id)
                        .is_some_and(|t| t.text.contains(needle))
            })
            .map(|u| u.id)
            .expect("a block with the run")
    })
}

/// The drop's text built from the stable paragraph and the run at `at`, with
/// the destination seams the move adds: a space where two non-spaces meet.
fn v4_expected_with_run(stable: &str, at: usize, run: &str) -> String {
    let at = at.min(stable.len());
    let before = stable[..at].chars().next_back();
    let after = stable[at..].chars().next();
    let first = run.chars().next();
    let last = run.chars().next_back();
    let mut out = String::with_capacity(stable.len() + run.len() + 2);
    out.push_str(&stable[..at]);
    if before.is_some_and(|c| !c.is_whitespace()) && first.is_some_and(|c| !c.is_whitespace()) {
        out.push(' ');
    }
    out.push_str(run);
    if last.is_some_and(|c| !c.is_whitespace()) && after.is_some_and(|c| !c.is_whitespace()) {
        out.push(' ');
    }
    out.push_str(&stable[at..]);
    out
}

/// The two sides of one whitespace character are the same visual slot; the
/// edged pointer may land on either.
fn v4_same_slot(stable: &str, a: usize, b: usize) -> bool {
    a == b
        || (a.min(b) + 1 == a.max(b)
            && stable
                .get(a.min(b)..a.max(b))
                .is_some_and(|s| s.chars().all(char::is_whitespace)))
}

/// How the pointer's slot should be read for this call: the normal aim, the
/// look-refresh rule (re-read only while the pointer is on the source row), or
/// the kept slot (a scroll does not re-read).
#[derive(Clone, Copy, PartialEq)]
enum V4SlotRule {
    Aim,
    Look,
}

fn v4_word_edge(text: &str, offset: usize) -> bool {
    offset <= text.len()
        && (offset == 0
            || offset == text.len()
            || text[..offset]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace)
            || text[offset..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace))
}

/// The nearest word edge to `at` on the pointer's row of `l`, from the
/// layout's own positions. The test's aim, not a copy of the editor's hit
/// test: the two sides of a space are the same place and are checked as a
/// pair by [`v4_slot_ok`].
fn v4_nearest_edge(
    l: &crate::editor::text::TextLayout,
    text: &str,
    at: gpui::Point<gpui::Pixels>,
) -> Option<usize> {
    let top = l.bounds.top();
    let bottom = l.bounds.bottom();
    let y = at.y.clamp(top, bottom - px(0.5));
    let row = l.row_at_y(y - top);
    let range = l.row_range(row)?;
    let mut edges = vec![range.start, range.end];
    let slice = text.get(range.clone())?;
    for (i, c) in slice.char_indices() {
        if c.is_whitespace() {
            edges.push(range.start + i);
            edges.push(range.start + i + c.len_utf8());
        }
    }
    edges.sort_unstable();
    edges.dedup();
    edges.retain(|o| v4_word_edge(text, *o));
    let x_of = |o: usize| {
        if o == range.end {
            l.position_at_row_end(o).x
        } else {
            l.position_for(o).x
        }
    };
    let d = |o: usize| f32::from((x_of(o) - at.x).abs());
    edges.into_iter().min_by(|a, b| d(*a).total_cmp(&d(*b)))
}

/// At rest the held preview must paint every word at full ink.
fn v4_assert_rest_ink(ws: &Entity<Workspace>, cx: &mut VisualTestContext, what: &str) {
    let ink = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_ink_debug()
    });
    if let Some(units) = ink {
        for (range, opacity) in units {
            assert!(
                (opacity - 1.).abs() < 1e-3,
                "{what}: the word at {range:?} rests at ink {opacity}"
            );
        }
    }
}

/// The slot rule: the aimed edge, or the other side of its one space; a move
/// the source refuses keeps the shown slot.
fn v4_slot_ok(
    l: &crate::editor::text::TextLayout,
    stable: &str,
    aimed: usize,
    old: usize,
    actual: usize,
    accepted: bool,
) -> bool {
    if !accepted {
        return actual == old;
    }
    // The two sides of one space, or the other edge within the app's one-pixel
    // hold (the pointer-move rule the look/scroll re-read uses), are the same
    // visual slot. Every other edge must be the aimed one.
    actual == aimed
        || v4_same_slot(stable, actual, aimed)
        || (l.position_for(actual).x - l.position_for(aimed).x).abs() <= px(1.)
}

/// The editor's `pointer_in_block`: the block's painted row decides.
fn v4_pointer_in_block(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    at: gpui::Point<gpui::Pixels>,
) -> bool {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let within = |b: gpui::Bounds<gpui::Pixels>| at.y >= b.top() && at.y <= b.bottom();
        if let Some(b) = e.block_bounds.borrow().get(&block) {
            return within(*b);
        }
        e.cache
            .borrow()
            .get(&block)
            .is_some_and(|l| within(l.bounds))
    })
}

/// One same-block move: hold `run` in the block that contains it, aim at the
/// word edge of `slot` in the paragraph without the run, then require every
/// painted glyph of the held frame to equal the dropped one within 0.5 px.
fn v4_accept_move(
    cx: &mut TestAppContext,
    title: &str,
    note: &str,
    run: &str,
    slot: &str,
    width: f32,
    level: crate::design::motion::Level,
    check_slot: bool,
    change: impl FnOnce(&Entity<Workspace>, &mut VisualTestContext, f32) -> (f32, V4SlotRule),
) {
    let held = Held::new().level(level);
    let (ws, cx) = open_files(cx, &[(title.to_owned(), note.to_owned())]);
    // The held frame glides: run the app's real motion (the test switch)
    // frozen past the longest glide, so the frame the test measures is the
    // settled preview. The glide's own tests step it frame by frame.
    let _held = held.reflow().frozen(std::time::Duration::from_millis(500));
    draw(cx, &ws, (width, 900.));
    let block = block_with_text(&ws, cx, run);
    let text = body_text(&ws, cx, block);
    let original = text.clone();
    let at = text.find(run).expect("the run");
    let run_len = run.len();
    select_text(&ws, cx, block, at, at + run_len);
    draw(cx, &ws, (width, 900.));
    let press = caret_point(&ws, cx, block, at + run_len.min(2)) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 900.));
    assert!(text_drag_active(&ws, cx), "the run is held in {run:?}");
    let old_stable = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_stable_slot_debug()
        })
        .expect("the lifted preview's slot");
    let stable = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, stable, _, _)| stable)
        .expect("the same-block preview");
    let stable_at = stable.text.find(slot).unwrap_or_else(|| {
        panic!("{slot:?} in the without-run text {:?}", stable.text);
    });
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_at) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    // The slot after the aim is the one a look change starts from.
    let pre_change_stable = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_stable_slot_debug()
        })
        .expect("the aimed preview's slot");
    let (width, rule) = change(&ws, cx, width);
    draw(cx, &ws, (width, 900.));
    let in_block = v4_pointer_in_block(&ws, cx, block, aim);
    let base_old = match rule {
        V4SlotRule::Aim => old_stable,
        V4SlotRule::Look => pre_change_stable,
    };
    let aimed = match rule {
        V4SlotRule::Aim => Some(stable_at),
        V4SlotRule::Look if in_block => ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            v4_nearest_edge(l, &stable.text, aim)
        }),
        V4SlotRule::Look => None,
    };
    let aimed_doc = aimed.map(|edge| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_real_debug(edge)
        })
        .unwrap_or(edge)
    });
    let accepted = aimed_doc.is_some_and(|edge| {
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            e.core.can_move_range(
                (
                    delu_doc::editor::core::Pos::new(block, at),
                    delu_doc::editor::core::Pos::new(block, at + run_len),
                ),
                delu_doc::editor::core::Pos::new(block, edge),
            )
        })
    });
    let (preview_stable, slot_pos, preview_texts) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_preview_stable_slot_debug(),
            e.text_drag_preview_debug().map(|(_, o, _)| o),
            e.text_drag_preview_texts_debug()
                .map(|(_, _, text, carried)| (text, carried)),
        )
    });
    let (preview_text, _carried) = preview_texts.expect("the same-block preview");
    let actual = preview_stable.expect("the same-block preview");
    let slot_pos = slot_pos.expect("the same-block preview");
    let preview_plain = preview_text.plain_text();
    if check_slot {
        let aimed_edge = aimed.unwrap_or(base_old);
        let slot_ok = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            v4_slot_ok(l, &stable.text, aimed_edge, base_old, actual, accepted)
        });
        assert!(
            slot_ok,
            "the slot is the aimed edge {aimed_edge} (actual {actual}, old {base_old}, accepted {accepted}, in_block {in_block})"
        );
        let actual_doc = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_real_debug(actual)
            })
            .unwrap_or(actual);
        assert_eq!(slot_pos, actual_doc, "the drop byte is the selected edge");
        let expected_plain = v4_expected_with_run(&stable.text, actual, run);
        assert_eq!(
            preview_plain, expected_plain,
            "the held text is the stable text plus the run at the selected edge"
        );
    }
    let _ = crate::editor::text::take_tint_probe();
    let held = painted_glyphs_at(&ws, cx, block, (width, 900.));
    let tint = crate::editor::text::take_tint_probe();
    // A look's settle may re-read the slot while this frame is drawn; the
    // drop and the tint probe are the frame that was just painted, so read
    // the preview again here rather than trusting the earlier snapshot.
    let (preview_text, carried, slot_pos) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let p = e.text_drag_preview_debug();
        let t = e
            .text_drag_preview_texts_debug()
            .map(|(_, _, text, carried)| (text, carried));
        match t {
            Some((text, carried)) => (Some(text), Some(carried), p.map(|(_, o, _)| o)),
            None => (None, None, None),
        }
    });
    let preview_text = preview_text.expect("the same-block preview");
    let carried = carried.expect("the same-block preview");
    let slot_pos = slot_pos.expect("the same-block preview");
    let preview_plain = preview_text.plain_text();
    let doc_text = body_text(&ws, cx, block);
    let slot_pos = slot_pos.min(doc_text.len());
    let at_edge = slot_pos == 0
        || slot_pos == doc_text.len()
        || doc_text[..slot_pos]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace)
        || doc_text[slot_pos..]
            .chars()
            .next()
            .is_some_and(char::is_whitespace);
    assert!(
        at_edge,
        "the slot is a word edge in the document text: {slot_pos:?}"
    );
    assert!(!held.is_empty(), "the held frame paints the block");
    v4_assert_rest_ink(&ws, cx, &format!("{title} at {width}"));
    // The big heading's glyph boxes are taller than its line spacing, so the
    // paragraph's no-overlap check is its own; every kind still compares glyphs.
    let plain = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.core.text_of(block).is_some()
            && matches!(e.core.kind_of(block), Some(crate::model::BlockKind::Text))
    });
    if plain {
        assert_disjoint(
            &held.iter().map(|(_, b)| *b).collect::<Vec<_>>(),
            "held painted glyphs",
        );
    }
    let mut segs: Vec<_> = tint
        .iter()
        .filter(|(id, range, _)| {
            *id == block.0 && carried.start <= range.start && range.end <= carried.end
        })
        .map(|(_, range, _)| range.clone())
        .collect();
    segs.sort_by_key(|r| r.start);
    assert!(
        segs.first().is_some_and(|r| r.start == carried.start)
            && segs.last().is_some_and(|r| r.end == carried.end),
        "the carried range is tinted end to end: {tint:?} vs {carried:?}"
    );
    assert!(
        segs.windows(2).all(|w| w[0].end >= w[1].start),
        "the carried tint has no hole: {segs:?}"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        preview_plain,
        "the dropped text is the held paragraph, byte for byte"
    );
    let dropped = painted_glyphs_at(&ws, cx, block, (width, 900.));
    assert_eq!(held.len(), dropped.len(), "every held glyph is dropped");
    let by_index: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        dropped.into_iter().collect();
    for (index, held) in &held {
        let after = by_index.get(index).expect("the glyph after the drop");
        assert!(
            (held.origin.x - after.origin.x).abs() <= px(0.5)
                && (held.origin.y - after.origin.y).abs() <= px(0.5),
            "glyph {index} moved: {held:?} -> {after:?}"
        );
    }
    // The note is a file in the test library: leave it as it was so the next
    // case in a sweep still finds its run.
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| {
                assert!(e.core.undo(), "the drop is one undo step");
            });
        }
    });
    draw(cx, &ws, (width, 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        original,
        "the undo restores the note"
    );
}

/// Lift `run` in `source_prefix` and hold it over `slot_word` in `target_prefix`.
/// The caller owns motion settings and inspects the held frame before release.
fn v4_hold_cross<'a>(
    cx: &'a mut TestAppContext,
    title: &str,
    note: &str,
    source_prefix: &str,
    run: &str,
    target_prefix: &str,
    slot_word: &str,
    width: f32,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    delu_doc::model::BlockId,
    delu_doc::model::BlockId,
    gpui::Point<gpui::Pixels>,
) {
    let (ws, cx) = open_files(cx, &[(title.to_owned(), note.to_owned())]);
    draw(cx, &ws, (width, 900.));
    let source = block_starting_with(&ws, cx, source_prefix);
    let target = block_starting_with(&ws, cx, target_prefix);
    let text = body_text(&ws, cx, source);
    let at = text.find(run).expect("the run");
    select_text(&ws, cx, source, at, at + run.len());
    draw(cx, &ws, (width, 900.));
    let press = caret_point(&ws, cx, source, at + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 900.));
    let offset = body_text(&ws, cx, target)
        .find(slot_word)
        .expect("the slot");
    let aim = caret_point(&ws, cx, target, offset) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    (ws, cx, source, target, aim)
}

/// One cross-paragraph move: the held frame is the source closed up plus the
/// target with the run in place. Every painted glyph, the tint and the mark
/// must match the dropped frame; one undo restores text and mark.
fn v4_cross_accept_move(
    cx: &mut TestAppContext,
    title: &str,
    note: &str,
    source_prefix: &str,
    run: &str,
    target_prefix: &str,
    slot_word: &str,
    width: f32,
) {
    use crate::delu_reader::marks::Mark;
    use crate::design::motion;
    use delu_annot::Kind;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let (ws, cx) = open_files(cx, &[(title.to_owned(), note.to_owned())]);
    draw(cx, &ws, (width, 900.));
    let block = block_starting_with(&ws, cx, source_prefix);
    let target = block_starting_with(&ws, cx, target_prefix);
    let original = body_text(&ws, cx, block);
    let text = original.clone();
    let at = text.find(run).expect("the run");
    let mark_at = at..at + run.len();
    select_text(&ws, cx, block, at, at + run.len());
    ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, cx| {
            e.margin.by_block.insert(
                block.0,
                vec![Mark {
                    ann: "carried".into(),
                    range: mark_at.clone(),
                    kind: Kind::Comment,
                    quote: text[mark_at.clone()].to_string(),
                    at: 0,
                    uncertain: false,
                }],
            );
            e.set_find_hits_for_test(block, vec![mark_at.clone()]);
            cx.notify();
        });
    });
    draw(cx, &ws, (width, 900.));
    let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 900.));
    let aim_offset = body_text(&ws, cx, target)
        .find(slot_word)
        .expect("the slot word");
    let aim = caret_point(&ws, cx, target, aim_offset) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    let state = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_cross_debug(),
            e.text_drag_preview_debug(),
            e.text_drag_target_debug(),
        )
    });
    let (frames, slot, floating) = state.0.clone().unwrap_or_else(|| {
        panic!(
            "the cross-block held preview in {title}: state {state:?}, press {press:?}, aim {aim:?}"
        )
    });
    assert_eq!(floating, run, "the floating copy is a replica of the run");
    assert_eq!(
        slot.map(|s| s.block),
        Some(target),
        "the slot is the target"
    );
    let slot_offset = slot.expect("a valid slot").offset;
    assert_eq!(
        slot_offset, aim_offset,
        "the drop uses the same stable word edge the pointer chose"
    );
    let source_text = frames
        .iter()
        .find(|(id, _, _)| *id == block)
        .map(|(_, t, _)| t.clone())
        .expect("the source frame");
    let target_text = frames
        .iter()
        .find(|(id, _, _)| *id == target)
        .map(|(_, t, _)| t.clone())
        .expect("the target frame");
    let carried_at = target_text.find(run).expect("the run in the target frame");
    let expected_source = original
        .replacen(run, "", 1)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        source_text, expected_source,
        "the held source is closed up with one seam space"
    );
    assert!(
        target_text.get(slot_offset..slot_offset + run.len()) == Some(run)
            || (carried_at..carried_at + run.len()).contains(&slot_offset),
        "the run sits at the held slot: {slot_offset} in {target_text:?}"
    );
    let mapped = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_cross_map(mark_at.clone())
        })
        .expect("the mark follows the run");
    assert_eq!(
        mapped,
        carried_at..carried_at + run.len(),
        "the mark is on the carried run"
    );
    crate::editor::text::deco_probe::start();
    let _ = crate::editor::text::take_tint_probe();
    let held_source = painted_glyphs_at(&ws, cx, block, (width, 900.));
    let held_target = painted_glyphs_at(&ws, cx, target, (width, 900.));
    let tint = crate::editor::text::take_tint_probe();
    let deco = crate::editor::text::deco_probe::take();
    assert!(
        deco.iter()
            .any(|(id, k, r, _, _)| *id == target.0 && *k == "find" && *r == mapped),
        "find hit paints on the carried run's line: {deco:?}"
    );
    assert!(
        tint.iter()
            .any(|(id, r, _)| *id == target.0 && *r == mapped),
        "the carried run is tinted at its held place: {tint:?}"
    );
    assert!(
        !tint.iter().any(|(id, _, _)| *id == block.0),
        "no detached tint is left on the source"
    );
    assert!(
        !held_source.is_empty() && !held_target.is_empty(),
        "both frames paint"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        source_text,
        "the source drops as held"
    );
    assert_eq!(
        body_text(&ws, cx, target),
        target_text,
        "the target drops as held"
    );
    let dropped_source = painted_glyphs_at(&ws, cx, block, (width, 900.));
    let dropped_target = painted_glyphs_at(&ws, cx, target, (width, 900.));
    for (what, held, dropped) in [
        ("source", held_source, dropped_source),
        ("target", held_target, dropped_target),
    ] {
        assert_eq!(
            held.len(),
            dropped.len(),
            "{what}: every held glyph is dropped"
        );
        let by_index: std::collections::HashMap<_, _> = dropped.into_iter().collect();
        for (index, b) in &held {
            let after = by_index.get(index).expect("the dropped glyph");
            assert!(
                (b.origin.x - after.origin.x).abs() <= px(0.5)
                    && (b.origin.y - after.origin.y).abs() <= px(0.5),
                "{what} glyph {index} moved: {b:?} -> {after:?}"
            );
        }
    }
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| {
                assert!(e.core.undo(), "one undo restores the move");
            });
        }
    });
    draw(cx, &ws, (width, 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        original,
        "undo restores the text"
    );
    let _ = crate::editor::text::take_tint_probe();
    draw(cx, &ws, (width, 900.));
    let tint = crate::editor::text::take_tint_probe();
    assert!(
        tint.is_empty(),
        "after undo no carried tint is left detached: {tint:?}"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

fn assert_clear_of_callout_with(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    p3: delu_doc::model::BlockId,
    callout: delu_doc::model::BlockId,
    child: delu_doc::model::BlockId,
    at: (f32, f32),
    what: &str,
    between: impl FnOnce(),
    column_x: f32,
) {
    let column = cx
        .debug_bounds("page-text")
        .expect("the text column was painted");
    assert!(
        (f32::from(column.origin.x) - column_x).abs() <= 1.,
        "{what}: the column moved to {:?}",
        column.origin.x
    );
    let shift = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_reflow_shift_debug(callout)
    });
    let laid = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .block_bounds
            .borrow()
            .get(&callout)
            .copied()
            .expect("the Callout row was laid out")
    });
    let card_top = laid.top() + gpui::px(shift);
    between();
    let child_top = painted_glyphs_at(ws, cx, child, at)
        .into_iter()
        .map(|(_, r)| r.top())
        .min()
        .expect("the Callout line painted");
    assert!(
        child_top >= card_top + gpui::px(4.),
        "{what}: the card's line stayed at {child_top:?} with the card at {card_top:?}"
    );
    let bottom = painted_glyphs_at(ws, cx, p3, at)
        .into_iter()
        .map(|(_, r)| r.bottom())
        .max()
        .expect("P3 painted glyphs");
    assert!(
        bottom <= card_top + gpui::px(4.),
        "{what}: P3's last row paints at {bottom:?}, inside the card at {card_top:?}"
    );
}

/// Delu's underlines and author highlights, and find hits, are mapped through
/// the move and painted where the drop will put them; a mark the run splits is
/// gone, as it is after the drop.
const V4_P1: &str = "When an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine. Somebody in the class could do horses. Everybody else concluded that drawing was a thing you either had or did not have, and went off to be good at something else.";

const V4_P2: &str = "Nobody is born seeing better than anybody else. Seeing, in the sense that matters for drawing, is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. [[Edwards — Drawing on the Right Side of the Brain|Edwards]] built a whole course on this and the before-and-after portraits in her book are the best argument I know.";

/// The one acceptance that matters: hold a run in the Talent paragraph, aim
/// at a word edge of the paragraph WITHOUT the run, then require every painted
/// glyph of the held paragraph to equal the dropped one within 0.5 px, with
/// the carried range tinted and no overlaps while held.
fn v4_held_frame_is_the_dropped_paragraph(
    cx: &mut TestAppContext,
    level: crate::design::motion::Level,
    width: f32,
) {
    crate::design::motion::set_test_level(Some(level));
    let (ws, cx) = open_with_text(cx, &format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n"));
    draw(cx, &ws, (width, 900.));
    let blocks = text_blocks(&ws, cx);
    let (p2, _) = blocks[1];
    let text = body_text(&ws, cx, p2);
    let run = text.find("Habits are").expect("the run");
    let matters = text.find("matters").expect("the slot");
    let press = caret_point(&ws, cx, p2, run + 2) + point(px(1.), px(6.));
    select_text(&ws, cx, p2, run, run + "Habits are".len());
    draw(cx, &ws, (width, 900.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    // Aim at "matters" in the WITHOUT-run layout: that is the slot rule.
    let (stable, _, _) = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, stable, text, carried)| (stable, text, carried))
        .expect("the same-block preview");
    let stable_matters = stable.text.find("matters").expect("the stable slot");
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&p2).expect("the stable layout");
        l.position_for(stable_matters) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    let slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_debug()
    });
    let (_, slot, _) = slot.expect("the same-block preview");
    assert_eq!(slot, matters, "the slot is the without-run word edge");
    let (_, _, preview_text, carried) = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .expect("the same-block preview");
    let preview_plain = preview_text.plain_text();
    let _ = crate::editor::text::take_tint_probe();
    let held = painted_glyphs_at(&ws, cx, p2, (width, 900.));
    let tint = crate::editor::text::take_tint_probe();
    assert!(!held.is_empty(), "the held paragraph paints glyphs");
    assert_disjoint(
        &held.iter().map(|(_, b)| *b).collect::<Vec<_>>(),
        "held painted glyphs",
    );
    assert!(
        tint.iter().any(|(_, range, _)| *range == carried),
        "the carried range is tinted: {tint:?} vs {carried:?}"
    );
    for (index, glyph) in &held {
        // The glyph probe's origin is the glyph's baseline point, not its ink
        // box: a point just inside its top-left lands in the row's tint.
        let at = point(glyph.left() + px(0.5), glyph.top() + px(0.5));
        let is_space = preview_text
            .text
            .get(*index..)
            .and_then(|s| s.chars().next())
            .is_some_and(char::is_whitespace);
        let tinted = tint
            .iter()
            .any(|(_, range, b)| range.contains(index) && b.contains(&at));
        assert_eq!(
            tinted || is_space,
            carried.contains(index) || is_space,
            "glyph {index} tinted={tinted:?} carried={carried:?} glyph={glyph:?} tint={tint:?}"
        );
    }
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    assert_eq!(
        body_text(&ws, cx, p2),
        preview_plain,
        "the dropped text is the held paragraph, byte for byte"
    );
    let dropped = painted_glyphs_at(&ws, cx, p2, (width, 900.));
    assert_eq!(held.len(), dropped.len(), "every held glyph is dropped");
    let by_index: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        dropped.into_iter().collect();
    for (index, held) in &held {
        let after = by_index.get(index).expect("the glyph after the drop");
        assert!(
            (held.origin.x - after.origin.x).abs() <= px(0.5)
                && (held.origin.y - after.origin.y).abs() <= px(0.5),
            "glyph {index} moved: {held:?} -> {after:?}"
        );
    }
    crate::design::motion::set_test_level(None);
}

/// The glyphs of one drawn frame (no `draw` loop): for a first frame after an event, where
/// `painted_glyphs_at`'s draw loop would already run the glide on. Retried only while the
/// frame paints nothing (a deferred layout landing a frame late); the first frame that
/// paints is the capture.
fn v4_glyphs_frame(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<(usize, gpui::Bounds<gpui::Pixels>)> {
    for _ in 0..100 {
        gpui::start_glyph_probe();
        frame(ws, cx);
        let mut last: std::collections::HashMap<usize, (usize, gpui::Bounds<gpui::Pixels>)> =
            std::collections::HashMap::new();
        for (tag, _, _, _, index, origin, advance, line_height, ..) in gpui::take_glyph_probe() {
            if tag != block.0 || index == usize::MAX {
                continue;
            }
            last.insert(
                index,
                (index, gpui::Bounds::new(origin, size(advance, line_height))),
            );
        }
        if !last.is_empty() {
            return last.into_values().collect();
        }
    }
    Vec::new()
}

fn v4_sorted_positions(glyphs: &[(usize, gpui::Bounds<gpui::Pixels>)]) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = glyphs
        .iter()
        .map(|(_, b)| (f32::from(b.origin.x), f32::from(b.origin.y)))
        .collect();
    out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn v4_glide_common_start<'a>(
    cx: &'a mut TestAppContext,
    note: &str,
    run: &str,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    delu_doc::model::BlockId,
    gpui::Point<gpui::Pixels>,
    Vec<(usize, gpui::Bounds<gpui::Pixels>)>,
) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    motion::set_test_level(Some(Level::Playful));
    let (ws, cx) = open_files(cx, &[("glide-common".to_owned(), note.to_owned())]);
    draw(cx, &ws, (1440., 900.));
    motion::set_reflow_for_test(true);
    motion::freeze(Some(Duration::ZERO));
    draw(cx, &ws, (1440., 900.));
    let block = block_with_text(&ws, cx, run);
    let text = body_text(&ws, cx, block);
    let at = text.find(run).expect("the run");
    let source_glyphs = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    select_text(&ws, cx, block, at, at + run.len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    (ws, cx, block, press, source_glyphs)
}

fn v4_glide_aim(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    slot: &str,
) -> gpui::Point<gpui::Pixels> {
    let stable_at = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let stable = e
            .text_drag_preview_texts_debug()
            .map(|(_, stable, _, _)| stable)
            .expect("the preview");
        stable.text.find(slot).expect("the aim word")
    });
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_at) + point(px(1.), px(6.))
    })
}

/// Hold `run` at `width` and `level`: open, settle the look, select, press
/// inside and lift. Shared by the ink and scroll tests.
fn v4_hold_run_at_named<'a>(
    cx: &'a mut TestAppContext,
    note: &str,
    name: &str,
    run: &str,
    width: f32,
    level: crate::design::motion::Level,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    delu_doc::model::BlockId,
) {
    use crate::design::motion;
    use std::time::Duration;
    motion::set_test_level(Some(level));
    let (ws, cx) = open_files(cx, &[(name.to_owned(), note.to_owned())]);
    draw(cx, &ws, (width, 900.));
    motion::set_reflow_for_test(true);
    motion::freeze(Some(Duration::ZERO));
    draw(cx, &ws, (width, 900.));
    let block = block_with_text(&ws, cx, run);
    let text = body_text(&ws, cx, block);
    let at = text.find(run).expect("the run");
    select_text(&ws, cx, block, at, at + run.len());
    draw(cx, &ws, (width, 900.));
    let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    (ws, cx, block)
}

fn v4_hold_run_at<'a>(
    cx: &'a mut TestAppContext,
    note: &str,
    run: &str,
    width: f32,
    level: crate::design::motion::Level,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    delu_doc::model::BlockId,
) {
    v4_hold_run_at_named(cx, note, &format!("hold-{width}"), run, width, level)
}

/// The first word edge on each of `rows` of the stable paragraph, as aims.
fn v4_row_aims(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    rows: &[usize],
) -> Vec<gpui::Point<gpui::Pixels>> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let stable = e
            .text_drag_preview_texts_debug()
            .map(|(_, stable, _, _)| stable)
            .expect("the preview");
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        rows.iter()
            .filter_map(|row| {
                let range = l.row_range(*row)?;
                let text = stable.text.as_str();
                let mut edges = vec![range.start, range.end];
                for (i, c) in text.get(range.clone())?.char_indices() {
                    if c.is_whitespace() {
                        edges.push(range.start + i);
                        edges.push(range.start + i + c.len_utf8());
                    }
                }
                edges.sort_unstable();
                edges.dedup();
                edges.retain(|o| v4_word_edge(text, *o));
                let edge = edges.into_iter().find(|o| {
                    text.get(*o..)
                        .and_then(|s| s.chars().next())
                        .is_some_and(|c| !c.is_whitespace())
                })?;
                Some(l.position_for(edge) + point(px(1.), px(6.)))
            })
            .collect()
    })
}

/// The ink the carried run's first word is painted with this frame.
fn v4_carried_ink(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<f32> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let carried = e
            .text_drag_preview_texts_debug()
            .map(|(_, _, _, carried)| carried)?;
        let units = e.text_drag_preview_ink_debug()?;
        units
            .iter()
            .find(|(range, _)| range.start <= carried.start && carried.start < range.end)
            .map(|(_, opacity)| *opacity)
    })
}

fn glyph_rects(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<gpui::Bounds<gpui::Pixels>> {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_glyphs_debug(block)
    })
}

fn scroll_top(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> gpui::Pixels {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_scroll_debug()
    })
}

fn overlap(a: &gpui::Bounds<gpui::Pixels>, b: &gpui::Bounds<gpui::Pixels>) -> bool {
    let w = (a.right().min(b.right()) - a.left().max(b.left())).max(gpui::px(0.));
    let h = (a.bottom().min(b.bottom()) - a.top().max(b.top())).max(gpui::px(0.));
    w > gpui::px(0.5) && h > gpui::px(0.5)
}

fn assert_disjoint(rects: &[gpui::Bounds<gpui::Pixels>], what: &str) {
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            assert!(!overlap(a, b), "{what}: {a:?} overlaps {b:?}");
        }
    }
}

fn painted_glyphs_at(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    size: (f32, f32),
) -> Vec<(usize, gpui::Bounds<gpui::Pixels>)> {
    gpui::start_glyph_probe();
    draw(cx, ws, size);
    let mut last: std::collections::HashMap<usize, (usize, gpui::Bounds<gpui::Pixels>)> =
        std::collections::HashMap::new();
    for (tag, _, _, _, index, origin, advance, line_height, ..) in gpui::take_glyph_probe() {
        if tag != block.0 || index == usize::MAX {
            continue;
        }
        last.insert(
            index,
            (
                index,
                gpui::Bounds::new(origin, gpui::size(advance, line_height)),
            ),
        );
    }
    last.into_values().collect()
}

fn painted_glyphs(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<(usize, gpui::Bounds<gpui::Pixels>)> {
    painted_glyphs_at(ws, cx, block, (1200., 800.))
}

/// The painted rows of a block, in window coordinates: byte range and top.
fn painted_rows(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<(usize, usize, gpui::Pixels)> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.cache
            .borrow()
            .get(&block)
            .map(|l| {
                // The rows this frame painted: the built map includes the page's overdraw,
                // which shows nothing and is not a row the tests may point at.
                l.window_range()
                    .filter_map(|ri| l.rows.get(ri.checked_sub(l.first_row)?))
                    .map(|r| (r.range.start, r.range.end, l.bounds.top() + r.y + r.base_dy))
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn text_drag_deadline_snaps(
    cx: &mut TestAppContext,
    level: crate::design::motion::Level,
    width: f32,
) {
    crate::design::motion::set_test_level(Some(level));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nfirst paragraph one two three four five six seven eight nine ten\n\nsecond paragraph eleven twelve thirteen fourteen fifteen sixteen\n\nthird paragraph seventeen eighteen nineteen twenty\n",
    );
    draw(cx, &ws, (width, 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    select_text(&ws, cx, a, 4, 13);
    draw(cx, &ws, (width, 800.));
    let press = caret_point(&ws, cx, a, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, b, 8);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 800.));
    // The executor clock is the test clock: advance past the 470 ms
    // deadline and drain the timer task. Retry only the clock drain, never a
    // real sleep, so a busy machine cannot change the outcome.
    let mut settled_without_a_frame = (true, true);
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(520));
        cx.run_until_parked();
        settled_without_a_frame = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            (e.text_drag_moving_debug(), e.text_drag_closing_debug())
        });
        if settled_without_a_frame == (false, false) {
            break;
        }
    }
    assert_eq!(
        settled_without_a_frame,
        (false, false),
        "the deadline timer snapped without a frame at {level:?}"
    );
    let source = painted_glyphs(&ws, cx, a);
    let target = painted_glyphs(&ws, cx, b);
    assert!(!source.is_empty() && !target.is_empty());
    let heavy = |a: &gpui::Bounds<gpui::Pixels>, b: &gpui::Bounds<gpui::Pixels>| {
        let w = (a.right().min(b.right()) - a.left().max(b.left())).max(px(0.));
        let same_row = (a.top() - b.top()).abs() < px(1.);
        same_row && w > px(6.)
    };
    for (i, (_, a)) in source.iter().enumerate() {
        for (_, b) in &source[i + 1..] {
            assert!(
                !heavy(a, b),
                "source overlap after the deadline: {a:?} {b:?}"
            );
        }
    }
    for (i, (_, a)) in target.iter().enumerate() {
        for (_, b) in &target[i + 1..] {
            assert!(
                !heavy(a, b),
                "target overlap after the deadline: {a:?} {b:?}"
            );
        }
    }
    let moving = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.text_drag_moving_debug(), e.text_drag_closing_debug())
    });
    assert_eq!(moving, (false, false), "the deadline snapped at {level:?}");
}

const QA71_TALENT: &str = "When an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine. Somebody in the class could do horses. Everybody else concluded that drawing was a thing you either had or did not have, and went off to be good at something else.\n\nNobody is born seeing better than anybody else. Seeing, in the sense that matters for drawing, is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. [[Edwards — Drawing on the Right Side of the Brain|Edwards]] built a whole course on this and the before-and-after portraits in her book are the best argument I know.\n\nI am my own small experiment. On 1 September I could not draw a mug. Twelve weeks on I can draw a mug, a hand on a bad day, and most of a bicycle. Nothing about my eyes changed. I just looked for longer. The record is in [[Learning to draw at thirty-four]].\n\nCan anyone really learn to draw, or only the people who already see?\n\nI think anyone. But I notice I am arguing against [[Some people just see better|my own note about Ines]], and I have not worked out which of us is right.\n";

/// A shorter version of QA 73's note: the native test text system wraps wider
/// than the web build, so these rows put P3/P4/P5 at QA's y 531/640/687.
const QA73_TALENT: &str = "When an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine.\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. Edwards built a course on this and the before-and-after portraits in her book are the best argument I know.\n\nI could not draw a mug. Twelve weeks on I can draw a mug and most of a bicycle. I just looked for longer. The record is here.\n\nCan anyone really learn to draw?\n\nI think anyone, but I notice I am arguing with myself and have not worked out which of us is right.\n";

fn text_block(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (delu_doc::model::BlockId, usize) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let u = e
            .core
            .units()
            .into_iter()
            .find(|u| {
                u.text
                    && u.id != crate::editor::core::TITLE
                    && !matches!(
                        e.core.kind_of(u.id),
                        Some(crate::model::BlockKind::Heading { .. })
                    )
            })
            .expect("a body paragraph");
        (u.id, e.core.text_of(u.id).map_or(0, |t| t.len()))
    })
}

fn caret_point(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    offset: usize,
) -> gpui::Point<gpui::Pixels> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the paragraph was laid out");
        l.position_for(offset)
    })
}

fn select_text(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    a: usize,
    b: usize,
) {
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| {
                e.core.sel = crate::editor::core::Selection {
                    anchor: crate::editor::core::Pos::new(block, a),
                    head: crate::editor::core::Pos::new(block, b),
                };
                cx.notify();
            });
        }
    });
}

fn text_blocks(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<(delu_doc::model::BlockId, usize)> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .filter(|u| {
                u.text
                    && u.id != crate::editor::core::TITLE
                    && !matches!(
                        e.core.kind_of(u.id),
                        Some(crate::model::BlockKind::Heading { .. })
                    )
            })
            .map(|u| (u.id, e.core.text_of(u.id).map_or(0, |t| t.len())))
            .collect()
    })
}

fn select_across(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    a: (delu_doc::model::BlockId, usize),
    b: (delu_doc::model::BlockId, usize),
) {
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| {
                e.core.sel = crate::editor::core::Selection {
                    anchor: crate::editor::core::Pos::new(a.0, a.1),
                    head: crate::editor::core::Pos::new(b.0, b.1),
                };
                cx.notify();
            });
        }
    });
}

/// One physical key press through the window, as a platform delivers it:
/// key down carrying its text, a frame (platforms draw after input), the
/// text tail to the input handler that frame registered (the editor, a
/// field beside it, or a popup field inside it, whichever holds the keys
/// then), a held repeat, and key up.
fn full_key_press(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    size: (f32, f32),
    keystroke: gpui::Keystroke,
) {
    held_key_press(ws, cx, size, keystroke, 1, true);
}

/// A physical press held down: the fresh key down and its text tail (as
/// `full_key_press`), then `repeats` held repeats, then the key up —
/// unless `release` is false, which loses the key-up the way a window
/// switch does.
fn held_key_press(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    size: (f32, f32),
    keystroke: gpui::Keystroke,
    repeats: usize,
    release: bool,
) {
    use gpui::EntityInputHandler as _;
    let down = |held: bool| {
        gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: held,
            prefer_character_input: false,
        })
    };
    cx.update(|window, cx| {
        window.dispatch_event(down(false), cx);
    });
    cx.run_until_parked();
    draw(cx, ws, size);
    if let Some(text) = keystroke.key_char.clone().filter(|t| !t.is_empty()) {
        ws.update_in(cx, |w, window, cx| {
            let editor_focused = w
                .editor
                .as_ref()
                .is_some_and(|ed| ed.read(cx).focus.is_focused(window));
            let field = if editor_focused {
                None
            } else if w.reader.note_field.read(cx).is_focused(window) {
                Some(w.reader.note_field.clone())
            } else if w.reader.reply_field.read(cx).is_focused(window) {
                Some(w.reader.reply_field.clone())
            } else if w.search.read(cx).is_focused(window) {
                Some(w.search.clone())
            } else if w
                .rename
                .as_ref()
                .is_some_and(|r| r.field.read(cx).is_focused(window))
            {
                w.rename.as_ref().map(|r| r.field.clone())
            } else {
                w.editor.as_ref().and_then(|ed| {
                    let e = ed.read(cx);
                    [
                        &e.link_field,
                        &e.link_text_field,
                        &e.find_field,
                        &e.replace_field,
                    ]
                    .into_iter()
                    .find(|f| f.read(cx).is_focused(window))
                    .cloned()
                })
            };
            if let Some(ed) = &w.editor
                && editor_focused
            {
                let ed = ed.clone();
                ed.update(cx, |e, cx| e.replace_text_in_range(None, &text, window, cx));
            } else if let Some(f) = field {
                f.update(cx, |f, cx| f.replace_text_in_range(None, &text, window, cx));
            }
        });
        cx.run_until_parked();
        draw(cx, ws, size);
    }
    for _ in 0..repeats {
        cx.update(|window, cx| {
            window.dispatch_event(down(true), cx);
        });
        cx.run_until_parked();
        draw(cx, ws, size);
    }
    if release {
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui::PlatformInput::KeyUp(gpui::KeyUpEvent {
                    keystroke: keystroke.clone(),
                }),
                cx,
            );
        });
        cx.run_until_parked();
        draw(cx, ws, size);
    }
}

/// A full Return press (see `full_key_press`).
fn full_return_press(ws: &Entity<Workspace>, cx: &mut VisualTestContext, size: (f32, f32)) {
    full_key_press(
        ws,
        cx,
        size,
        gpui::Keystroke {
            modifiers: gpui::Modifiers::default(),
            key: "enter".into(),
            key_char: Some("\n".into()),
        },
    );
}

/// The open note's text, edit generation and file bytes: the witnesses that
/// a key press left the note byte for byte alone (the generation only moves
/// on a change, so an unchanged one also means no new undo step).
fn note_snapshot(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (String, u64, Vec<u8>) {
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        let path = w
            .store
            .file_path(w.current.as_ref().expect("a note is open"))
            .expect("the note file");
        (
            ed.core.doc.plain_text(),
            ed.core.generation,
            std::fs::read(path).expect("the note file reads"),
        )
    })
}

/// A note's bytes without the id block the first comment puts at its top (the note needs an
/// id when its first comment is sent, and not before): what is left is the writer's own file.
fn without_id_block(bytes: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(bytes);
    if let Some((front, body)) = text
        .strip_prefix("---\n")
        .and_then(|r| r.split_once("\n---\n"))
        && front.lines().all(|l| l.starts_with("delu-id:"))
    {
        return body.as_bytes().to_vec();
    }
    bytes.to_vec()
}

fn body_text(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> String {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .text_of(block)
            .map_or_else(String::new, |t| t.text.clone())
    })
}

fn text_drag_active(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note is open")
            .read(cx)
            .text_drag_active()
    })
}

fn text_drag_escape_settles(cx: &mut TestAppContext, level: crate::design::motion::Level) {
    crate::design::motion::set_test_level(Some(level));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("escape");
    for _ in 0..80 {
        draw(cx, &ws, (1200., 800.));
        let phase = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_phase_debug()
        });
        if phase.0.is_none() {
            assert_eq!(body_text(&ws, cx, block), "one two three four five");
            return;
        }
        crate::clock::advance(std::time::Duration::from_millis(4));
    }
    panic!("Escape did not settle at {level:?}");
}

/// A raw press-and-hold at `offset` in a phone note: the word it selects and whether it carried.
fn phone_long_press_word(cx: &mut TestAppContext, note: &str, offset: usize) -> (String, bool) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, offset) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(6),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    let got = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.selected_text(), e.text_drag_active())
    });
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(6),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    got
}

/// A raw press-and-hold at the right edge of a note's title (the file has no body block, so the
/// file name is the title). The hit lands on the word's last byte.
fn phone_long_press_title_word(cx: &mut TestAppContext) -> String {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "alpha beta gamma delta");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, crate::editor::core::TITLE, 8) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(10),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    selected
}

/// A wheel or trackpad step over the phone's chrome: GPUI's delta for a wheel down is negative
/// (the web negates the DOM's), so `dy` here is a step *down* the list.
fn wheel_at(cx: &mut VisualTestContext, (x, y): (f32, f32), dy: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(x), px(y)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(dy))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
}

// ===== Animated re-wrap (reflow_anim) =====
//
// When the text column's width or place changes, the new wrap is laid out at once and every word
// is painted where it was, then glides to its new place; the rows after a paragraph whose height
// changed move by that change, and the margin cards read the same offsets. These walk the frames
// on the animation's own paint table and the page's reflow state: the painted table is the text
// drag's, and what these check is that a real width change (the sidebar landing, a window step, a
// drag of the window's edge) registers the words, steps the legs with the move, lands exactly and
// asks for no frame at rest.

const REFLOW_NOTE: &str = "# Talent is a rumour\n\nWhen an adult says another adult is really good at something, we might think that's just talk. But that person is really reacting to something they saw in the other person's face: a rumour they heard about themselves, or a version of themselves they'd like to believe in.\n\nNobody is born seeing better than anybody else.\n";

/// One frame of the page: the editor and the shell re-render, nothing else changes (the motion
/// clock is whatever the test set).
fn frame(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    frame_at_once(ws, cx);
    crate::clock::advance(FRAME);
}

/// [`frame`] with no refresh after it, for a test that sets the time of each frame itself.
fn frame_at_once(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            if let Some(editor) = w.editor.clone() {
                editor.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        });
        window.draw(cx).clear(cx);
    });
}

/// (active, rows gliding, the width change this frame, the column's x offset).
fn reflow_state(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (bool, usize, Option<(f32, f32)>, f32) {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| {
                let (active, blocks, change, column, _) = e.read(cx).reflow_debug();
                (active, blocks, change, f32::from(column))
            })
            .unwrap_or((false, 0, None, 0.))
    })
}

/// Benches: forget the re-wrap's stream timing, so each alternating-width draw registers
/// a settled step instead of snapping as one stream under the frozen clock.
fn cancel_reflow(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        if let Some(editor) = w.editor.clone() {
            editor.update(cx, |e, _| e.reflow_cancel_debug());
        }
    });
}

/// A note with the owner's re-wrapping paragraph, the sidebar open at 480 (460 at 1000), the
/// margin reserved as the reader cards reserve it: the text column is 552 wide beside the
/// sidebar and 620 alone at 1440, so the landing and a resize both re-wrap it.
fn open_reflow_note(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    // `open_with_text` resets the thread's switches; turn the re-wrap on for this walk.
    crate::design::motion::set_reflow_for_test(true);
    ws.update(cx, |w, _cx| {
        // 800 at 1440 (the widest the room allows) leaves a 640 pane, so the text column is 508
        // beside the sidebar and 620 alone: the owner's wrap changes. At 1000 the width clamps
        // to 460 and the pane to 540. No margin reserve: the reader glue owns that cell.
        w.sidebar_width = 800.;
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = true;
    });
    draw(cx, &ws, (width, 900.));
    draw(cx, &ws, (width, 900.));
    settle_open(&ws, cx);
    (ws, cx)
}

/// The note opens with a short entrance; the frame walk steps the motion clock itself, so let it
/// land and leave the clock just past it (the same age steps the sidebar and the re-wrap).
fn settle_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    for _ in 0..4 {
        frame(ws, cx);
    }
    // The open's own width change (the window's first size, then the requested one) must
    // not read as the first step of a stream when the test's real step lands milliseconds
    // later: a settled open forgets the re-wrap's change timing.
    cancel_reflow(ws, cx);
}

/// Wall and thread-CPU clocks for a frame-cost assert, started together.
///
/// The budget a frame-cost test asserts is a frame's cost on an uncontended machine
/// (the CONSTITUTION's reference setup). Wall time alone measures that plus whatever
/// the scheduler did to this thread while the rest of the suite ran in parallel: in
/// one 349 s gate run a scrub frame whose uncontended cost is a few ms read a 54 ms
/// median, and a cold frame that takes 1.9 ms alone read 50.7 ms. Thread CPU time
/// excludes descheduling, and on an uncontended core it is the wall time, so the
/// absolute budgets keep their numbers. CPU time alone would miss a frame that
/// blocks (sleep, I/O, a lock) instead of working, so tests assert both clocks: a
/// CPU statistic (median or p95, the honest typical or tail cost) and the wall
/// minimum (at least one frame in the run went through with no block and no
/// preemption; a fixed per-frame cost, busy or blocked, raises every sample and
/// fails both). Where no thread-CPU clock exists (Windows, wasm) the CPU reading
/// falls back to wall and the wall minimum carries the robustness.
struct FrameClocks {
    cpu_start: Option<std::time::Duration>,
    wall_start: std::time::Instant,
}

impl FrameClocks {
    fn start() -> Self {
        Self {
            cpu_start: thread_cpu_now(),
            wall_start: std::time::Instant::now(),
        }
    }

    /// `(cpu, wall)` since `start`; cpu equals wall where no thread clock reads.
    fn elapsed(&self) -> (std::time::Duration, std::time::Duration) {
        let wall = self.wall_start.elapsed();
        let cpu = self
            .cpu_start
            .zip(thread_cpu_now())
            .map(|(then, now)| now.saturating_sub(then))
            .unwrap_or(wall);
        (cpu, wall)
    }
}

/// This thread's CPU time (user plus system), or `None` where the platform offers
/// no thread CPU clock to read cheaply.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "android"))]
#[allow(
    unsafe_code,
    reason = "clock_gettime(CLOCK_THREAD_CPUTIME_ID) into a caller-owned timespec"
)]
fn thread_cpu_now() -> Option<std::time::Duration> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid, writable timespec; 0 is the read's success.
    if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) } != 0 {
        return None;
    }
    Some(std::time::Duration::new(
        u64::try_from(time.tv_sec).ok()?,
        u32::try_from(time.tv_nsec).ok()?,
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "android")))]
fn thread_cpu_now() -> Option<std::time::Duration> {
    None
}

/// The window's new size, then the one forced frame the browser draws for it: cached views
/// re-rendered and nothing else. No next-frame callback runs. Returns `(cpu_ms, wall_ms)`
/// for the draw on the clocks of `FrameClocks` (cpu equals wall where no thread clock
/// reads); callers that only need the frame ignore the pair.
fn forced_frame(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    (w, h): (f32, f32),
) -> (f64, f64) {
    cx.simulate_resize(size(px(w), px(h)));
    cx.update(|window, cx| {
        window.refresh();
        ws.update(cx, |_, cx| cx.notify());
        let clocks = FrameClocks::start();
        window.draw(cx).clear(cx);
        let (cpu, wall) = clocks.elapsed();
        (cpu.as_secs_f64() * 1000., wall.as_secs_f64() * 1000.)
    })
}

/// The page's text column this frame, and the note's opening fade as it stands.
fn column_and_fade(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (gpui::Bounds<gpui::Pixels>, f32) {
    let text = cx
        .update(|window, _| window.debug_bounds("page-text"))
        .expect("the text column is drawn");
    let opacity = ws
        .read_with(cx, |w, _| w.note_arrive.as_ref().map(|(_, at)| *at))
        .map(|at| crate::design::motion::note_arrive_frame(at).opacity)
        .unwrap_or(0.);
    (text, opacity)
}

// ===== QA 77 round 5: N2 (the Callout row under P3) and NF1 (stale source table) =====
//
// QA called the Thesis card an inline margin card. It is a document Callout: one `Item::Block`
// row, not a `MarginView`. These walk the same paint path: a held gap pushes P3's last row below
// its laid-out box, and a drag table built at 1000 must not be applied to the 1280 wrap.

/// The demo note's opening, P3, the Thesis Callout and the next heading. The Callout parses as
/// a real `BlockKind::Callout`, not a reader card.
const N2_NOTE: &str = "# N\n\nI have started to think that a street is a room without a ceiling. It has walls, which are the fronts of the buildings.\n\n## What makes a room\n\nA room is somewhere you are allowed to do nothing in particular. A corridor is not a room: you pass through it.\n\nPeople sit where there are places to sit, and they stay where other people are already staying. That is nearly the whole of Whyte, and I did not believe it until I tried the bench test on my own walk to the ferry.\n\n> [!NOTE] Thesis, one line\n> A street is good in proportion to the number of reasons it gives you to stand still.\n\n## Who is watching\n\nA street is watched by the people who use it, or it is not watched at all.\n";

fn block_starting_with(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    prefix: &str,
) -> delu_doc::model::BlockId {
    fn walk(blocks: &[delu_doc::model::Block], prefix: &str) -> Option<delu_doc::model::BlockId> {
        blocks.iter().find_map(|b| {
            let here = b.text.text.starts_with(prefix).then_some(b.id);
            here.or_else(|| walk(&b.children, prefix))
        })
    }
    ws.read_with(cx, |w, cx| {
        walk(
            &w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .doc
                .blocks,
            prefix,
        )
        .unwrap_or_else(|| panic!("no block starts with {prefix:?}"))
    })
}

fn callout_block(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> delu_doc::model::BlockId {
    fn walk(blocks: &[delu_doc::model::Block]) -> Option<delu_doc::model::BlockId> {
        blocks.iter().find_map(|b| {
            matches!(b.kind, delu_doc::model::BlockKind::Callout { .. })
                .then_some(b.id)
                .or_else(|| walk(&b.children))
        })
    }
    ws.read_with(cx, |w, cx| {
        walk(
            &w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .doc
                .blocks,
        )
        .expect("the note has a Callout")
    })
}

/// The Thesis card's first child line, whose painted glyphs follow the row if the card moves.
fn callout_child(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> delu_doc::model::BlockId {
    let id = callout_block(ws, cx);
    fn find(
        blocks: &[delu_doc::model::Block],
        id: delu_doc::model::BlockId,
    ) -> Option<&delu_doc::model::Block> {
        blocks
            .iter()
            .find_map(|b| (b.id == id).then_some(b).or_else(|| find(&b.children, id)))
    }
    ws.read_with(cx, |w, cx| {
        find(
            &w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .doc
                .blocks,
            id,
        )
        .and_then(|b| b.children.first())
        .expect("the Callout has a line")
        .id
    })
}

/// No P3 row may paint into the Thesis card. The card is laid out (`block_bounds`) and drawn
/// with a paint-only `Shift`, so add that shift to its laid-out top and check the child line
/// actually moved with it, not just the arithmetic.
fn assert_clear_of_callout(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    p3: delu_doc::model::BlockId,
    callout: delu_doc::model::BlockId,
    child: delu_doc::model::BlockId,
    at: (f32, f32),
    what: &str,
) {
    assert_clear_of_callout_with(ws, cx, p3, callout, child, at, what, || {}, 314.);
}

// ===== Backgrounds follow their glyphs (text drag and re-wrap) =====

type PaintedFills = Vec<(
    u64,
    &'static str,
    std::ops::Range<usize>,
    gpui::Bounds<gpui::Pixels>,
    f32,
)>;
type PaintedGlyphs = Vec<(u64, usize, gpui::Bounds<gpui::Pixels>)>;

/// What the paints this call presents recorded as backgrounds, marks and strikes, and the last
/// place each glyph was painted: per fill and per glyph the last paint wins, so the capture
/// reads one settled tree even though test-mode flushes may present it more than once.
fn painted_frame(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (PaintedFills, PaintedGlyphs) {
    // Probes first: in test mode GPUI draws every dirty window when an outermost update
    // flushes (its `flush_effects`), so each notify below and each task `run_until_parked`
    // completes already presents a frame. Starting the probes after those flushes (the old
    // order) left the explicit draw replaying cached paint and the capture empty on every
    // retry under load. With the probes on from entry, whichever flush walks the rows
    // records them; the maps below keep the last place per fill and per glyph.
    gpui::start_glyph_probe();
    crate::editor::text::deco_probe::start();
    // One frame, after the page has settled: every fill and glyph in the probes comes from the
    // same settled tree, so two blocks' places can be compared. A frame replayed from the cached view
    // would walk no rows at all, hence the editor's own notify.
    ws.update(cx, |_, cx| cx.notify());
    ws.update(cx, |w, cx| {
        if let Some(ed) = &w.editor {
            ed.update(cx, |_, cx| cx.notify());
        }
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let mut fills: std::collections::HashMap<
        (u64, &'static str, std::ops::Range<usize>),
        gpui::Bounds<gpui::Pixels>,
    > = std::collections::HashMap::new();
    let mut inks: std::collections::HashMap<(u64, &'static str, std::ops::Range<usize>), f32> =
        std::collections::HashMap::new();
    for (block, kind, range, at, ink) in crate::editor::text::deco_probe::take() {
        fills.insert((block, kind, range.clone()), at);
        inks.insert((block, kind, range), ink);
    }
    let painted = fills
        .into_iter()
        .filter_map(|(key, at)| inks.get(&key).map(|ink| (key.0, key.1, key.2, at, *ink)))
        .collect();
    let mut last: std::collections::HashMap<
        (u64, usize),
        (u64, usize, gpui::Bounds<gpui::Pixels>),
    > = std::collections::HashMap::new();
    for (tag, _, _, _, index, origin, advance, line_height, ..) in gpui::take_glyph_probe() {
        if index == usize::MAX {
            continue;
        }
        last.insert(
            (tag, index),
            (
                tag,
                index,
                gpui::Bounds::new(origin, size(advance, line_height)),
            ),
        );
    }
    (painted, last.into_values().collect())
}

/// `painted_frame` until the scene it asks for is in it: one captured paint can land before a
/// deferred relayout or measure does (the load-dependent frame delivery `draw` documents
/// above), so a single capture can hold none of the fills a test then asserts on. The wait is
/// the capture itself: each iteration settles every task (`run_until_parked` inside
/// `painted_frame`) and presents a frame with the probes already on, so a deferred layout
/// lands by the next capture deterministically — no draw count and no wall-clock pause is the
/// signal. The bound is only a hang guard, like `draw_graph_until_ready`'s.
fn painted_frame_until(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    what: &str,
    ready: impl Fn(&PaintedFills, &PaintedGlyphs) -> bool,
) -> (PaintedFills, PaintedGlyphs) {
    let mut last = (PaintedFills::new(), PaintedGlyphs::new());
    for _ in 0..1000 {
        last = painted_frame(ws, cx);
        if ready(&last.0, &last.1) {
            return last;
        }
    }
    panic!(
        "{what}: no painted frame held the scene ({} fills, {} glyphs)",
        last.0.len(),
        last.1.len()
    );
}

/// The last entry per key, in paint order: a probe left on across `draw` records every frame
/// `draw` delivered, and how many landed varies with the machine, so counts and joins over the
/// raw records would count frames, not what one frame painted.
fn keep_last_by<T, K>(items: Vec<T>, key: impl Fn(&T) -> K) -> Vec<T>
where
    K: Eq + std::hash::Hash,
{
    let mut last: std::collections::HashMap<K, usize> = std::collections::HashMap::new();
    for (ix, item) in items.iter().enumerate() {
        last.insert(key(item), ix);
    }
    items
        .into_iter()
        .enumerate()
        .filter(|(ix, item)| last.get(&key(item)) == Some(ix))
        .map(|(_, item)| item)
        .collect()
}

// ===== Whole words with a line-change fade (glyph cascade v2, candidate B) =====
//
// A word moves as one paint unit on the re-wrap's spring, and a word that changes line fades by
// position: full ink on its old or its new row, at most 0.05 once a quarter row from both. The
// re-wrap and the text drag call the same `motion::ink_fade`, and those are walked on the paint
// tables at fixed motion times (glyph cascade v2 §7).

/// Every word's fade on the re-wrap's paint table at a fixed motion time, checked against the
/// shared law, plus the two limits §7 puts on whole words: full ink on the rows it is between and
/// at most 0.05 anywhere else.
fn assert_rewrap_fades(ws: &Entity<Workspace>, cx: &mut VisualTestContext, at_ms: u64) {
    use crate::design::motion::ink_fade;
    let blocks: Vec<delu_doc::model::BlockId> =
        text_blocks(ws, cx).into_iter().map(|(id, _)| id).collect();
    let mut seen = 0;
    for id in blocks {
        let units = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .reflow_units_debug(id)
        });
        for (range, by, opacity, y_old, y_new, lh, laid) in units {
            seen += 1;
            let y = laid + f32::from(by.y);
            let want = ink_fade(y, y_old, y_new, lh);
            assert!(
                (opacity - want).abs() < 1e-4,
                "{at_ms} ms: {range:?} paints ink {opacity} but the shared fade says {want} \
                 (y {y}, rows {y_old} and {y_new}, laid {laid}, by {:?}, lh {lh})",
                by.y
            );
            let off = (y - y_old).abs().min((y - y_new).abs());
            if off > 0.35 * lh {
                assert!(
                    opacity <= 0.05,
                    "{at_ms} ms: {range:?} is {off} px off both rows at ink {opacity} \
                     (y {y}, rows {y_old} and {y_new}, laid {laid}, lh {lh})"
                );
            }
            if (y - y_old).abs() < 0.01 || (y - y_new).abs() < 0.01 {
                assert!(
                    opacity >= 0.99,
                    "{at_ms} ms: {range:?} is on a row at ink {opacity}"
                );
            }
        }
    }
    assert!(seen > 0, "{at_ms} ms: the glide painted no words");
}

/// Hold a run on the phone, then run the Android Back. The drag must be the
/// top layer on every one of Back's routes.
fn hold_a_phone_run(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (delu_doc::model::BlockId, gpui::Point<gpui::Pixels>) {
    draw(cx, ws, (390., 844.));
    let (block, _) = text_block(ws, cx);
    select_text(ws, cx, block, 4, 13);
    draw(cx, ws, (390., 844.));
    let press = caret_point(ws, cx, block, 6) + point(px(2.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    assert!(text_drag_active(ws, cx), "the long press holds the run");
    draw(cx, ws, (390., 844.));
    (block, press)
}

fn end_phone_run(cx: &mut VisualTestContext, press: gpui::Point<gpui::Pixels>) {
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(9),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
}

/// A real touch (the recognizer runs, as on the phone), unlike `finger`'s synthesized drag.
fn phone_touch(
    cx: &mut VisualTestContext,
    id: u64,
    phase: gpui::TouchPhase,
    at: gpui::Point<gpui::Pixels>,
) {
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(id),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    });
}

/// A real finger dragging the drawer sideways: GPUI's recognizer turns these raw touches into
/// the phased scroll events the drawer receives on a phone. Its scroll events carry the touch's
/// start position, so the gesture stays over a drawer that follows the finger. A frame between
/// steps re-hit-tests the sliding drawer as the app's loop does; without it the stuck drag hid
/// behind the last painted frame. `pause` makes the release a slow drag (settle by distance);
/// zero makes it a flick (settle by velocity).
fn drawer_swipe(
    cx: &mut VisualTestContext,
    id: u64,
    from: f32,
    to: f32,
    y: f32,
    pause: std::time::Duration,
) {
    phone_touch(cx, id, gpui::TouchPhase::Started, point(px(from), px(y)));
    const STEPS: usize = 6;
    for step in 1..=STEPS {
        if !pause.is_zero() {
            crate::clock::advance(pause);
        }
        let x = from + (to - from) * step as f32 / STEPS as f32;
        phone_touch(cx, id, gpui::TouchPhase::Moved, point(px(x), px(y)));
        plain_frame(cx);
    }
    if !pause.is_zero() {
        crate::clock::advance(pause);
    }
    phone_touch(cx, id, gpui::TouchPhase::Ended, point(px(to), px(y)));
    plain_frame(cx);
}

/// The note and the press the jitter tests share: "golf" selected in the middle of a long line.
fn phone_jitter_setup(
    cx: &mut TestAppContext,
    scale: f32,
) -> (
    Entity<Workspace>,
    &mut VisualTestContext,
    delu_doc::model::BlockId,
    String,
) {
    let line = "alpha bravo charlie delta golf hotel india juliet kilo lima mike november tango";
    let (ws, cx) = open_files(
        cx,
        &[(format!("jitter-{scale}"), format!("# N\n\n{line}\n"))],
    );
    cx.simulate_scale_factor_change(scale);
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let at = line.find("golf").expect("golf") + 2;
    let press = caret_point(&ws, cx, block, at) + point(px(1.), px(6.));
    phone_touch(cx, 300, gpui::TouchPhase::Started, press);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    phone_touch(cx, 300, gpui::TouchPhase::Ended, press);
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()),
        "golf",
        "{scale}: the word is selected first"
    );
    (ws, cx, block, line.to_owned())
}

/// The selection's two ends, to prove jitter never moved it.
fn phone_selection(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (crate::editor::core::Pos, crate::editor::core::Pos) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.sel.anchor, e.core.sel.head)
    })
}

/// A held frame's glyphs by index, so list order (a HashMap's) never decides a comparison.
fn glyph_map(
    glyphs: Vec<(usize, gpui::Bounds<gpui::Pixels>)>,
) -> std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> {
    glyphs.into_iter().collect()
}

/// Home run cases: a word at the start, middle and end of a line (the end is the owner's golf at
/// a line end), the first and last word of a paragraph, a list item, and a run that wraps two
/// lines. Each is (the block's own text to find, the run inside it).
const HOME_CASES: [(&str, &str); 7] = [
    ("golf alpha bravo charlie delta", "golf"),
    ("alpha bravo golf charlie delta", "golf"),
    ("alpha bravo charlie delta golf", "golf"),
    (
        "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap",
        "matters",
    ),
    (
        "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap",
        "gap",
    ),
    (
        "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap",
        "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap",
    ),
    ("tango alpha bravo charlie", "tango"),
];

fn home_note() -> String {
    "# Home\n\ngolf alpha bravo charlie delta\n\nalpha bravo golf charlie delta\n\nalpha bravo charlie delta golf\n\nmatters for drawing, is a set of habits: measuring one thing against another, looking at the gap\n\n- [ ] tango alpha bravo charlie\n".to_owned()
}

/// A wrapped row's last word and three press points on the finger's row: the word's left half,
/// its right half, and the space the row ends with.
struct WrapProbe {
    word: String,
    word_range: std::ops::Range<usize>,
    left: gpui::Point<gpui::Pixels>,
    right: gpui::Point<gpui::Pixels>,
    space: gpui::Point<gpui::Pixels>,
    end: gpui::Point<gpui::Pixels>,
    row_point: gpui::Point<gpui::Pixels>,
    line_height: gpui::Pixels,
    row_end: usize,
}

fn wrap_probe(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> WrapProbe {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let text = e.core.text_of(block).expect("text").text.clone();
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("layout");
        let ri = (0..256).find(|ri| l.row_wraps(*ri)).expect("a wrapped row");
        let range = l.row_range(ri).expect("row");
        let trimmed = text[range.clone()].trim_end();
        let last = trimmed.char_indices().last().expect("a word in the row").0;
        let rel = crate::editor::core::word_at(trimmed, last);
        let word = range.start + rel.start..range.start + rel.end;
        let a = l.position_for(word.start);
        let b = l.position_at_row_end(word.end);
        let row = l.position_at_row_end(range.end);
        let y = a.y + l.line_height / 2.;
        WrapProbe {
            word: text[word.clone()].to_string(),
            word_range: word,
            left: point(a.x + (b.x - a.x) * 0.25, y),
            right: point(a.x + (b.x - a.x) * 0.75, y),
            space: point(b.x + (row.x - b.x) * 0.75, y),
            end: point(row.x - px(1.), y),
            row_point: row,
            line_height: l.line_height,
            row_end: range.end,
        }
    })
}

fn clear_selection(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel =
                crate::editor::core::Selection::caret(crate::editor::core::Pos::new(block, 0));
            cx.notify();
        });
    });
}

fn selected_text(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    })
}

const WRAP_LINE: &str = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango uniform victor whiskey xray yankee zulu";

/// Hold `run` in one note at `width` and `scale`, with the motion clock frozen
/// so a settled held frame is the preview's own layout, not a mid-glide one.
fn drag_polish_hold<'a>(
    cx: &'a mut TestAppContext,
    note: &str,
    name: &str,
    run: &str,
    width: f32,
    scale: f32,
    level: crate::design::motion::Level,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    delu_doc::model::BlockId,
    usize,
) {
    use crate::design::motion;
    use std::time::Duration;
    motion::set_test_level(Some(level));
    motion::freeze(Some(Duration::from_millis(400)));
    let (ws, cx) = open_files(cx, &[(name.to_owned(), note.to_owned())]);
    cx.simulate_scale_factor_change(scale);
    draw(cx, &ws, (width, 900.));
    let block = block_with_text(&ws, cx, run.trim());
    let at = body_text(&ws, cx, block)
        .find(run)
        .unwrap_or_else(|| panic!("the run {run:?}"));
    select_text(&ws, cx, block, at, at + run.len());
    draw(cx, &ws, (width, 900.));
    let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    (ws, cx, block, at)
}

fn drag_polish_selected(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let (block, a, b) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (a, b) = e.core.ordered();
        (a.block, a.offset, b.offset)
    });
    body_text(ws, cx, block)
        .get(a..b)
        .unwrap_or("??")
        .to_owned()
}

#[cfg(not(target_family = "wasm"))]
struct GraphNotice(gpui::Entity<Workspace>);

#[cfg(not(target_family = "wasm"))]
impl gpui::Render for GraphNotice {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement, Styled};
        self.0.update(cx, |w, cx| {
            let notice = w.gx_notice(cx);
            gpui::div().relative().size_full().children(notice)
        })
    }
}

#[cfg(not(target_family = "wasm"))]
struct GraphTopBar(gpui::Entity<Workspace>);

#[cfg(not(target_family = "wasm"))]
impl gpui::Render for GraphTopBar {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement, Styled};
        let top = self.0.update(cx, |w, cx| w.gx_cached_top(cx));
        gpui::div().relative().w(px(1360.)).h(px(60.)).child(top)
    }
}

fn open_with_a_tension(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let annotation = r#"{"type":"created","event_id":"ev1","at":1,"annotation":{"id":"01QA48CARD00000000000000001","note_id":"01QA48SELF","kind":"contradiction","by":"ai","anchor":{"exact":"Pick the dull tool and keep it for ten years.","prefix":"","suffix":"","start":36,"end":85},"title":"Contradicts an earlier note","body":"Both can be true.","severity":"medium","state":"open","at":1,"updated_at":1,"model":"mock","sources":[{"note_id":"01QA48SRC","block_id":"b1","quote":"I kept the tool for six weeks."}]}}"#;
    let files = [
        (
            "Essays/In defence of boring software".to_owned(),
            "---\ndelu-id: 01QA48SELF\n---\n# In defence of boring software\n\nPick the dull tool and keep it for ten years. See [[Why I quit tracking habits]].\n"
                .to_owned(),
        ),
        (
            "Essays/Why I quit tracking habits".to_owned(),
            "---\ndelu-id: 01QA48SRC\ncreated: 2026-09-19\n---\n# Why I quit tracking habits\n\nI kept the tool for six weeks.\n"
                .to_owned(),
        ),
        (
            ".delu/annotations/01QA48SELF.jsonl".to_owned(),
            format!("{annotation}\n"),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "In defence of boring software")
            .map(|e| e.id.clone())
            .expect("the note with a tension")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    (ws, cx)
}

/// On the phone the Show/Sorted row lives in the filter sheet, not above the cards.
struct TensionFilterProbe(Entity<Workspace>);

impl gpui::Render for TensionFilterProbe {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement, Styled};
        self.0.update(cx, |w, cx| {
            gpui::div()
                .relative()
                .size_full()
                .child(w.gx_filter_sheet(true, cx))
        })
    }
}

#[gpui::test]
fn a_narrow_diagram_block_keeps_its_toolbar_inside(cx: &mut TestAppContext) {
    let note = "# N\n\n```mermaid\ngraph TD\n  A-->B\n```\n";
    let (ws, cx) = open_files(cx, &[("diagram".into(), note.into())]);
    // Both header styles; the second is the one the app starts with.
    for feishu in [false, true] {
        crate::settings::set_base(feishu);
        for width in [360., 390.] {
            draw(cx, &ws, (width, 844.));
            let diagram = cx.debug_bounds("code-diagram").expect("the diagram");
            for button in ["code-lang", "code-wrap", "code-view", "code-copy"] {
                let bounds = cx.debug_bounds(button).expect(button);
                assert!(
                    bounds.right() <= diagram.right(),
                    "{button} ends at {:?}, the block at {:?} ({width} wide, feishu {feishu})",
                    bounds.right(),
                    diagram.right()
                );
            }
            let narrow = cx.debug_bounds("code-wrap").expect("wrap").size.width;
            assert!(
                narrow <= px(30.),
                "the icon alone, not {narrow:?} ({width} wide, feishu {feishu})"
            );
            // "Code block", the name an unnamed block shows, takes about 70px.
            let name = cx
                .debug_bounds("code-caption")
                .expect("the name")
                .size
                .width;
            assert!(
                name >= px(74.),
                "the block's name keeps room, not {name:?} ({width} wide, feishu {feishu})"
            );
        }

        draw(cx, &ws, (1280., 844.));
        let wide = cx.debug_bounds("code-wrap").expect("wrap").size.width;
        assert!(
            wide > px(60.),
            "a wide block shows the word, not {wide:?} (feishu {feishu})"
        );
    }
    crate::settings::set_base(false);
}
