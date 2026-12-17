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

const RICH: &str = "# Parking\n\nEveryone always loves this parking quota and nobody disagrees with it at all.\n\n| a | b |\n| - | - |\n| cell one | two |\n\n```\nlet x = 1;\n```\n\n![cap](missing.png)\n\nA second paragraph to type in.\n";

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
/// column and the window's edges are all on it.
const XS: &[f32] = &[8., 130., 300., 420., 700., 1000., 1130., 1250., 1432.];
const YS: &[f32] = &[8., 60., 130., 200., 400., 560., 890.];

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
                run.w
                    .cx
                    .update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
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

    fn close(mut self) {
        self.run
            .w
            .cx
            .update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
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
            // the row menu takes the sidebar's keys, never those of what is typed in (a press on
            // the menu ends a one-line rename first, which takes its field away)
            Act::RowMenuWindow => assert!(
                !moved
                    || (after.holder == "window"
                        && (!before.typed_in() || !after.texts.contains_key(&before.holder))),
                "{what}: the row menu took the keys"
            ),
            _ => {
                // the world, a save or a change of shape moves no keys, unless the place they
                // were in left the screen with it
                let reshaped = matches!(act, Act::FocusMode | Act::Narrow | Act::Phone);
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
                crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
                f();
            })
            .expect("a thread");
        if let Err(panic) = run.join() {
            std::panic::resume_unwind(panic);
        }
    });
}

fn every_action(place: Place) {
    // the place as it is, typed in
    apart(move || {
        let mut scene = Scene::new(place);
        let at = shot(&mut scene.run.w, "as entered");
        scene.probe(&at, &format!("{place:?} as entered"));
        scene.close();
    });
    let presses = YS
        .iter()
        .flat_map(|y| XS.iter().map(move |x| Act::Press(*x, *y)));
    let mut actions = presses
        .chain(KEYS.iter().map(|k| Act::Keys(k)))
        .chain(WORLD.iter().copied())
        .collect::<Vec<_>>()
        .into_iter()
        .peekable();
    // one app serves every action that leaves it as it was
    while actions.peek().is_some() {
        apart(|| {
            let mut scene = Scene::new(place);
            for act in actions.by_ref() {
                if !scene.judge(act) {
                    break;
                }
            }
            scene.close();
        });
    }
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
