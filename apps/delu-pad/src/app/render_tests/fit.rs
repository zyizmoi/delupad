//! The fit check (docs/development/testing.md): every screen, sheet, menu and dialog, drawn
//! with Delupad's own fonts at phone, tablet and desktop widths, in normal and large text, and
//! held to rules that need no stored picture or number (`fit/rules.rs`). A failure names the
//! scene, the widths, the control and what is wrong, one line each.
//!
//! The text is shaped by the shaper the Linux and web builds use, over the bundled fonts only,
//! so a line is as wide on every machine. The screens themselves still differ a little between
//! systems (key names, the title bar, a face only a Mac or Windows has), so a fault can show on
//! one system and not another.

mod known;
mod rules;
mod scenes;

use super::{draw, open_files_prepared};
use crate::app::Workspace;
use crate::shared_store::SharedStore;
use gpui::{
    Bounds, DevicePixels, Entity, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout,
    PaintRecord, Pixels, PlatformTextSystem, RenderGlyphParams, Size, TestAppContext,
    TestDispatcher, TextRenderingMode, VisualTestContext, px, size,
};
use gpui_renderer_wgpu::CosmicTextSystem;
use rules::{Fault, Frame, Rule, Told, check, told};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const SIZES: [(f32, f32); 5] = [
    (320., 693.),
    (360., 780.),
    (390., 844.),
    (820., 1100.),
    (1360., 900.),
];
/// How many controls a failing line names.
const SHOWN: usize = 400;
/// The large text a phone's owner can ask for.
const LARGE: f32 = 1.3;
/// How much of a phone the on-screen keyboard takes.
const KEYBOARD: f32 = 320.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum On {
    All,
    Phone,
    /// Tablet and desktop: what a phone draws as something else.
    Wide,
    /// The pointer's own: a touch screen has something else.
    Desktop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Library {
    /// The long note, a folder with a long name, and another note.
    Notes,
    /// A short note with every block a menu opens on, all of it on a phone's first screen.
    Menus,
    /// The long note, and a file that is not UTF-8.
    Refused,
    Empty,
}

type Show = Box<dyn Fn(&Entity<Workspace>, &mut VisualTestContext, (f32, f32))>;

/// One thing a person can be looking at.
pub(super) struct Scene {
    name: String,
    on: On,
    library: Library,
    /// A selector the surface may be drawn under besides the ids of `covers`.
    root: Option<&'static str>,
    /// The popovers and dialogs it draws, by id.
    covers: &'static [&'static str],
    /// Shows the writer's text, which is set lighter in the dark.
    prose: bool,
    /// Has a field, so it is also drawn with the phone's keyboard up.
    keyboard: bool,
    show: Show,
}

impl Scene {
    fn new(
        name: impl Into<String>,
        show: impl Fn(&Entity<Workspace>, &mut VisualTestContext, (f32, f32)) + 'static,
    ) -> Self {
        Scene {
            name: name.into(),
            on: On::All,
            library: Library::Notes,
            root: None,
            covers: &[],
            prose: false,
            keyboard: false,
            show: Box::new(show),
        }
    }
    fn on(mut self, on: On) -> Self {
        self.on = on;
        self
    }
    fn library(mut self, library: Library) -> Self {
        self.library = library;
        self
    }
    fn root(mut self, root: &'static str) -> Self {
        self.root = Some(root);
        self
    }
    fn covers(mut self, covers: &'static [&'static str]) -> Self {
        self.covers = covers;
        self
    }
    fn prose(mut self) -> Self {
        self.prose = true;
        self
    }
    fn keyboard(mut self) -> Self {
        self.keyboard = true;
        self
    }
    /// For each thing the scene is about, the selectors it may be drawn under: a popover's
    /// own, a sheet's (its id), or the scene's `root`.
    fn roots(&self) -> Vec<Vec<String>> {
        self.covers
            .iter()
            .map(|id| {
                let mut any = vec![format!("popover:{id}"), (*id).to_owned()];
                any.extend(self.root.map(str::to_owned));
                any
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct Variant {
    size: (f32, f32),
    large: bool,
    dark: bool,
    keyboard: bool,
}

impl Variant {
    fn touch(self) -> bool {
        self.size.0 < 1000.
    }
    fn scale(self) -> f32 {
        if self.large { LARGE } else { 1. }
    }
    fn label(self) -> String {
        let mut label = format!("{:.0}", self.size.0);
        for (on, word) in [
            (self.large, " large text"),
            (self.dark, " dark"),
            (self.keyboard, " keyboard up"),
        ] {
            if on {
                label.push_str(word);
            }
        }
        label
    }
}

fn variants(scene: &Scene) -> Vec<Variant> {
    let mut all = Vec::new();
    for size in SIZES {
        let phone = size.0 < 600.;
        match scene.on {
            On::Phone if !phone => continue,
            On::Wide if phone => continue,
            On::Desktop if size.0 < 1000. => continue,
            _ => {}
        }
        for large in [false, true] {
            let plain = Variant {
                size,
                large,
                dark: false,
                keyboard: false,
            };
            all.push(plain);
            if scene.prose && !large {
                all.push(Variant {
                    dark: true,
                    ..plain
                });
            }
            if scene.keyboard && phone {
                all.push(Variant {
                    keyboard: true,
                    ..plain
                });
            }
        }
    }
    all
}

/// GPUI's shaper over the bundled fonts and no font of the machine's.
struct Bundled {
    inner: CosmicTextSystem,
    added: Mutex<HashSet<(usize, usize)>>,
}

impl Bundled {
    fn new() -> Arc<Self> {
        Arc::new(Bundled {
            inner: CosmicTextSystem::new_without_system_fonts(crate::theme::UI_FONT),
            added: Mutex::default(),
        })
    }
}

impl PlatformTextSystem for Bundled {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        // every app a test starts registers the same files with the one shaper
        let mut added = self.added.lock().unwrap_or_else(PoisonError::into_inner);
        let new = fonts
            .into_iter()
            .filter(|font| added.insert((font.as_ptr() as usize, font.len())))
            .collect();
        self.inner.add_fonts(new)
    }
    fn all_font_names(&self) -> Vec<String> {
        self.inner.all_font_names()
    }
    fn font_id(&self, font: &Font) -> gpui::Result<FontId> {
        // a family only the OS has (the numerals' Helvetica Neue) is drawn in the app's own face
        self.inner.font_id(font).or_else(|_| {
            let mut ours = font.clone();
            ours.family = crate::theme::UI_FONT.into();
            self.inner.font_id(&ours)
        })
    }
    fn font_metrics(&self, font: FontId) -> FontMetrics {
        self.inner.font_metrics(font)
    }
    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Bounds<f32>> {
        self.inner.typographic_bounds(font, glyph)
    }
    fn advance(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Size<f32>> {
        self.inner.advance(font, glyph)
    }
    fn glyph_for_char(&self, font: FontId, ch: char) -> Option<GlyphId> {
        self.inner.glyph_for_char(font, ch)
    }
    fn glyph_raster_bounds(&self, _: &RenderGlyphParams) -> gpui::Result<Bounds<DevicePixels>> {
        // nothing is looked at, so no glyph is drawn
        Ok(Bounds::default())
    }
    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.inner.rasterize_glyph(params, bounds)
    }
    fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.inner.layout_line(text, size, runs)
    }
    fn recommended_rendering_mode(&self, font: FontId, size: Pixels) -> TextRenderingMode {
        self.inner.recommended_rendering_mode(font, size)
    }
}

/// What `#[gpui::test]` does around a test, with the given text system.
fn in_app<R>(
    test: &'static str,
    fonts: Arc<Bundled>,
    body: impl FnOnce(&mut TestAppContext) -> R,
) -> R {
    let dispatcher = TestDispatcher::new(0);
    let mut cx = TestAppContext::build_with_text_system(dispatcher.clone(), Some(test), fonts);
    let out = body(&mut cx);
    cx.run_until_parked();
    cx.update(|cx| {
        cx.background_executor().forbid_parking();
        cx.quit();
    });
    cx.run_until_parked();
    drop(cx);
    dispatcher.drain_tasks();
    out
}

fn library(kind: Library) -> Vec<(String, String)> {
    match kind {
        Library::Menus => vec![("menus.xml".into(), scenes::MENUS_NOTE.into())],
        Library::Notes | Library::Refused => vec![
            ("quota.xml".into(), scenes::NOTE.into()),
            (
                format!("{}/Appendix", scenes::FOLDER),
                "# Appendix of municipal figures\n\nThe figures.\n".into(),
            ),
            (
                "Parking minimums".into(),
                "# Municipal parking minimums and who pays for the empty spaces\n\n\
                 Cities copy the same parking quota from each other.\n"
                    .into(),
            ),
        ],
        Library::Empty => Vec::new(),
    }
}

/// One frame: what it painted, and what a screen reader is told of it.
fn frame_of(window: &mut gpui::Window, cx: &mut gpui::App) -> (Vec<PaintRecord>, Vec<Told>) {
    window.activate_a11y_for_test();
    window.debug_record_paint();
    window.draw(cx).clear(cx);
    (window.debug_paint_records().to_vec(), told(window))
}

/// Draws a scene one way and hands back its frame.
fn painted(
    test: &'static str,
    scene: &Scene,
    v: Variant,
    fonts: &Arc<Bundled>,
) -> (Vec<PaintRecord>, Vec<Told>) {
    crate::delu_mobile::set_keyboard(if v.keyboard { KEYBOARD } else { 0. });
    crate::themes::set_system_text_scale(v.scale());
    // a finger means a phone or a tablet, and neither has a Mac's window buttons
    crate::design::chrome::set_handheld_for_test(v.touch());
    let records = in_app(test, fonts.clone(), |cx| {
        let refused = scene.library == Library::Refused;
        let (ws, cx) = open_files_prepared(cx, &library(scene.library), false, |cx| {
            crate::delu_fonts::load(cx);
            crate::delu_mobile::set_touch_for_test(cx, v.touch());
            if refused {
                let dir = cx.global::<SharedStore>().top_folders()[0].2.clone();
                std::fs::write(dir.join(scenes::REFUSED), b"\xff\xfe not text").expect("the file");
            }
        });
        cx.update(|window, _| window.debug_set_text_scale(v.scale()));
        crate::theme::set_dark(v.dark);
        ws.update_in(cx, |w, window, cx| {
            let look = if v.dark { "dark" } else { "light" };
            w.set_pref(
                |p| {
                    p.appearance = look.into();
                    // nothing slides or fades: a frame is how it comes to rest, and no
                    // animation asks the test's still clock for another
                    p.motion = "off".into();
                },
                cx,
            );
            let long = w
                .entries
                .iter()
                .find(|e| e.title == scenes::TITLE || e.title == scenes::MENUS_TITLE)
                .map(|e| e.id.clone());
            if let Some(id) = long {
                w.open(&id, window, cx);
            }
        });
        draw(cx, &ws, v.size);
        (scene.show)(&ws, cx, v.size);
        draw(cx, &ws, v.size);
        // what slides, fades or drops into place gets there
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        draw(cx, &ws, v.size);
        cx.update(frame_of)
    });
    crate::design::chrome::set_handheld_for_test(false);
    records
}

/// One line a scene and rule: every width it shows at, and the controls, each in the first
/// scene that has it.
fn lines(found: Vec<(&str, String, Fault)>) -> Vec<String> {
    struct Seen {
        scene: String,
        labels: Vec<String>,
        what: String,
    }
    let mut by_control: BTreeMap<(Rule, String), Seen> = BTreeMap::new();
    for (scene, label, fault) in found {
        let seen = by_control
            .entry((fault.rule, fault.control))
            .or_insert_with(|| Seen {
                scene: scene.to_owned(),
                labels: Vec::new(),
                what: fault.what,
            });
        if seen.scene == scene && !seen.labels.contains(&label) {
            seen.labels.push(label);
        }
    }
    let mut by_scene: BTreeMap<(String, Rule), (BTreeSet<String>, Vec<String>)> = BTreeMap::new();
    for ((rule, control), seen) in by_control {
        let (labels, controls) = by_scene.entry((seen.scene, rule)).or_default();
        labels.extend(seen.labels);
        controls.push(format!("{control}: {}", seen.what));
    }
    by_scene
        .into_iter()
        .map(|((scene, _), (labels, controls))| {
            let labels: Vec<_> = labels.into_iter().collect();
            let more = match controls.len().saturating_sub(SHOWN) {
                0 => String::new(),
                n => format!("; and {n} more"),
            };
            let shown: Vec<_> = controls.into_iter().take(SHOWN).collect();
            format!(
                "{scene} @ {} px: {}{more}",
                labels.join(", "),
                shown.join("; ")
            )
        })
        .collect()
}

fn fit(test: &'static str, scenes: Vec<Scene>) {
    // `FIT_SCENE=dock cargo nextest run -p delu-pad fit_` draws only the scenes so named
    let only = std::env::var("FIT_SCENE").unwrap_or_default();
    let fonts = Bundled::new();
    let mut found = Vec::new();
    let mut missing = BTreeSet::new();
    let known: Vec<_> = known::KNOWN.iter().filter(|k| k.test == test).collect();
    let mut used = vec![false; known.len()];
    for scene in scenes.iter().filter(|s| s.name.contains(&only)) {
        let wanted = scene.roots();
        for v in variants(scene) {
            // said first, so a panic inside says where it was
            eprintln!("fit: {} @ {}", scene.name, v.label());
            let (records, told) = painted(test, scene, v, &fonts);
            let mut root = None;
            for any in &wanted {
                let drawn = any
                    .iter()
                    .find(|name| records.iter().any(|r| r.path.contains(name)));
                match drawn {
                    Some(name) => root = root.or(Some(name.as_str())),
                    None => {
                        missing.insert(format!(
                            "{} @ {} px: did not draw {}",
                            scene.name,
                            v.label(),
                            any[0]
                        ));
                    }
                }
            }
            let frame = Frame {
                size: v.size,
                keyboard: if v.keyboard { KEYBOARD } else { 0. },
                touch: v.touch(),
                root,
                theirs: scenes::THEIRS,
                told: &told,
            };
            for fault in check(&records, &frame) {
                let excused = known.iter().position(|k| {
                    scene.name.contains(k.scene)
                        && fault.control.contains(k.control)
                        && fault.what.contains(k.what)
                });
                match excused {
                    Some(at) => used[at] = true,
                    None => found.push((scene.name.as_str(), v.label(), fault)),
                }
            }
        }
    }
    let mut report: Vec<String> = missing.into_iter().collect();
    report.extend(lines(found));
    if only.is_empty() {
        report.extend(known.iter().zip(used).filter(|(_, used)| !used).map(|(k, _)| {
            format!(
                "known.rs: nothing in “{}” has “{}” with “{}” any more ({}): take the line out",
                k.scene, k.control, k.what, k.why
            )
        }));
    }
    assert!(report.is_empty(), "\n{}\n", report.join("\n"));
}

#[test]
fn fit_screens() {
    fit("fit_screens", scenes::screens());
}

#[test]
fn fit_settings() {
    fit("fit_settings", scenes::settings());
}

#[test]
fn fit_menus() {
    fit("fit_menus", scenes::menus());
}

#[test]
fn fit_dialogs() {
    fit("fit_dialogs", scenes::dialogs());
}

#[test]
fn fit_note_menus() {
    fit("fit_note_menus", scenes::note_menus());
}

#[test]
fn fit_phone_and_toasts() {
    let mut all = scenes::phone();
    all.extend(scenes::toasts());
    fit("fit_phone_and_toasts", all);
}

/// The ids of the popovers and dialogs the app's source builds.
fn ids_in(dir: &std::path::Path, ids: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).expect("the source").flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("gallery") || name.starts_with("render_tests") {
            continue;
        }
        if path.is_dir() {
            ids_in(&path, ids);
        } else if name.ends_with(".rs") {
            let text = std::fs::read_to_string(&path).expect("a source file");
            for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
                for make in ["Popover::new(\"", "Dialog::new(\"", "Dialog::alert(\""] {
                    for after in line.split(make).skip(1) {
                        ids.extend(after.split('"').next().map(str::to_owned));
                    }
                }
            }
        }
    }
}

#[test]
fn every_popover_and_dialog_has_a_scene() {
    let mut built = BTreeSet::new();
    ids_in(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut built,
    );
    let drawn: BTreeSet<String> = [
        scenes::screens(),
        scenes::settings(),
        scenes::menus(),
        scenes::dialogs(),
        scenes::note_menus(),
        scenes::phone(),
        scenes::toasts(),
    ]
    .iter()
    .flatten()
    .flat_map(|scene| scene.covers.iter().map(|id| (*id).to_owned()))
    .collect();
    let excused: BTreeSet<String> = scenes::NOT_DRAWN
        .iter()
        .map(|(id, _)| (*id).to_owned())
        .collect();
    let listed: BTreeSet<String> = drawn.union(&excused).cloned().collect();
    let new: Vec<_> = built.difference(&listed).collect();
    let gone: Vec<_> = listed.difference(&built).collect();
    let both: Vec<_> = drawn.intersection(&excused).collect();
    assert!(
        new.is_empty() && gone.is_empty() && both.is_empty(),
        "give these a scene in render_tests/fit/scenes.rs: {new:?}; \
         listed there but not in the app: {gone:?}; drawn and also excused: {both:?}"
    );
}

/// Faults put in on purpose, and one thing hidden under a cover that must not count.
struct Planted;

impl gpui::Render for Planted {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::StatefulInteractiveElement as _;
        use gpui::{InteractiveElement as _, ParentElement as _, Styled as _, div};
        let button = |id: &'static str, w: f32, h: f32| {
            div()
                .id(id)
                .debug_selector(|| id.into())
                .flex_none()
                .w(px(w))
                .h(px(h))
                .on_click(|_, _, _| {})
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(40.))
            .font_family(crate::theme::UI_FONT)
            .text_size(px(14.))
            .child(button("too-wide", 420., 48.).child("Wider than the phone"))
            .child(div().w(px(60.)).truncate().child("Check me and notes"))
            .child(button("too-small", 20., 20.))
            .child(
                div()
                    .relative()
                    .w(px(220.))
                    .h(px(48.))
                    .child(
                        button("under", 120., 48.)
                            .absolute()
                            .left_0()
                            .child("Under"),
                    )
                    .child(
                        button("over", 120., 48.)
                            .absolute()
                            .left(px(80.))
                            .child("Over"),
                    ),
            )
            .child(div().w(px(40.)).child("quotations"))
            .child(button("nameless", 48., 48.))
            .child(
                div()
                    .relative()
                    .child(button("hidden", 20., 20.))
                    .child(div().absolute().inset_0().occlude()),
            )
            // rows under a scroller's fold, wider than the phone: one of its own, and one of a
            // scroller inside it that the fold hides whole
            .child(
                div()
                    .id("scroller")
                    .w_full()
                    .h(px(60.))
                    .overflow_y_scroll()
                    .child(div().h(px(200.)))
                    .child(button("below-the-fold", 420., 48.).child("Under the fold"))
                    .child(
                        div()
                            .id("inner-scroller")
                            .w_full()
                            .h(px(60.))
                            .overflow_y_scroll()
                            .child(button("in-the-inner", 420., 48.).child("Inner")),
                    ),
            )
    }
}

#[test]
fn planted_faults_are_found() {
    let size_of_phone = (320., 693.);
    let (records, told) = in_app("planted_faults_are_found", Bundled::new(), |cx| {
        cx.update(|cx| crate::delu_fonts::load(cx));
        let (_, cx) = cx.add_window_view(|_, _| Planted);
        cx.simulate_resize(size(px(size_of_phone.0), px(size_of_phone.1)));
        cx.update(frame_of)
    });
    let faults = check(
        &records,
        &Frame {
            size: size_of_phone,
            keyboard: 0.,
            touch: true,
            root: None,
            theirs: &[],
            told: &told,
        },
    );
    let found = |rule: Rule, control: &str| {
        faults
            .iter()
            .any(|f| f.rule == rule && f.control.contains(control))
    };
    for (rule, control) in [
        (Rule::CutOff, "too-wide"),
        (Rule::CutOff, "below-the-fold"),
        (Rule::CutOff, "in-the-inner"),
        (Rule::LabelCut, "Check me and notes"),
        (Rule::SmallTarget, "too-small"),
        (Rule::Overlap, "under"),
        (Rule::WordBroken, "quotations"),
        (Rule::NoName, "nameless"),
    ] {
        assert!(
            found(rule, control),
            "no {rule:?} for {control}: {faults:?}"
        );
    }
    assert!(
        !faults
            .iter()
            .any(|f| f.rule == Rule::NoName && f.control.contains("Under")),
        "its words name it: {faults:?}"
    );
    assert!(
        !faults.iter().any(|f| f.control.contains("hidden")),
        "what a cover hides is not on the screen: {faults:?}"
    );
}
