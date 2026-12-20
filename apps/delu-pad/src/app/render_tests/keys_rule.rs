//! The rule of the keys: the next letter goes where the caret is drawn, and replaces only a
//! selection the person sees as active in the place that has the keys. Every place that can hold
//! the keys is entered and probed; the few presses and menus the mutation run of
//! docs/development/key-grid-mutation.md showed to be needed come on top (see [`kept`]).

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

/// What the grid does in a place after entering it: a press at a window point.
#[derive(Clone, Copy, Debug)]
struct Press(f32, f32);

/// A menu a place can have open above it, as far as the grid still opens one.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Menus {
    /// The document's menu, an app menu: it borrows the keys and gives them back.
    Doc,
    /// The "+" menu of a block, a note menu.
    Add,
}

/// What the grid keeps of a place beyond entering it and a probe of the next letter.
struct Kept {
    presses: &'static [Press],
    menus: &'static [Menus],
}

/// The cells that stay, from the mutation run of docs/development/key-grid-mutation.md. The grid
/// pressed 63 points, 33 keys, 9 world events and 11 menus in 17 places, and a cell stays only where
/// a mutant needs it: the smallest set that fails every mutant the whole grid failed (24 of 52).
///
/// - Entering a place (every place, below) fails the mutants of the Tab filter, `typing_in`, the
///   dialog trap and the places' own setup.
/// - A press beside a caption's field: `typing`.
/// - A press on blank space beside the shortcuts filter: `HoldsFocus::holds_blank`, which lets a
///   touch on a blank space beside a field drop the keyboard.
/// - The document's menu and the block's "+" menu over a caption, shut with Esc after every key:
///   the menus' borrow of the keys (`borrow`, `give_back`, `took`, `restore`), `menu_has_focus` and
///   `menu_key`'s Escape arm.
fn kept(place: Place) -> Kept {
    match place {
        Place::Caption => Kept {
            presses: &[Press(300., 560.)],
            menus: &[Menus::Doc, Menus::Add],
        },
        Place::Shortcuts => Kept {
            presses: &[Press(300., 560.)],
            menus: &[],
        },
        _ => Kept {
            presses: &[],
            menus: &[],
        },
    }
}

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
                _held: Held::new(),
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
        let mut scene = Self {
            app,
            run,
            place,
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

    /// A press at a window point, a second after the last (past the double click's time).
    fn press(&mut self, Press(x, y): Press) {
        let run = &mut self.run;
        run.w
            .cx
            .executor()
            .advance_clock(std::time::Duration::from_secs(1));
        asked(&mut run.w.cx);
        run.press_at(point(px(x), px(y)));
        // the window is this one again
        run.w.cx.update(|window, _| window.activate_window());
        run.frame();
        asked(&mut run.w.cx);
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

    /// One press from the place, judged. True when the scene can be used again.
    fn judge(&mut self, press: Press) -> bool {
        let Press(x, y) = press;
        let what = format!("{:?}, then {press:?}", self.place);
        let before = shot(&mut self.run.w, &what);
        self.press(press);
        let after = shot(&mut self.run.w, &what);
        if after == before {
            return true;
        }
        let what = format!("{what}: {} to {}", before.holder, after.holder);
        let moved = before.holder != after.holder;
        // a press moves the keys to what was pressed, or by opening or closing something;
        // the design's two named rules are the sidebar's keys and the one-line rename
        let into_note = after.holder == "note"
            && y > 40.
            && ((self.column.0..self.column.1).contains(&x)
                || !before.typed_in()
                || before.holder == "rename");
        let takes =
            after.holder != "note" && after.holder != "window" && after.holder != "elsewhere";
        assert!(
            !moved || before.open != after.open || into_note || takes,
            "{what}: a press on what takes no keys moved them: {before:?} {after:?}"
        );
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

/// A place: entered and probed, then its kept presses (one app serves every press that leaves it as
/// it was), then its kept menus (an app each).
fn every_action(place: Place) {
    let mut failed = Failures::default();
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
    let kept = kept(place);
    let mut presses = kept.presses.iter().copied().peekable();
    while presses.peek().is_some() {
        apart(|| {
            let mut scene = Scene::new(place);
            for press in presses.by_ref() {
                match failed.cell(
                    || format!("{place:?}, then {press:?}"),
                    || scene.judge(press),
                ) {
                    Some(true) => {}
                    Some(false) => break,
                    None => return,
                }
            }
            scene.close();
        });
    }
    apart(|| {
        for menu in kept.menus {
            failed.cell(
                || format!("{place:?}, {menu:?}"),
                || {
                    let mut scene = Scene::new(place);
                    scene.under_a_menu(*menu);
                    scene.close();
                },
            );
        }
    });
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

    /// Opens `menu` by the pointer: the keyboard has not been used since a press that means nothing.
    fn open_menu(&mut self, menu: Menus) {
        use delu_doc::model::BlockKind;
        // the note's second paragraph, or a card note's first
        let para = self
            .block(|b| b.text.text.starts_with("A second"))
            .or_else(|| self.block(|b| matches!(b.kind, BlockKind::Text) && !b.text.is_empty()))
            .expect("a paragraph");
        // (any press would end a one-line rename)
        if self.place != Place::Rename {
            // a press that means nothing: the pointer was used last
            self.run.w.cx.simulate_mouse_down(
                point(px(700.), px(2.)),
                MouseButton::Middle,
                Modifiers::none(),
            );
        }
        asked(&mut self.run.w.cx);
        let w = &mut self.run.w;
        let ws = w.ws.clone();
        w.cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                match menu {
                    Menus::Doc => ws.doc_menu = true,
                    Menus::Add => {
                        let editor = ws.editor.clone().expect("editor");
                        editor.update(cx, |e, cx| {
                            e.open_block_menu(para.0, true, cx);
                            cx.notify();
                        });
                    }
                }
                cx.notify();
            })
        });
        asked(&mut self.run.w.cx);
    }

    /// `menu` over whatever has the keys: every key is the menu's and changes nothing anyone wrote,
    /// and closing it with Esc gives the keys back to where they were.
    fn under_a_menu(&mut self, menu: Menus) {
        let what = format!("{:?}, {menu:?}", self.place);
        let before = shot(&mut self.run.w, &what);
        self.open_menu(menu);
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
        for key in MENU_KEYS {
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
        // a submenu shuts first
        for _ in 0..3 {
            if owns(&mut self.run.w) {
                self.run.w.cx.simulate_keystrokes("escape");
                asked(&mut self.run.w.cx);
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

/// Every place: one test that enters it, probes it and runs the cells kept for it (see [`kept`]).
macro_rules! places {
    ($($name:ident: $place:ident,)*) => {$(
        #[test]
        fn $name() {
            every_action(Place::$place);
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
