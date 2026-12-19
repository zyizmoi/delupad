//! The rule of the keys: the next letter goes where the caret is drawn, and replaces only a
//! selection the person sees as active in the place that has the keys. Every place that can hold
//! the keys, every kind of action on it, drawn by only the frames the app asks for.

use std::collections::BTreeMap;
use std::ops::Range;

use delu_doc::editor::core::{Pos, TITLE};
use gpui::{Entity, Focusable, MouseButton, TestDispatcher};

use super::frames::asked;
use super::*;
use crate::app::View;
use crate::input::TextField;

/// The letter typed to find out where typing goes.
const PROBE: &str = "ʘ";

const RICH: &str = "# Parking\n\nEveryone always loves this parking quota and nobody disagrees with it at all.\n\n| a | b |\n| - | - |\n| cell one | two |\n\n```\nlet x = 1;\n```\n\n![cap](missing.png)\n\nA second paragraph to type in.\n\n1. one item\n2. two item\n\n> [!note]\n> aside\n";

/// Where the keys are when an action starts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    Body,
    Title,
    Cell,
    Code,
    Caption,
    NewComment,
    OwnComment,
    Reply,
    Card,
    Entry,
    Find,
    Palette,
    Sidebar,
    FolderPage,
    Settings,
    Shortcuts,
    Rename,
}

/// Grid of window points: the title bar, the sidebar, both sides of the text column, the card
/// column and the window's edges are all on it. The rows of points come in bands, one test each
/// (see [`Part`]).
///
/// Cut from 9 columns to 7 by a mutation run (cargo-mutants on the key code, `target/tmp/mutants*`,
/// recorded in the commit of proposal 2): a column is dropped only where another column was caught
/// by exactly the same mutants in every place and every row, so it caught nothing the other did not.
/// 130 was never told from 8 (both in the sidebar's strip), nor 1250 from 1130 (both in the card
/// column). 420/700, 300/1000 and 1000/1130 differ in 3 to 6 rows of 119 and stay.
const XS: &[f32] = &[8., 300., 420., 700., 1000., 1130., 1432.];
const BANDS: &[&[f32]] = &[&[8., 60., 130.], &[200., 400.], &[560., 890.]];

const KEYS: &[&str] = &[
    "escape",
    "enter",
    "shift-enter",
    "tab",
    "shift-tab",
    "left",
    "right",
    "up",
    "down",
    "home",
    "end",
    "backspace",
    "delete",
    "space",
    "a",
    "d",
    "e",
    "r",
    "cmd-a",
    "cmd-k",
    "cmd-p",
    "cmd-f",
    "cmd-n",
    "cmd-s",
    "cmd-z",
    "cmd-,",
    "cmd-.",
    "cmd-\\",
    "alt-]",
    "alt-[",
    "f6",
    "shift-f6",
    "cmd-shift-k",
];

#[derive(Clone, Copy, Debug)]
enum Act {
    Press(f32, f32),
    Keys(&'static str),
    Save,
    Reload,
    AwayAndBack,
    SecondWindow,
    /// A second window from the sidebar row's menu.
    RowMenuWindow,
    FocusMode,
    Narrow,
    Phone,
    Nothing,
}

/// One slice of a place's grid. A test is the unit the runner spreads over its threads (libtest and
/// nextest both), so one test per place meant 17 long tests that set the length of the whole run;
/// one test per slice makes five short ones, with the same actions in the same order (nextest
/// runs each test as its own process, <https://nexte.st/docs/design/how-it-works/>).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// The presses of one band of rows of points.
    Presses(usize),
    /// Every key.
    Keys,
    /// What the world does (a save, a reload, a second window, a new shape), after the place as it
    /// is entered.
    World,
}

impl Part {
    /// The actions of this slice.
    fn actions(self) -> Vec<Act> {
        match self {
            Self::Presses(band) => BANDS[band]
                .iter()
                .flat_map(|y| XS.iter().map(move |x| Act::Press(*x, *y)))
                .collect(),
            Self::Keys => KEYS.iter().map(|k| Act::Keys(k)).collect(),
            Self::World => WORLD.to_vec(),
        }
    }
}

const WORLD: &[Act] = &[
    Act::Nothing,
    Act::Save,
    Act::Reload,
    Act::AwayAndBack,
    Act::SecondWindow,
    Act::RowMenuWindow,
    Act::FocusMode,
    Act::Narrow,
    Act::Phone,
];

/// What can be seen of the keys and of every text.
#[derive(Clone, Debug, PartialEq)]
struct Shot {
    holder: String,
    /// Each place typed in: its words, and what is selected in them.
    texts: BTreeMap<String, (String, Range<usize>)>,
    /// What is open: pages, menus, fields, cards.
    open: String,
}

impl Shot {
    fn typed_in(&self) -> bool {
        self.texts.contains_key(&self.holder)
    }
}

fn shot(w: &mut Win, what: &str) -> Shot {
    let ws = w.ws.clone();
    w.cx.update(|window, cx| {
        let ws = ws.read(cx);
        let r = &ws.reader;
        let mut texts = BTreeMap::new();
        let mut holder = None;
        let mut fields: Vec<(String, Entity<TextField>)> = vec![
            ("comment".into(), r.note_field.clone()),
            ("reply".into(), r.reply_field.clone()),
            ("search".into(), ws.search.clone()),
            ("settings".into(), ws.settings_filter.clone()),
        ];
        if let Some(rename) = &ws.rename {
            fields.push(("rename".into(), rename.field.clone()));
        }
        if let Some(menu) = &ws.font_menu {
            fields.push(("font".into(), menu.field.clone()));
        }
        let mut find = false;
        if let Some(editor) = &ws.editor {
            let e = editor.read(cx);
            fields.extend(e.every_field());
            find = e.find.is_some();
            let (from, to) = e.core.ordered();
            // the title first: it is typed in like a block, though it is not one
            let (mut all, mut starts) = (format!("{}\n", e.core.doc.title.text), BTreeMap::new());
            starts.insert(TITLE.0, 0);
            e.core.doc.for_each_block(|b| {
                starts.insert(b.id.0, all.len());
                all.push_str(&b.text.text);
                all.push('\n');
            });
            let at = |p: Pos| starts.get(&p.block.0).map_or(0, |s| s + p.offset);
            texts.insert("note".to_owned(), (all, at(from)..at(to)));
            if e.focus.is_focused(window) {
                // a whole block picked draws no caret: it is not typed into
                holder = Some(if e.core.block_sel.is_some() {
                    "note block".to_owned()
                } else {
                    "note".to_owned()
                });
            }
        }
        for (name, field) in fields {
            if field.focus_handle(cx).is_focused(window) {
                holder = Some(name.clone());
            }
            let field = field.read(cx);
            texts.insert(name, (field.text.to_string(), field.selection()));
        }
        // the innermost context: a button inside the editor is not typed in
        let typing = window
            .context_stack()
            .last()
            .is_some_and(|c| crate::design::focus::typing_in(std::slice::from_ref(c)));
        let holder = match holder {
            Some(name) => {
                assert!(
                    typing || name == "note block",
                    "{what}: the keys are on {name}, which is not drawn"
                );
                name
            }
            None => {
                let stack = window.context_stack();
                assert!(!typing, "{what}: the keys are in a field this test does not know: {stack:?}");
                if r.focus.is_focused(window) {
                    "card".to_owned()
                } else if ws.focus.is_focused(window) {
                    "window".to_owned()
                } else {
                    "elsewhere".to_owned()
                }
            }
        };
        let open = format!(
            "{:?} {} {:?} {:?} search={} find={find} editing={} replying={} card={:?} margin={} detached={} status={} rename={} menus={:?} sidebar={} focus-mode={} graph={}",
            ws.settings_page.title_en(),
            match ws.view {
                View::Doc => "doc",
                View::Folder => "folder",
                _ => "other",
            },
            ws.current,
            ws.folder_current,
            ws.search_open,
            r.editing.is_some(),
            r.replying.is_some(),
            r.selected,
            r.margin_open,
            r.detached_open,
            r.status_open,
            ws.rename.is_some(),
            [
                ws.row_menu.is_some(),
                ws.doc_menu,
                ws.create_menu.is_some(),
                ws.theme_menu.is_some(),
                ws.font_menu.is_some(),
                ws.pref_menu.is_some(),
                ws.crumb_menu.is_some(),
                ws.nav_menu.is_some(),
                ws.trash_menu.is_some(),
                ws.library_menu_last.get(),
                ws.shortcuts,
                ws.confirm.is_some(),
                ws.editor.as_ref().is_some_and(|e| {
                    let e = e.read(cx);
                    e.menu.is_some() || e.slash.is_some() || e.core.block_sel.is_some()
                }),
            ],
            ws.sidebar_open,
            ws.focus_mode.on(),
            ws.gx.note_connections,
        );
        Shot {
            holder,
            texts,
            open,
        }
    })
}

/// One app of its own with the keys in one place.
struct Scene {
    app: TestAppContext,
    run: Run,
    place: Place,
    /// The note's selection as it was when the note last had the keys.
    seen: Range<usize>,
    /// The text column on screen, left and right.
    column: (f32, f32),
}

fn focus(w: &mut Win, handle: impl FnOnce(&Workspace, &gpui::App) -> gpui::FocusHandle) {
    let ws = w.ws.clone();
    w.cx.update(|window, cx| {
        let handle = handle(ws.read(cx), cx);
        window.focus(&handle, cx);
    });
    asked(&mut w.cx);
}

impl Scene {
    fn new(place: Place) -> Self {
        let name: &'static str = Box::leak(format!("keys-rule-{place:?}").into_boxed_str());
        let mut app = TestAppContext::build(TestDispatcher::new(0), Some(name));
        let has = match place {
            Place::OwnComment | Place::Card => Has::Yours,
            Place::Reply => Has::Delus,
            Place::Entry => Has::Lost,
            _ => Has::Nothing,
        };
        let mut run = if has_card(has) {
            Run::start_as(&mut app, has, DESKTOP, false)
        } else {
            let files = [
                ("Parking".to_owned(), RICH.to_owned()),
                ("Sub/Other".to_owned(), "Another note.\n".to_owned()),
            ];
            let (ws, cx) = open_files(&mut app, &files);
            cx.update(|window, cx| {
                ws.update(cx, |w, cx| {
                    w.reader.window_active = true;
                    let note = w.entries.iter().find(|e| e.meta.rel == "Parking.md");
                    let note = note.expect("the note is listed").id.clone();
                    w.open(&note, window, cx);
                })
            });
            draw(cx, &ws, DESKTOP);
            let dir = cx.update(|_, cx| cx.global::<SharedStore>().top_dirs()[0].clone());
            let w = Win {
                ws,
                cx: cx.clone(),
                dir,
                id: String::new(),
            };
            Run {
                held: Held::new(),
                w,
                other: None,
                size: DESKTOP,
                forced: false,
                sized: DESKTOP,
            }
        };
        let w = &mut run.w;
        // as a window in front is: focus listeners hear only of an active one
        w.cx.update(|window, _| window.activate_window());
        asked(&mut w.cx);
        // the words selected in the note while it has the keys, to see what becomes of them
        let words = match place {
            Place::Title => "Parking",
            Place::Cell => "cell one",
            Place::Code => "x = 1",
            _ => "second",
        };
        let column = column(w);
        focus(w, |ws, cx| {
            ws.editor.as_ref().expect("editor").read(cx).focus.clone()
        });
        select_words(&w.ws, &mut w.cx, words);
        asked(&mut w.cx);
        let seen = shot(w, "setup").texts["note"].1.clone();
        let mut scene = Self {
            app,
            run,
            place,
            seen,
            column,
        };
        scene.enter();
        scene
    }

    /// The keys from the note to the place.
    fn enter(&mut self) {
        let place = self.place;
        let run = &mut self.run;
        match place {
            Place::Body | Place::Title | Place::Cell | Place::Code => {}
            Place::Caption => focus(&mut run.w, |ws, cx| {
                let fields = ws.editor.as_ref().expect("editor").read(cx).every_field();
                let image = fields.iter().rev().find(|(n, _)| n.starts_with("caption"));
                image.expect("the image's caption").1.focus_handle(cx)
            }),
            Place::NewComment => {
                run.step(Do::Keys("cmd-shift-k"));
                run.step(Do::Type("half "));
            }
            Place::OwnComment => {
                run.step(Do::PressCard);
                run.step(Do::Keys("e"));
            }
            Place::Reply => {
                run.step(Do::PressCard);
                run.step(Do::Keys("r"));
                run.step(Do::Type("half "));
            }
            Place::Card | Place::Entry => run.step(Do::PressCard),
            Place::Find => run.step(Do::Keys("cmd-f")),
            Place::Palette => run.step(Do::Keys("cmd-k")),
            Place::Sidebar => focus(&mut run.w, |ws, _| ws.focus.clone()),
            Place::FolderPage => {
                let w = &mut run.w;
                let ws = w.ws.clone();
                w.cx.update(|window, cx| {
                    ws.update(cx, |ws, cx| {
                        let sub = ws.entries.iter().find(|e| e.title == "Sub");
                        let sub = sub.expect("the folder").id.clone();
                        assert!(ws.open_folder(&sub, window, cx));
                    })
                });
                asked(&mut w.cx);
                focus(w, |ws, _| ws.page_nav.handle.clone());
            }
            Place::Settings => {
                let w = &mut run.w;
                w.ws.update(&mut w.cx, |ws, cx| ws.open_settings(ws.settings_page, cx));
                asked(&mut w.cx);
            }
            Place::Shortcuts => {
                let w = &mut run.w;
                w.ws.update(&mut w.cx, |ws, cx| {
                    ws.open_settings(crate::settings::Page::Shortcuts, cx);
                });
                asked(&mut w.cx);
                focus(w, |ws, cx| ws.settings_filter.focus_handle(cx));
            }
            Place::Rename => {
                let w = &mut run.w;
                let ws = w.ws.clone();
                w.cx.update(|window, cx| {
                    ws.update(cx, |ws, cx| {
                        let id = ws.current.clone().expect("a note");
                        ws.start_rename(&id, window, cx);
                    })
                });
                asked(&mut w.cx);
            }
        }
        let shot = shot(&mut run.w, "entering");
        let holder = match place {
            Place::Body | Place::Title | Place::Cell | Place::Code => "note",
            Place::Caption => "caption",
            Place::NewComment | Place::OwnComment => "comment",
            Place::Reply => "reply",
            Place::Card | Place::Entry => "card",
            Place::Find => "find",
            Place::Palette => "search",
            Place::Sidebar => "window",
            Place::FolderPage => "elsewhere",
            Place::Settings => "window",
            Place::Shortcuts => "settings",
            Place::Rename => "rename",
        };
        assert!(shot.holder.starts_with(holder), "setup {place:?}: {shot:?}");
        if matches!(place, Place::NewComment | Place::OwnComment | Place::Reply) {
            let sel = &shot.texts["note"].1;
            assert!(
                sel.is_empty(),
                "{place:?}: a field takes the keys, the note has a caret: {sel:?}"
            );
        }
    }

    fn act(&mut self, act: Act) {
        let run = &mut self.run;
        // past the double click's time
        run.w
            .cx
            .executor()
            .advance_clock(std::time::Duration::from_secs(1));
        asked(&mut run.w.cx);
        match act {
            Act::Press(x, y) => run.press_at(point(px(x), px(y))),
            Act::Keys(k) => run.other_step(Do::Keys(k)),
            Act::Save => run.w.ws.update(&mut run.w.cx, |ws, cx| {
                ws.flush(cx);
            }),
            Act::Reload => run.w.ws.update(&mut run.w.cx, |ws, cx| {
                ws.reader_refresh(cx);
                if let Some(editor) = &ws.editor {
                    editor.update(cx, |e, cx| e.files_changed(cx));
                }
            }),
            Act::AwayAndBack => {
                run.w.cx.deactivate_window();
                asked(&mut run.w.cx);
            }
            Act::SecondWindow => {
                if run.w.ws.read_with(&run.w.cx, |ws, _| ws.current.is_some()) {
                    let mut other = second(&mut run.w);
                    other.cx.update(|window, _| window.activate_window());
                    asked(&mut other.cx);
                    run.other = Some(other);
                }
            }
            Act::RowMenuWindow => self.row_menu_window(),
            Act::FocusMode => run.other_step(Do::FocusMode),
            Act::Narrow => run.size = NARROW,
            Act::Phone => {
                run.held.set_touch(&mut run.w.cx);
                run.size = PHONE;
            }
            Act::Nothing => {}
        }
        let run = &mut self.run;
        // the window is this one again
        run.w.cx.update(|window, _| window.activate_window());
        run.frame();
        asked(&mut run.w.cx);
    }

    fn row_menu_window(&mut self) {
        let run = &mut self.run;
        let row = run.w.ws.read_with(&run.w.cx, |ws, _| {
            let id = ws.current.as_ref()?;
            ws.title_labels.borrow().get(id).map(|l| l.0.center())
        });
        let Some(row) = row else { return };
        run.w
            .cx
            .simulate_mouse_down(row, MouseButton::Right, Modifiers::none());
        run.w
            .cx
            .simulate_mouse_up(row, MouseButton::Right, Modifiers::none());
        asked(&mut run.w.cx);
        if drawn(&mut run.w, "rm-window") {
            let at = run.w.cx.debug_bounds("rm-window").expect("drawn").center();
            run.press_at(at);
            asked(&mut run.w.cx);
        }
    }

    /// The next letter goes where the caret is, and nowhere else.
    fn probe(&mut self, at: &Shot, what: &str) {
        let run = &mut self.run;
        run.w.cx.simulate_input(PROBE);
        asked(&mut run.w.cx);
        let after = shot(&mut run.w, what);
        for (name, (words, sel)) in &at.texts {
            let Some((now, _)) = after.texts.get(name) else {
                continue;
            };
            let typed = *name == at.holder;
            // a caption is also part of the note
            if name == "note" && at.holder.starts_with("caption") {
                continue;
            }
            let mut want = words.clone();
            if typed {
                want.replace_range(sel.clone(), PROBE);
            }
            let beside = format!("{}\n{PROBE}{}", &words[..sel.start], &words[sel.start..]);
            if typed && sel.is_empty() && *now == beside {
                continue;
            }
            assert_eq!(
                *now, want,
                "{what}: the keys are on {}, {sel:?} selected there; {name} reads wrong after a letter: {at:?}",
                at.holder
            );
        }
    }

    fn close(self) {
        self.run.w.cx.run_until_parked();
        self.app.quit();
    }

    /// One action from the place, judged. True when the scene can be used again.
    fn judge(&mut self, act: Act) -> bool {
        let what = format!("{:?}, then {act:?}", self.place);
        let before = shot(&mut self.run.w, &what);
        self.act(act);
        let after = shot(&mut self.run.w, &what);
        if after == before {
            return true;
        }
        let what = format!("{what}: {} to {}", before.holder, after.holder);
        let moved = before.holder != after.holder;
        match act {
            Act::Keys(_) => {}
            Act::Press(x, y) => {
                // a press moves the keys to what was pressed, or by opening or closing something;
                // the design's two named rules are the sidebar's keys and the one-line rename
                let into_note = after.holder == "note"
                    && y > 40.
                    && ((self.column.0..self.column.1).contains(&x)
                        || !before.typed_in()
                        || before.holder == "rename");
                let takes = after.holder != "note"
                    && after.holder != "window"
                    && after.holder != "elsewhere";
                assert!(
                    !moved || before.open != after.open || into_note || takes,
                    "{what}: a press on what takes no keys moved them: {before:?} {after:?}"
                );
            }
            _ => {
                // the world, a save, a change of shape or a row menu's pick moves no keys, unless
                // the place they were in left the screen with it (the press on the sidebar's row
                // is outside a one-line rename, which ends it)
                let reshaped = matches!(act, Act::FocusMode | Act::Narrow | Act::Phone)
                    || (matches!(act, Act::RowMenuWindow) && before.holder == "rename");
                assert!(
                    !moved
                        || (reshaped
                            && matches!(after.holder.as_str(), "note" | "elsewhere" | "window")),
                    "{what}: the keys moved by themselves"
                );
                for (name, (_, sel)) in &before.texts {
                    if let Some((_, now)) = after.texts.get(name) {
                        assert!(
                            now == sel || now.is_empty(),
                            "{what}: {name}'s selection changed"
                        );
                    }
                }
            }
        }
        // what is selected where the keys arrived was selected there by the person
        // (a press puts its own, and undo brings back the one an edit was made over)
        if moved && after.holder == "note" && !matches!(act, Act::Press(..) | Act::Keys("cmd-z")) {
            let sel = &after.texts["note"].1;
            assert!(
                sel.is_empty() || *sel == self.seen,
                "{what}: a selection the person did not make is live: {sel:?}, not {:?}",
                self.seen
            );
        }
        self.probe(&after, &what);
        false
    }
}

fn has_card(has: Has) -> bool {
    !matches!(has, Has::Nothing)
}

/// The left and right of the text column on screen.
fn column(w: &mut Win) -> (f32, f32) {
    w.ws.read_with(&w.cx, |ws, cx| {
        let ed = ws.editor.as_ref().expect("editor").read(cx);
        let bounds = ed.block_bounds.borrow();
        let left = bounds.values().map(|b| f32::from(b.left()));
        let right = bounds.values().map(|b| f32::from(b.right()));
        (left.fold(f32::MAX, f32::min), right.fold(0., f32::max))
    })
}

/// Runs `f` on a thread of its own: what an app leaves behind in thread locals goes with it.
fn apart(f: impl FnOnce() + Send) {
    std::thread::scope(|s| {
        let run = std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn_scoped(s, move || {
                // a press never lands on something still sliding in
                let _held = Held::new().frozen(std::time::Duration::from_millis(500));
                f();
            })
            .expect("a thread");
        if let Err(panic) = run.join() {
            std::panic::resume_unwind(panic);
        }
    });
}

/// What a grid keeps of a cell that failed: the cells go on, and a failing run names every one that
/// failed, not the first. A cell that panics leaves its scene in no state to go on from, so the
/// scene is dropped and the next cell starts a new one.
///
/// A grid that stops at its first failure says little about a change that breaks several cells,
/// which is what a mutation run (cargo-mutants) has to read to tell which cells catch a change and
/// which catch nothing the others do not; a real break is quicker to fix with all its cells named.
#[derive(Default)]
struct Failures(Vec<String>);

impl Failures {
    /// `f`, or None when it panicked, with the panic's message kept under `name`.
    fn cell<R>(&mut self, name: impl FnOnce() -> String, f: impl FnOnce() -> R) -> Option<R> {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
            Ok(r) => Some(r),
            Err(panic) => {
                let message = panic
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| panic.downcast_ref::<&str>().copied())
                    .unwrap_or("a panic with no message");
                self.0.push(format!("{}: {message}", name()));
                None
            }
        }
    }

    /// Fails, naming every cell that failed.
    fn end(self) {
        assert!(
            self.0.is_empty(),
            "{} cells failed:\n{}",
            self.0.len(),
            self.0.join("\n")
        );
    }
}

fn every_action(place: Place, part: Part) {
    let mut failed = Failures::default();
    if part == Part::World {
        // the place as it is, typed in
        apart(|| {
            failed.cell(
                || format!("{place:?} as entered"),
                || {
                    let mut scene = Scene::new(place);
                    let at = shot(&mut scene.run.w, "as entered");
                    scene.probe(&at, &format!("{place:?} as entered"));
                    scene.close();
                },
            );
        });
    }
    let mut actions = part.actions().into_iter().peekable();
    // one app serves every action that leaves it as it was
    while actions.peek().is_some() {
        apart(|| {
            let mut scene = Scene::new(place);
            for act in actions.by_ref() {
                match failed.cell(|| format!("{place:?}, then {act:?}"), || scene.judge(act)) {
                    Some(true) => {}
                    Some(false) => break,
                    None => return,
                }
            }
            scene.close();
        });
    }
    failed.end();
}

/// By touch a tap on empty space does with the keyboard what it always did: a field on the note
/// and the note keep it, any other field lets it go (a phone has no other way to put it away).
#[gpui::test]
fn a_tap_on_empty_space_keeps_or_drops_the_keyboard_as_before(cx: &mut TestAppContext) {
    let mut run = Run::start_as(cx, Has::Nothing, PHONE, false);
    let w = &mut run.w;
    w.cx.update(|window, _| window.activate_window());
    let blank = point(px(8.), px(500.));
    let tap = |w: &mut Win| {
        w.cx.simulate_click(blank, Modifiers::none());
        asked(&mut w.cx);
        shot(w, "a tap")
    };
    assert_eq!(tap(w).holder, "note", "the note keeps the keyboard");
    select_words(&w.ws, &mut w.cx, "second");
    run.step(Do::Keys("cmd-shift-k"));
    let w = &mut run.w;
    assert_eq!(tap(w).holder, "comment", "a comment keeps the keyboard");
    w.ws.update(&mut w.cx, |ws, cx| {
        ws.open_settings(crate::settings::Page::Shortcuts, cx)
    });
    asked(&mut w.cx);
    focus(w, |ws, cx| ws.settings_filter.focus_handle(cx));
    assert_eq!(shot(w, "the filter").holder, "settings");
    assert_ne!(
        tap(w).holder,
        "settings",
        "a plain field lets the keyboard go"
    );
    run.end();
}

/// A button is a control: by touch it keeps the keyboard where it is, as it does under a mouse.
/// Only the blank space beside a plain field lets it go.
#[gpui::test]
fn a_touch_on_a_button_beside_a_field_keeps_the_keyboard(cx: &mut TestAppContext) {
    use crate::delu_settings::{Provider, ReaderUi};
    let mut run = Run::start_as(cx, Has::Nothing, PHONE, false);
    let w = &mut run.w;
    w.cx.update(|window, _| window.activate_window());
    // the key form of a provider, with its field focused
    let open = |w: &mut Win| {
        w.ws.update(&mut w.cx, |ws, cx| {
            ws.open_settings(crate::settings::Page::Reader, cx)
        });
        asked(&mut w.cx);
        w.cx.update(|_, app| {
            let ui = app.global_mut::<ReaderUi>();
            ui.viewed = Some(Provider::OpenAi);
            ui.editing = true;
            ui.key_provider = Some(Provider::OpenAi);
        });
        w.ws.update(&mut w.cx, |_, cx| cx.notify());
        asked(&mut w.cx);
        focus(w, |_, cx| cx.global::<ReaderUi>().field.focus_handle(cx));
    };
    // whether the field is still drawn, and whether it has the keys
    let field = |w: &mut Win| {
        w.cx.update(|window, cx| {
            let h = cx.global::<ReaderUi>().field.focus_handle(cx);
            (h.is_rendered(window), h.is_focused(window))
        })
    };
    open(w);
    assert_eq!(field(w), (true, true), "the field is open");
    let drawn = w.cx.update(|window, _| window.debug_bounds_all().to_vec());
    let buttons: std::collections::BTreeMap<_, _> = drawn
        .into_iter()
        .filter(|(name, b)| {
            let y = f32::from(b.center().y);
            name.starts_with("reader-")
                && f32::from(b.size.height) <= 80.
                && (40. ..840.).contains(&y)
        })
        .map(|(name, b)| (name, b.center()))
        .collect();
    let mut kept = std::collections::BTreeSet::new();
    for (name, at) in buttons {
        open(w);
        // one scrolled or clipped out of sight cannot be touched
        if !w
            .cx
            .update(|window, _| window.debug_hit(at))
            .contains(&name)
        {
            continue;
        }
        w.cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        w.cx.simulate_click(at, Modifiers::none());
        asked(&mut w.cx);
        let menu =
            w.cx.update(|window, _| crate::design::menu::menu_has_focus(window));
        let (there, has) = field(w);
        // one that puts the form away, or opens a menu, takes the keys with it
        assert!(
            !there || has || menu,
            "{name}: the touch dropped the keyboard"
        );
        if there && has {
            kept.insert(name);
        }
    }
    // the hand-built button the fault was seen on, beside the field it submits
    assert!(kept.contains("reader-paste"), "touched and kept: {kept:?}");
    open(w);
    w.cx.simulate_click(point(px(8.), px(500.)), Modifiers::none());
    asked(&mut w.cx);
    assert_eq!(
        field(w),
        (true, false),
        "blank space beside a plain field lets it go"
    );
    run.end();
}

/// Every menu there is that a place can have open above it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Menus {
    Row,
    FolderRow,
    Library,
    Doc,
    Create,
    Text,
    Block,
    Add,
    TurnInto,
    Align,
    Color,
    More,
    Language,
    Emoji,
    Number,
    Theme,
    Font,
}

impl Menus {
    // Over the note, from whatever has the keys beside it, in three slices (one test each, see
    // [`Part`]): the app's menus, the note's, and the pickers a block hangs.
    const APP: &[Self] = &[
        Self::Row,
        Self::FolderRow,
        Self::Library,
        Self::Doc,
        Self::Create,
    ];
    const NOTE: &[Self] = &[Self::Text, Self::Block, Self::Add];
    const PICKERS: &[Self] = &[Self::Language, Self::Emoji, Self::Number];
    /// The selection bar's, which only the note's selection brings.
    const OF_A_SELECTION: &[Self] = &[Self::TurnInto, Self::Align, Self::Color, Self::More];

    /// ↩ picks what it opens on: a list that lights its current choice, or a field's submit.
    fn enter_picks(self) -> bool {
        matches!(
            self,
            Self::Theme | Self::Font | Self::Language | Self::Emoji
        )
    }
}

/// Every key, on a menu just opened; the arrows last, as they light a row.
const MENU_KEYS: &[&str] = &[
    "enter",
    "space",
    "enter",
    "shift-enter",
    "z",
    "a",
    "d",
    "e",
    "r",
    "backspace",
    "delete",
    "tab",
    "shift-tab",
    "f6",
    "shift-f6",
    "cmd-a",
    "cmd-k",
    "cmd-p",
    "cmd-f",
    "cmd-n",
    "cmd-s",
    "cmd-z",
    "cmd-,",
    "cmd-.",
    "cmd-\\",
    "alt-]",
    "alt-[",
    "cmd-shift-k",
    "left",
    "right",
    "up",
    "down",
    "home",
    "end",
];

/// How a menu is closed without picking from it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shuts {
    Esc,
    /// A press on the top bar, outside every menu.
    Press,
    /// Another window comes to the front, then this one again.
    Away,
}

impl Scene {
    /// The block whose words or kind `pick` says, and a point on its first line.
    fn block(
        &mut self,
        pick: fn(&delu_doc::model::Block) -> bool,
    ) -> Option<(delu_doc::model::BlockId, Point<Pixels>)> {
        let w = &mut self.run.w;
        w.ws.read_with(&w.cx, |ws, cx| {
            let ed = ws.editor.as_ref().expect("editor").read(cx);
            let mut found = None;
            ed.core.doc.for_each_block(|b| {
                if found.is_none() && pick(b) {
                    found = Some(b.id);
                }
            });
            let id = found?;
            // one scrolled out of sight has no place to press
            let at = ed.block_bounds.borrow().get(&id).copied();
            let at = at.map_or_else(Point::default, |b| {
                point(b.left() + px(20.), b.top() + px(8.))
            });
            Some((id, at))
        })
    }

    /// Opens `menu`: by the pointer (its own press where the pointer is what opens it), or with the
    /// keyboard in use, as its row or shortcut does.
    /// False when the place's note has nothing the menu is about.
    fn open_menu(&mut self, menu: Menus, by_keyboard: bool) -> bool {
        use delu_doc::model::BlockKind;
        // the note's second paragraph, or a card note's first
        let para = self
            .block(|b| b.text.text.starts_with("A second"))
            .or_else(|| self.block(|b| matches!(b.kind, BlockKind::Text) && !b.text.is_empty()))
            .expect("a paragraph");
        let code = self.block(|b| matches!(b.kind, BlockKind::Code { .. }));
        let numbered = self.block(|b| matches!(b.kind, BlockKind::Ordered { .. }));
        let callout = self.block(|b| matches!(b.kind, BlockKind::Callout { .. }));
        let folder = self.run.w.ws.read_with(&self.run.w.cx, |ws, _| {
            let folder = ws.entries.iter().find(|e| e.title == "Sub");
            folder.map(|e| e.id.clone())
        });
        if (menu == Menus::Language && code.is_none())
            || (menu == Menus::Number && numbered.is_none())
            || (menu == Menus::Emoji && callout.is_none())
            || (matches!(menu, Menus::FolderRow | Menus::Create) && folder.is_none())
        {
            return false;
        }
        // the callout the emoji picker hangs from is at the note's end: a window tall enough to show it
        if menu == Menus::Emoji {
            draw(&mut self.run.w.cx, &self.run.w.ws, (DESKTOP.0, 2000.));
        }
        if by_keyboard {
            self.run.w.cx.simulate_keystrokes("f13");
        } else if self.place != Place::Rename {
            // (any press would end a one-line rename)
            // a press that means nothing: the pointer was used last
            self.run.w.cx.simulate_mouse_down(
                point(px(700.), px(2.)),
                MouseButton::Middle,
                Modifiers::none(),
            );
        }
        asked(&mut self.run.w.cx);
        let w = &mut self.run.w;
        let right_press = |w: &mut Win, at: Point<Pixels>| {
            w.cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
            w.cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        };
        let note_row = w.ws.read_with(&w.cx, |ws, _| {
            let id = ws.current.as_ref()?;
            ws.title_labels.borrow().get(id).map(|l| l.0.center())
        });
        match menu {
            Menus::Row if !by_keyboard => right_press(w, note_row.expect("the note's row")),
            Menus::Text if !by_keyboard => right_press(w, para.1),
            _ => {
                let ws = w.ws.clone();
                w.cx.update(|window, cx| {
                    ws.update(cx, |ws, cx| {
                        let at = point(px(300.), px(300.));
                        let note = ws.current.clone();
                        let row = |id: Option<String>| crate::app::RowMenu {
                            id: id.expect("listed"),
                            pos: at,
                            corner: gpui::Anchor::TopLeft,
                            sub: false,
                            batch: false,
                            from: None,
                        };
                        use crate::editor::view::{CtxKind, Menu};
                        let editor = ws.editor.clone().expect("editor");
                        match menu {
                            Menus::Row => ws.row_menu = Some(row(note)),
                            Menus::FolderRow => ws.row_menu = Some(row(folder.clone())),
                            Menus::Library => ws.shell.lib_open = true,
                            Menus::Doc => ws.doc_menu = true,
                            Menus::Create => ws.set_create_menu(
                                Some((folder.clone(), at, "create-folder".into())),
                                cx,
                            ),
                            Menus::Theme => {
                                ws.theme_menu = Some(crate::settings::prefs().theme_id())
                            }
                            Menus::Font => {
                                ws.toggle_font_menu(crate::settings::FontTarget::Ui, window, cx)
                            }
                            _ => editor.update(cx, |e, cx| {
                                match menu {
                                    Menus::Text => {
                                        e.menu = Some(Menu::Ctx {
                                            pos: point(px(200.), px(200.)),
                                            kind: CtxKind::Selection,
                                            sub: None,
                                        })
                                    }
                                    Menus::Block => e.open_block_menu(para.0, false, cx),
                                    Menus::Add => e.open_block_menu(para.0, true, cx),
                                    Menus::TurnInto => {
                                        // the bar's "Aa" group, which its dropdowns hang from
                                        e.tb_format = true;
                                        e.tb_format_block = Some(e.core.ordered().0.block);
                                        e.menu = Some(Menu::TurnInto)
                                    }
                                    Menus::Align | Menus::Color | Menus::More => {
                                        e.tb_format = true;
                                        e.tb_format_block = Some(e.core.ordered().0.block);
                                        e.menu = Some(match menu {
                                            Menus::Align => Menu::Align,
                                            Menus::Color => Menu::Color,
                                            _ => Menu::TbMore,
                                        })
                                    }
                                    Menus::Language => e.open_lang_menu(code.expect("code").0, cx),
                                    Menus::Emoji => e.toggle_emoji_picker(
                                        crate::editor::EmojiTarget::Callout(
                                            callout.expect("a callout").0,
                                        ),
                                        cx,
                                    ),
                                    Menus::Number => {
                                        e.menu = Some(Menu::OrderedNumber {
                                            block: numbered.expect("a list").0,
                                            pos: point(px(200.), px(300.)),
                                            edit: false,
                                            depth: 0,
                                        })
                                    }
                                    _ => unreachable!("not one of the note's"),
                                }
                                cx.notify();
                            }),
                        }
                        cx.notify();
                    })
                });
            }
        }
        asked(&mut self.run.w.cx);
        true
    }

    /// `menu` over whatever has the keys: every key is the menu's and changes nothing anyone wrote,
    /// and closing it gives the keys back to where they were.
    fn under_a_menu(&mut self, menu: Menus, by_keyboard: bool, shuts: Shuts) {
        let how = if by_keyboard { "keyboard" } else { "pointer" };
        let what = format!("{:?}, {menu:?} by {how}, shut by {shuts:?}", self.place);
        let before = shot(&mut self.run.w, &what);
        if !self.open_menu(menu, by_keyboard) {
            return;
        }
        let owns = |w: &mut Win| {
            w.cx.update(|window, _| crate::design::menu::menu_has_focus(window))
        };
        assert!(
            owns(&mut self.run.w),
            "{what}: the menu has not got the keys"
        );
        let open = shot(&mut self.run.w, &what);
        // a picker's own field is the one thing typed in
        let theirs = |s: &Shot| {
            let mut t = s.texts.clone();
            for own in ["language", "emoji", "number", "font"] {
                t.remove(own);
            }
            t
        };
        let keys = if shuts == Shuts::Esc { MENU_KEYS } else { &[] };
        for key in keys {
            // a row the keyboard lit is picked by ↩ and space: that is the person's own pick
            let picks = matches!(*key, "enter" | "space" | "shift-enter");
            if picks && (by_keyboard || menu.enter_picks()) {
                continue;
            }
            self.run.w.cx.simulate_keystrokes(key);
            asked(&mut self.run.w.cx);
            let now = shot(&mut self.run.w, &what);
            assert_eq!(
                theirs(&now),
                theirs(&open),
                "{what}: {key} reached behind the menu"
            );
            if !owns(&mut self.run.w) {
                // ↩ with nothing lit, and ← → past a list's edge, shut it: then as after Esc
                assert!(
                    matches!(*key, "enter" | "space" | "left" | "right"),
                    "{what}: {key} took the keys from the menu: {now:?}"
                );
                break;
            }
        }
        match shuts {
            // a submenu shuts first
            Shuts::Esc => {
                for _ in 0..3 {
                    if owns(&mut self.run.w) {
                        self.run.w.cx.simulate_keystrokes("escape");
                        asked(&mut self.run.w.cx);
                    }
                }
            }
            Shuts::Press => {
                let w = &mut self.run.w;
                w.cx.simulate_click(point(px(700.), px(2.)), Modifiers::none());
                asked(&mut w.cx);
            }
            Shuts::Away => {
                let w = &mut self.run.w;
                w.cx.deactivate_window();
                asked(&mut w.cx);
                w.cx.update(|window, _| window.activate_window());
                asked(&mut w.cx);
            }
        }
        assert!(!owns(&mut self.run.w), "{what}: the menu is still open");
        let after = shot(&mut self.run.w, &what);
        assert_eq!(
            after.holder, before.holder,
            "{what}: the keys did not come back"
        );
        assert_eq!(
            theirs(&after),
            theirs(&open),
            "{what}: closing changed what was written"
        );
        self.probe(&after, &what);
    }
}

/// Each menu from `place`, by the pointer and by the keyboard, one app for all while it holds.
fn menus_over(place: Place, menus: &'static [Menus]) {
    let mut failed = Failures::default();
    apart(|| {
        for menu in menus {
            for (by_keyboard, shuts) in [
                (false, Shuts::Esc),
                (true, Shuts::Esc),
                (false, Shuts::Press),
                (false, Shuts::Away),
            ] {
                // a press outside a one-line rename ends it, whatever else it closes
                if place == Place::Rename && shuts == Shuts::Press {
                    continue;
                }
                // the other ways of closing differ by what the keys go back to: the note, a
                // field drawn only while it is typed in, a comment, a field laid out early
                let other_ways = matches!(
                    place,
                    Place::Body | Place::Caption | Place::NewComment | Place::Rename
                );
                if shuts != Shuts::Esc && !other_ways {
                    continue;
                }
                // a right press is outside a one-line rename, which it ends (no menu over it then)
                if place == Place::Rename
                    && !by_keyboard
                    && matches!(menu, Menus::Row | Menus::Text)
                {
                    continue;
                }
                failed.cell(
                    || format!("{place:?}, {menu:?}, by keyboard {by_keyboard}, shut by {shuts:?}"),
                    || {
                        let mut scene = Scene::new(place);
                        if place == Place::Settings {
                            let w = &mut scene.run.w;
                            w.ws.update(&mut w.cx, |ws, cx| {
                                ws.open_settings(crate::settings::Page::Appearance, cx)
                            });
                            asked(&mut w.cx);
                        }
                        scene.under_a_menu(*menu, by_keyboard, shuts);
                        scene.close();
                    },
                );
            }
        }
    });
    failed.end();
}

/// The menus over a place that holds the note's words or a field beside it: one module per place, one
/// test per kind of menu.
///
/// One module per focus handle, not per place: what a menu takes the keys from and gives them back to
/// is the handle that had them (`design::focus::borrow`, `give_back`, `restore`), so a place that
/// shares its handle with another is the same menu cell. The title, a table cell and a code block
/// are the note's one editor handle (the body stands for them), and an older comment is the new
/// comment's `note_field`. Their presses, keys and world events stay below, one set per place. Cut
/// in the commit of proposal 11 (the keyboard-focus rule is GPUI's focus, not a function of ours, so
/// the grid is cut where two cells run the same code): 119 tests of the rule grid took 1569 test-seconds,
/// these four modules 282 of them.
macro_rules! over_a_note {
    ($($name:ident: $place:ident,)*) => {$(
        mod $name {
            use super::*;

            #[test]
            fn the_apps_menus() {
                menus_over(Place::$place, Menus::APP);
            }

            #[test]
            fn the_notes_menus() {
                menus_over(Place::$place, Menus::NOTE);
            }

            #[test]
            fn the_pickers() {
                menus_over(Place::$place, Menus::PICKERS);
            }
        }
    )*};
}

over_a_note! {
    menus_over_the_body: Body,
    menus_over_a_caption: Caption,
    menus_over_a_new_comment: NewComment,
    menus_over_a_reply: Reply,
    menus_over_find: Find,
    menus_over_a_rename: Rename,
}

#[test]
fn menus_of_a_selection() {
    menus_over(Place::Body, Menus::OF_A_SELECTION);
}

#[test]
fn menus_of_settings() {
    menus_over(Place::Settings, &[Menus::Font, Menus::Theme]);
}

/// Every place: one module, one test per slice of its grid (the presses by band, the keys, the world).
macro_rules! places {
    ($($name:ident: $place:ident,)*) => {$(
        mod $name {
            use super::*;

            #[test]
            fn presses_at_the_top() {
                every_action(Place::$place, Part::Presses(0));
            }

            #[test]
            fn presses_in_the_middle() {
                every_action(Place::$place, Part::Presses(1));
            }

            #[test]
            fn presses_at_the_bottom() {
                every_action(Place::$place, Part::Presses(2));
            }

            #[test]
            fn keys() {
                every_action(Place::$place, Part::Keys);
            }

            #[test]
            fn the_world() {
                every_action(Place::$place, Part::World);
            }
        }
    )*};
}

places! {
    from_the_body: Body,
    from_the_title: Title,
    from_a_table_cell: Cell,
    from_a_code_block: Code,
    from_a_caption: Caption,
    from_a_new_comment: NewComment,
    from_an_older_comment: OwnComment,
    from_a_reply: Reply,
    from_a_card: Card,
    from_a_detached_entry: Entry,
    from_find: Find,
    from_the_palette: Palette,
    from_the_sidebar: Sidebar,
    from_a_folder_page: FolderPage,
    from_settings: Settings,
    from_the_shortcuts_filter: Shortcuts,
    from_a_rename: Rename,
}
