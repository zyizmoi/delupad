//! Every screen, sheet, menu, dialog, popover, toast and empty state, each opened the way the
//! app opens it. A new popover or dialog fails `every_popover_and_dialog_has_a_scene` until it
//! is listed here; a new settings page, confirm, note menu, submenu, main view or welcome screen
//! fails to compile until it has a line.

use super::super::{
    block_with_text, draw, draw_graph_until_ready, draw_until_graph_built, seed_comments,
    select_words,
};
use super::{Library, On, Scene};
use crate::app::{Confirm, RowMenu, View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::delu_shell::Quick;
use crate::design::{Toast, ToastTone};
use crate::docmenu::DocSub;
use crate::editor::view::{BlockSub, CtxKind, CtxSub, Editor, Menu};
use crate::settings::{FontTarget, Page};
use crate::store::EntryKey;
use gpui::{Context, Entity, VisualTestContext, Window, point, px};

/// The writer's own words in the test library, long ones: a text holding any of these may be
/// shortened or broken across lines, the app's own words may not. The temporary library's path
/// is the writer's too.
pub(super) const THEIRS: &[&str] = &[
    "municipal",
    "Municipal",
    "Parking",
    "Appendix",
    "delu-voice-test",
    "example.com",
];

/// A file that is not UTF-8, by its name.
pub(super) const REFUSED: &str = "Municipal ledger exported in Latin-1.md";

pub(super) const MENUS_TITLE: &str = "Municipal menus";

/// What the note's menus open on, short enough that a phone shows all of it at once.
pub(super) const MENUS_NOTE: &str = r#"<title>Municipal menus</title>
<callout emoji="💡" background-color="light-orange" border-color="orange"><p>Check.</p></callout>
<p>Cities copy the same parking quota.</p>
<p>A formula <latex>E=mc^2</latex> and <button action="OpenLink" src="https://example.com">Open</button></p>
<ol><li>One</li></ol>
<pre lang="rust"><code>let spaces = 1200;</code></pre>"#;

pub(super) const TITLE: &str =
    "A much longer argument about the municipal parking quota that every city copies";
pub(super) const FOLDER: &str = "Long-running municipal transport research and its appendices";

/// Every kind of block a note can hold, with long words in the narrow places.
pub(super) const NOTE: &str = r#"<title>A much longer argument about the municipal parking quota that every city copies</title>
<h1 seq="auto">Why the municipal quota keeps being copied from one city to the next</h1>
<p>Cities copy the same parking quota from each other and nobody checks the numbers. <b>Bold</b>, <em>italic</em>, <a href="https://example.com/a/very/long/path/to/the/study">the city's study</a> and <code>code</code>.</p>
<ul><li>First point<ul><li>Nested point</li></ul></li></ul>
<ol><li>One</li><li>Two</li></ol>
<checkbox done="false">Check the municipal figures against the census</checkbox>
<blockquote><p>A quoted line about municipal parking.</p></blockquote>
<pre lang="rust" caption="Example"><code>fn quota(spaces: u32) -> u32 { spaces }</code></pre>
<p>A formula <latex>E=mc^2</latex>, a button <button action="OpenLink" src="https://example.com">Open the study</button> and a reminder <time expire-time="1761200000000" notify-time="1761199700000" should-notify="false">x</time>.</p>
<callout emoji="💡" background-color="light-orange" border-color="orange"><p>Worth checking.</p></callout>
<table><colgroup><col width="160"/><col width="120"/><col width="120"/></colgroup><thead><tr><th><p>City</p></th><th><p>Spaces</p></th><th><p>Year</p></th></tr></thead><tbody><tr><td><p>Municipal north</p></td><td><p>1200</p></td><td><p>2019</p></td></tr></tbody></table>
<countdown duration="60000" start-time="0" notify="false" color="blue" timing="false"/>
<p>The end.</p>"#;

type Ws = Entity<Workspace>;

fn on_ws<R>(
    ws: &Ws,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
) -> R {
    ws.update_in(cx, |w, window, cx| {
        let out = f(w, window, cx);
        cx.notify();
        out
    })
}

fn on_editor<R>(
    ws: &Ws,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Editor, &mut Window, &mut Context<Editor>) -> R,
) -> R {
    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    editor.update_in(cx, |e, window, cx| {
        let out = f(e, window, cx);
        cx.notify();
        out
    })
}

fn current(ws: &Ws, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"))
}

fn folder(ws: &Ws, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == FOLDER)
            .map(|e| e.id.clone())
            .expect("the folder is listed")
    })
}

fn row_menu(row: EntryKey, sub: bool, batch: bool) -> RowMenu {
    RowMenu {
        top: row.folder().to_string(),
        id: row.id().to_string(),
        pos: point(px(40.), px(160.)),
        corner: gpui::Anchor::TopLeft,
        sub,
        batch,
        from: None,
    }
}

/// Opens a note menu where the app would, over the block that holds `words`.
fn note_menu(
    ws: &Ws,
    cx: &mut VisualTestContext,
    words: &str,
    make: impl FnOnce(delu_doc::model::BlockId) -> Menu,
) {
    let block = block_with_text(ws, cx, words);
    on_editor(ws, cx, |e, _, _| e.menu = Some(make(block)));
}

/// The offset of the first inline object in the block that holds `words`.
fn object_at(
    ws: &Ws,
    cx: &mut VisualTestContext,
    words: &str,
    nth: usize,
) -> (delu_doc::model::BlockId, usize) {
    let block = block_with_text(ws, cx, words);
    let offset = on_editor(ws, cx, |e, _, _| {
        e.core
            .text_of(block)
            .and_then(|t| {
                t.text
                    .char_indices()
                    .filter(|(_, c)| *c == '\u{fffc}')
                    .nth(nth)
            })
            .map(|(at, _)| at)
            .expect("the block has the object")
    });
    (block, offset)
}

/// A block that is not text: the table, the code.
fn block_of(
    ws: &Ws,
    cx: &mut VisualTestContext,
    is: fn(&delu_doc::model::BlockKind) -> bool,
) -> delu_doc::model::BlockId {
    on_editor(ws, cx, |e, _, _| {
        let mut found = None;
        e.core.doc.for_each_block(|b| {
            if found.is_none() && is(&b.kind) {
                found = Some(b.id);
            }
        });
        found.expect("the note has the block")
    })
}

fn ctx_menu(ws: &Ws, cx: &mut VisualTestContext, kind: CtxKind, sub: Option<CtxSub>) {
    on_editor(ws, cx, |e, _, _| {
        e.menu = Some(Menu::Ctx {
            pos: point(px(40.), px(120.)),
            kind,
            sub,
        });
    });
}

/// One sample of each note menu, held to the enum by a match with no catch-all.
pub(super) fn note_menus() -> Vec<Scene> {
    let _every = |m: &Menu| match m {
        Menu::Add { .. }
        | Menu::Ctx { .. }
        | Menu::Block { .. }
        | Menu::TurnInto
        | Menu::OrderedNumber { .. }
        | Menu::Align
        | Menu::Color
        | Menu::Link { .. }
        | Menu::TbMore
        | Menu::Lang { .. }
        | Menu::CalloutColor { .. }
        | Menu::Emoji { .. }
        | Menu::CellBg
        | Menu::Equation { .. }
        | Menu::Button { .. }
        | Menu::Reminder { .. }
        | Menu::Clash { .. } => (),
    };
    const PARA: &str = "Cities copy";
    const OBJECTS: &str = "A formula";
    let menu = |name: &str, show: fn(&Ws, &mut VisualTestContext)| {
        Scene::new(format!("note menu: {name}"), move |ws, cx, _| show(ws, cx))
            .library(Library::Menus)
            .prose()
    };
    vec![
        menu("add", |ws, cx| {
            note_menu(ws, cx, PARA, |block| Menu::Add { block, selected: 0 })
        }),
        menu("right-click, selection", |ws, cx| {
            select_words(ws, cx, "parking quota");
            ctx_menu(ws, cx, CtxKind::Selection, Some(CtxSub::Turn));
        })
        .covers(&["ctx-menu"]),
        menu("right-click, caret", |ws, cx| {
            ctx_menu(ws, cx, CtxKind::Caret, Some(CtxSub::Insert))
        })
        .covers(&["ctx-menu"]),
        menu("block", |ws, cx| {
            note_menu(ws, cx, PARA, |block| Menu::Block { block, sub: None })
        })
        .covers(&["block-menu"]),
        menu("block, indent", |ws, cx| {
            note_menu(ws, cx, PARA, |block| Menu::Block {
                block,
                sub: Some(BlockSub::Indent),
            })
        })
        .covers(&["bm-indent-sub"]),
        menu("turn into", |ws, cx| {
            select_words(ws, cx, "parking quota");
            on_editor(ws, cx, |e, _, _| e.menu = Some(Menu::TurnInto));
        })
        .on(On::Desktop)
        .covers(&["tb-turn-menu"]),
        menu("align", |ws, cx| {
            select_words(ws, cx, "parking quota");
            on_editor(ws, cx, |e, _, _| e.menu = Some(Menu::Align));
        })
        .on(On::Desktop)
        .covers(&["tb-align-menu"]),
        menu("colour", |ws, cx| {
            select_words(ws, cx, "parking quota");
            on_editor(ws, cx, |e, _, _| e.menu = Some(Menu::Color));
        })
        .on(On::Desktop)
        .covers(&["color-panel"]),
        menu("more", |ws, cx| {
            select_words(ws, cx, "parking quota");
            on_editor(ws, cx, |e, _, _| e.menu = Some(Menu::TbMore));
        })
        .on(On::Desktop)
        .covers(&["tb-more-menu"]),
        menu("list number", |ws, cx| {
            note_menu(ws, cx, "One", |block| Menu::OrderedNumber {
                block,
                pos: point(px(40.), px(160.)),
                edit: false,
                depth: 0,
            })
        })
        .covers(&["ordered-number-menu"]),
        Scene::new("note menu: link to a website", |ws, cx, _| {
            let block = block_with_text(ws, cx, PARA);
            on_editor(ws, cx, |e, window, cx| {
                e.open_link_panel(block, 0..0, false, window, cx);
            });
        })
        .library(Library::Menus)
        .keyboard()
        .covers(&["link-panel"]),
        Scene::new("note menu: link a selection", |ws, cx, _| {
            let block = block_with_text(ws, cx, PARA);
            on_editor(ws, cx, |e, window, cx| {
                e.open_link_panel(block, 0..6, true, window, cx);
            });
        })
        .library(Library::Menus)
        .keyboard()
        .covers(&["link-panel"]),
        menu("code language", |ws, cx| {
            let block = block_of(ws, cx, |k| {
                matches!(k, delu_doc::model::BlockKind::Code { .. })
            });
            on_editor(ws, cx, |e, _, _| {
                e.menu = Some(Menu::Lang { block, selected: 0 })
            });
        })
        .covers(&["lang-menu"]),
        menu("callout colour", |ws, cx| {
            let block = block_of(ws, cx, |k| {
                matches!(k, delu_doc::model::BlockKind::Callout { .. })
            });
            on_editor(ws, cx, |e, _, _| {
                e.menu = Some(Menu::CalloutColor {
                    block,
                    section: 0,
                    opened: crate::design::menu::Opened::Press,
                });
            });
        })
        .covers(&["callout-panel"]),
        menu("emoji", |ws, cx| {
            let block = block_of(ws, cx, |k| {
                matches!(k, delu_doc::model::BlockKind::Callout { .. })
            });
            on_editor(ws, cx, |e, _, cx| {
                if e.menu.is_none() {
                    e.toggle_emoji_picker(crate::editor::EmojiTarget::Callout(block), cx);
                }
            });
        })
        .keyboard()
        .covers(&["emoji-picker"]),
        menu("formula", |ws, cx| {
            let (block, offset) = object_at(ws, cx, OBJECTS, 0);
            on_editor(ws, cx, |e, window, cx| {
                e.open_equation_editor(delu_doc::editor::core::Pos::new(block, offset), window, cx);
            });
        })
        .keyboard()
        .covers(&["equation-editor"]),
        menu("button settings", |ws, cx| {
            let (block, offset) = object_at(ws, cx, OBJECTS, 1);
            on_editor(ws, cx, |e, window, cx| {
                e.open_button_panel(delu_doc::editor::core::Pos::new(block, offset), window, cx);
            });
        })
        .covers(&["btn-panel"]),
        menu("find", |ws, cx| {
            on_editor(ws, cx, |e, window, cx| e.open_find(true, window, cx));
        })
        .keyboard()
        .covers(&["find-box"]),
    ]
}

/// One sample of each confirm dialog: a new variant does not compile here without its sample.
fn confirms() -> Vec<Scene> {
    macro_rules! every {
        ($($pattern:pat => $sample:expr),+ $(,)?) => {{
            let _every = |c: &Confirm| match c { $($pattern => ()),+ };
            vec![$((stringify!($pattern), $sample as fn(EntryKey) -> Confirm)),+]
        }};
    }
    use delu_doc::markdown::Loss;
    use delu_doc::shown::Survey;
    let samples = every![
        Confirm::Delete { .. } => |row| Confirm::Delete { rows: vec![row], batch: false },
        Confirm::Restore(_) => Confirm::Restore,
        Confirm::Purge(_) => Confirm::Purge,
        Confirm::EmptyTrash => |_| Confirm::EmptyTrash,
        Confirm::RemoveUnused(_) => |_| Confirm::RemoveUnused(vec![
            ("municipal-parking-study-with-a-very-long-file-name.pdf".into(), 1 << 30),
            ("photo.png".into(), 2048),
        ]),
        Confirm::SaveFailed => |_| Confirm::SaveFailed,
        Confirm::CommentSaveFailed => |_| Confirm::CommentSaveFailed,
        Confirm::Migrate(_) => |_| Confirm::Migrate(crate::store::ConsentReason::Restored),
        Confirm::RemoveFolder(_, _) => |_| Confirm::RemoveFolder("k".into(), super::scenes::FOLDER.into()),
        Confirm::Convert { .. } => |row| Confirm::Convert {
            row,
            markdown: true,
            losses: vec![Loss::IconCover, Loss::Colors, Loss::Align, Loss::Grid, Loss::Table, Loss::Objects],
        },
        Confirm::AddFolder(_) => |_| Confirm::AddFolder(vec![
            (std::path::PathBuf::from("/home/writer/municipal-code-project"), Survey::Project),
            (std::path::PathBuf::from("/home/writer/municipal-archive"), Survey::Big),
        ]),
        Confirm::RemoveData(_) => |_| Confirm::RemoveData(crate::remove_data::Ask::new(
            crate::remove_data::Plan {
                note_folders: vec!["/home/writer/municipal-notes".into()],
                data_dirs: vec!["/home/writer/.local/share/delupad".into()],
                recovery_copies: 3,
                sidecar_dirs: vec!["/home/writer/municipal-notes/.delu".into()],
                kept_inside: vec![],
            },
        )),
        Confirm::RemoveShareServer { .. } => |_| Confirm::RemoveShareServer {
            live: 12,
            unreachable: true,
            asked: vec![],
        },
        Confirm::StopAllLinks => |_| Confirm::StopAllLinks,
        Confirm::ResetSharing => |_| Confirm::ResetSharing,
    ];
    samples
        .into_iter()
        .map(|(pattern, sample)| {
            let name = pattern
                .trim_start_matches("Confirm :: ")
                .trim_start_matches("Confirm::")
                .split([' ', '(', '{'])
                .next()
                .unwrap_or(pattern);
            Scene::new(format!("confirm: {name}"), move |ws, cx, _| {
                let id = current(ws, cx);
                on_ws(ws, cx, |w, _, _| w.confirm = Some(sample(w.store.key(&id))));
            })
            .root("dialog-card")
            .covers(&["confirm-dialog"])
        })
        .collect()
}

fn settings_pages() -> Vec<Scene> {
    // no catch-all: a new page does not compile until it is named here and in `pages`
    let name = |page: Page| match page {
        Page::General => "General",
        Page::Appearance => "Appearance",
        Page::Reader => "Delu AI",
        Page::Sync => "Sync",
        Page::Sharing => "Sharing",
        #[cfg(feature = "voice")]
        Page::Voice => "Voice",
        Page::Shortcuts => "Shortcuts",
        #[cfg(feature = "perf-hud")]
        Page::Developer => "Developer",
        Page::About => "About",
    };
    let pages = crate::settings::NAV
        .iter()
        .flatten()
        .copied()
        .chain([Page::About]);
    pages
        .map(|page| {
            Scene::new(format!("settings: {}", name(page)), move |ws, cx, _| {
                on_ws(ws, cx, |w, _, cx| w.open_settings(page, cx));
            })
        })
        .collect()
}

pub(super) fn settings() -> Vec<Scene> {
    let appearance = |ws: &Ws, cx: &mut VisualTestContext, size| {
        on_ws(ws, cx, |w, _, cx| w.open_settings(Page::Appearance, cx));
        draw(cx, ws, size);
    };
    let mut all = settings_pages();
    all.extend([
        Scene::new("menu: theme", move |ws, cx, size| {
            appearance(ws, cx, size);
            on_ws(ws, cx, |w, _, _| {
                w.theme_menu = Some(crate::settings::prefs().theme_id());
            });
        })
        .covers(&["theme-menu"]),
        Scene::new("menu: interface font", move |ws, cx, size| {
            appearance(ws, cx, size);
            on_ws(ws, cx, |w, window, cx| {
                if w.font_menu.is_none() {
                    w.toggle_font_menu(FontTarget::Ui, window, cx);
                }
            });
        })
        .keyboard()
        .covers(&["font-menu"]),
        Scene::new("menu: search engine", |ws, cx, size| {
            on_ws(ws, cx, |w, _, cx| w.open_settings(Page::General, cx));
            draw(cx, ws, size);
            let at = ws.read_with(cx, |w, _| {
                w.pref_anchors
                    .borrow()
                    .get("search-engine")
                    .map(|b| b.center())
            });
            if let Some(at) = at {
                cx.simulate_click(at, gpui::Modifiers::none());
            }
        })
        .on(On::Wide)
        .covers(&["pref-menu"]),
        Scene::new("dialog: network guide", |ws, cx, _| {
            on_ws(ws, cx, |w, window, cx| {
                w.open_settings(Page::Reader, cx);
                w.open_network_guide(window, cx);
            });
        })
        .root("dialog-card")
        .covers(&["network-guide"]),
    ]);
    all
}

pub(super) fn screens() -> Vec<Scene> {
    let view = |name: &str, view: View| {
        Scene::new(name.to_owned(), move |ws, cx, _| {
            on_ws(ws, cx, |w, _, cx| w.show_view(view, cx));
        })
    };
    // no catch-all: a new view does not compile until a line below shows it
    let _every = |v: View| match v {
        View::Doc => "note",
        View::Default => "default page",
        View::Folder => "folder page",
        View::Trash => "trash",
        View::Settings => "settings",
        View::Graph => "graph",
        View::Lines => "connections page",
        View::Quick(Quick::Today | Quick::Inbox | Quick::Pinned) => "quick page",
    };
    let graph = |name: &str, mode: Mode| {
        Scene::new(name.to_owned(), move |ws, cx, size| {
            on_ws(ws, cx, |w, _, cx| {
                // the Graph builds with an embedder; the hashing one needs no model
                w.graph.update(cx, |g, cx| {
                    let embedder: std::sync::Arc<dyn delu_embed::Embedder> =
                        std::sync::Arc::new(delu_embed::HashingEmbedder::new(64));
                    g.set_embedder(Some((embedder, "test-hashing".to_owned())), true, cx);
                });
                w.gx_open(mode, cx);
            });
            draw_graph_until_ready(cx, ws, size);
        })
    };
    let mut all = vec![
        Scene::new("note", |_, _, _| {}).prose(),
        view("default page", View::Default),
        Scene::new("connections page", |ws, cx, size| {
            on_ws(ws, cx, |w, _, cx| {
                let held = w.store.key(&w.current.clone().expect("a note"));
                w.lines_open(&held, cx);
            });
            draw_until_graph_built(cx, ws, size);
        }),
        // after an update: the card at the sidebar's foot, and on the phone's library screen
        Scene::new("what's new: the card", |ws, cx, _| {
            cx.update(|_, cx| {
                let mut p = crate::settings::prefs();
                p.seen_version = "0.0.1".into();
                crate::settings::save(&p).expect("preferences");
                crate::changelog::startup(cx);
            });
            on_ws(ws, cx, |w, _, cx| w.show_view(View::Default, cx));
        }),
        view("trash, empty", View::Trash),
        view("today", View::Quick(Quick::Today)),
        view("inbox", View::Quick(Quick::Inbox)),
        view("pinned", View::Quick(Quick::Pinned)),
        view("empty library", View::Default).library(Library::Empty),
        view("empty trash", View::Trash).library(Library::Empty),
        Scene::new("folder page", |ws, cx, _| {
            let id = folder(ws, cx);
            on_ws(ws, cx, |w, window, cx| {
                w.open_folder(&w.store.key(&id), window, cx)
            });
        }),
        Scene::new("menu: folder page view", |ws, cx, size| {
            let id = folder(ws, cx);
            on_ws(ws, cx, |w, window, cx| {
                w.open_folder(&w.store.key(&id), window, cx)
            });
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, _| w.folder_page.view_menu = true);
        })
        .on(On::Wide)
        .covers(&["view-menu"]),
        graph("graph", Mode::Graph),
        graph("graph: tensions", Mode::Tensions),
        graph("graph: table", Mode::Table),
        Scene::new("history", |ws, cx, _| {
            let id = current(ws, cx);
            on_ws(ws, cx, |w, window, cx| w.open_history(&id, window, cx));
        })
        .covers(&["history-drawer"])
        .prose(),
    ];
    // Getting started, every screen in order; the match holds the list to the screens.
    use crate::getting_started::ScreenId;
    let screen = |id: ScreenId| match id {
        ScreenId::Intro => 0,
        ScreenId::Welcome => 1,
        ScreenId::Typing => 2,
        ScreenId::Graph => 3,
        ScreenId::Looks => 4,
        ScreenId::Delu => 5,
    };
    for id in [
        ScreenId::Intro,
        ScreenId::Welcome,
        ScreenId::Typing,
        ScreenId::Graph,
        ScreenId::Looks,
        ScreenId::Delu,
    ] {
        let step = screen(id);
        all.push(Scene::new(
            format!("getting started: {step}"),
            move |ws, cx, _| {
                on_ws(ws, cx, |w, _, cx| {
                    w.set_pref(|p| p.getting_started_seen = false, cx);
                    w.gs_open_at(step, step <= 1, cx);
                });
            },
        ));
    }
    all
}

pub(super) fn menus() -> Vec<Scene> {
    let doc_menu = |name: &str, sub: Option<DocSub>, covers: &'static [&'static str]| {
        Scene::new(name.to_owned(), move |ws, cx, size| {
            on_ws(ws, cx, |w, _, _| w.doc_menu = true);
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, _| w.doc_sub = sub);
        })
        .root("popover:doc-menu")
        .covers(covers)
    };
    // no catch-all: a new submenu does not compile until a line below shows it
    let _every = |s: DocSub| match s {
        DocSub::View | DocSub::ViewWidth | DocSub::Download => (),
    };
    let row = |name: &str, sub: bool, covers: &'static [&'static str]| {
        Scene::new(name.to_owned(), move |ws, cx, size| {
            let id = current(ws, cx);
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, _| {
                w.row_menu = Some(row_menu(w.store.key(&id), sub, false))
            });
        })
        .covers(covers)
    };
    vec![
        doc_menu("menu: note", None, &["doc-menu"]),
        doc_menu("menu: note, view", Some(DocSub::View), &["dm-view-menu"]),
        doc_menu(
            "menu: note, page width",
            Some(DocSub::ViewWidth),
            &["dm-width-panel"],
        ),
        doc_menu(
            "menu: note, download",
            Some(DocSub::Download),
            &["dm-download-menu"],
        ),
        row("menu: note row", false, &["row-menu"]),
        row("menu: note row, download", true, &["rm-download-menu"]),
        Scene::new("menu: folder row", |ws, cx, size| {
            let id = folder(ws, cx);
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, _| {
                w.row_menu = Some(row_menu(w.store.key(&id), false, false))
            });
        })
        .covers(&["row-menu"]),
        Scene::new("menu: several notes", |ws, cx, size| {
            let id = current(ws, cx);
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, _| {
                w.batch = Some(vec![w.store.key(&id)]);
                w.batch_top = None;
                w.row_menu = Some(row_menu(w.store.key(&id), false, true));
            });
        })
        .covers(&["batch-menu"]),
        Scene::new("menu: new", |ws, cx, size| {
            let id = folder(ws, cx);
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, cx| {
                w.set_create_menu(Some((Some(id), point(px(40.), px(120.)), "New".into())), cx);
            });
        })
        .covers(&["create-items"]),
        Scene::new("menu: folded path", |ws, cx, size| {
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, _| {
                w.crumb_menu = Some((
                    vec![
                        (FOLDER.to_owned(), None),
                        ("Municipal archive".to_owned(), None),
                    ],
                    point(px(40.), px(60.)),
                    gpui::Anchor::TopLeft,
                ));
            });
        })
        .covers(&["crumb-menu"]),
        Scene::new("menu: library", |ws, cx, size| {
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, _| w.shell.lib_open = true);
        })
        .on(On::Wide)
        .covers(&["library-menu"]),
        Scene::new("menu: trash row", |ws, cx, size| {
            on_ws(ws, cx, |w, _, cx| w.show_view(View::Trash, cx));
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, _| {
                w.trash_menu = Some((
                    EntryKey::new("", "gone"),
                    point(px(200.), px(200.)),
                    gpui::Anchor::TopLeft,
                ));
            });
        })
        .covers(&["trash-menu"]),
        Scene::new("menu: auto-delete", |ws, cx, size| {
            on_ws(ws, cx, |w, _, cx| w.show_view(View::Trash, cx));
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, _| w.trash_days_menu = true);
        })
        .covers(&["trash-days-menu"]),
        Scene::new("menu: back history", |ws, cx, size| {
            let id = folder(ws, cx);
            on_ws(ws, cx, |w, window, cx| {
                w.open_folder(&w.store.key(&id), window, cx)
            });
            draw(cx, ws, size);
            on_ws(ws, cx, |w, _, _| {
                w.nav_menu = Some(crate::nav_history::Dir::Back)
            });
        })
        .covers(&["nav-menu"]),
    ]
}

pub(super) fn dialogs() -> Vec<Scene> {
    let mut all = confirms();
    all.extend([
        Scene::new("sheet: note details", |ws, cx, _| {
            on_ws(ws, cx, |w, window, cx| {
                if w.doc_sheet.is_none() {
                    w.open_note_sheet(window, cx);
                }
            });
        })
        .root("dialog-card")
        .covers(&["note-sheet"]),
        Scene::new("sheet: what's new", |ws, cx, _| {
            on_ws(ws, cx, |w, _, cx| {
                if w.whats_new.is_none() {
                    w.open_whats_new(cx);
                }
            });
        })
        .root("dialog-card")
        .covers(&["whats-new"]),
        Scene::new("sheet: note properties", |ws, cx, _| {
            on_ws(ws, cx, |w, window, cx| {
                w.open_note_sheet(window, cx);
                if let Some(sheet) = &mut w.doc_sheet {
                    sheet.tab = crate::note_sheet::NoteTab::Properties;
                }
            });
        }),
        Scene::new("sheet: note history", |ws, cx, _| {
            on_ws(ws, cx, |w, window, cx| {
                w.open_note_sheet(window, cx);
                if let Some(sheet) = &mut w.doc_sheet {
                    sheet.tab = crate::note_sheet::NoteTab::History;
                }
            });
        }),
        Scene::new("sheet: outline", |ws, cx, _| {
            on_ws(ws, cx, |w, _, cx| w.open_outline_sheet(cx));
        })
        .on(On::Phone),
        Scene::new("dialog: share", |ws, cx, _| {
            on_ws(ws, cx, |w, window, cx| w.open_share_panel(window, cx));
        })
        .root("dialog-card")
        .covers(&["share-panel"]),
        Scene::new("dialog: move to", |ws, cx, _| {
            let id = current(ws, cx);
            on_ws(ws, cx, |w, window, cx| w.open_move(vec![id], window, cx));
        })
        .root("dialog-card")
        .covers(&["move-dialog"]),
        Scene::new("dialog: export Markdown", |ws, cx, _| {
            let id = current(ws, cx);
            on_ws(ws, cx, |w, _, cx| w.open_export_md(&w.store.key(&id), cx));
        })
        .root("dialog-card")
        .covers(&["export-md"]),
        Scene::new("dialog: import from apps", |ws, cx, _| {
            on_ws(ws, cx, |w, window, cx| w.open_import_apps(None, window, cx));
        })
        .root("dialog-card")
        .covers(&["import-apps"]),
        Scene::new("overlay: keyboard shortcuts", |ws, cx, _| {
            on_ws(ws, cx, |w, _, _| w.shortcuts = true);
        })
        .on(On::Wide),
        Scene::new("dialog: file not UTF-8", |ws, cx, _| {
            on_ws(ws, cx, |w, _, cx| {
                let path = w.refused.first().map(|f| f.path.clone()).expect("listed");
                w.open_refused(&path, cx);
            });
        })
        .library(Library::Refused)
        .root("dialog-card")
        .covers(&["refused-dialog"]),
        Scene::new("palette", |ws, cx, _| {
            on_ws(ws, cx, |w, window, cx| {
                if !w.search_open {
                    w.open_search(window, cx);
                }
            });
        })
        .keyboard(),
    ]);
    all
}

pub(super) fn phone() -> Vec<Scene> {
    let dock = |name: &str, comments: usize, held: crate::delu_reader::state::Hold| {
        Scene::new(name.to_owned(), move |ws, cx, _| {
            seed_comments(ws, cx, comments);
            on_ws(ws, cx, |w, _, _| w.reader.held = held);
        })
        .on(On::Phone)
    };
    use crate::delu_reader::state::Hold;
    vec![
        dock("dock: 4 comments", 4, Hold::None),
        dock("dock: 4 comments, waiting for a window", 4, Hold::Window),
        dock("dock: 12 comments, stopped", 12, Hold::Stopped),
        dock("dock: nothing switched on", 3, Hold::NoProvider),
        Scene::new("drawer: library", |ws, cx, size| {
            draw(cx, ws, size);
            if let Some(at) = cx.debug_bounds("sidebar-toggle").map(|b| b.center()) {
                cx.simulate_click(at, gpui::Modifiers::none());
            }
        })
        .on(On::Phone),
        Scene::new("sheet: comments", |ws, cx, size| {
            seed_comments(ws, cx, 4);
            draw(cx, ws, size);
            if let Some(at) = cx.debug_bounds("bb-notes").map(|b| b.center()) {
                cx.simulate_click(at, gpui::Modifiers::none());
            }
        })
        .keyboard()
        .on(On::Phone),
        // words in the first heading: lower ones are off a 320 phone at large text, with no bar
        Scene::new("selection bar", |ws, cx, _| {
            select_words(ws, cx, "Why the municipal");
        })
        .prose(),
        Scene::new("selection bar: link step", |ws, cx, size| {
            select_words(ws, cx, "Why the municipal");
            for step in ["selbar-aa", "selbar-link"] {
                draw(cx, ws, size);
                let at = cx
                    .debug_bounds(step)
                    .unwrap_or_else(|| panic!("no {step} on the bar"))
                    .center();
                cx.simulate_click(at, gpui::Modifiers::none());
            }
            draw(cx, ws, size);
            cx.debug_bounds("selbar-link-web").expect("the link step");
        })
        .on(On::Phone),
    ]
}

pub(super) fn toasts() -> Vec<Scene> {
    let toast = |name: &str, make: fn() -> Toast| {
        Scene::new(format!("toast: {name}"), move |ws, cx, _| {
            on_ws(ws, cx, |w, _, cx| w.show_toast_with(make(), cx));
        })
    };
    vec![
        toast("moved to trash", || {
            Toast::new(ToastTone::Success, "Moved to Trash").action("Undo", |_, _| {})
        }),
        toast("a long title", || {
            Toast::new(
                ToastTone::Success,
                format!("Copied “{TITLE}” into “{FOLDER}”"),
            )
        }),
        toast("not UTF-8", || {
            Toast::new(
                ToastTone::Info,
                "This file is not UTF-8 text, so Delupad did not open or change it. Convert it to \
                 UTF-8 in another editor and it will appear in the library.",
            )
            .action("Show file", |_, _| {})
        }),
        toast("error with a description", || {
            Toast::new(ToastTone::Error, "Moving to real folders failed")
                .description("The library stays as it was: the municipal folder is read-only.")
                .action("Open settings", |_, _| {})
        }),
    ]
}

/// Popovers and dialogs no scene draws yet: each needs a state a test cannot set up in a line.
pub(super) const NOT_DRAWN: &[(&str, &str)] = &[
    ("reader-sentence", "opens from a reader in trouble"),
    ("reader-status-pop", "opens from a running reader"),
    (
        "reader-model-menu",
        "opens once a provider has listed its models",
    ),
    (
        "create-import-menu",
        "opens from hovering a row of the New menu",
    ),
    (
        "epoch-raise-dialog",
        "needs a library written by a newer Delupad",
    ),
    ("link-card", "opens from hovering a link"),
    ("link-card-more", "opens from hovering a link"),
    ("mention-box", "opens from typing @ in a note"),
    ("btn-card", "opens from hovering a button"),
    ("btn-action-list", "opens inside the button settings"),
    ("rm-card-box", "opens from hovering a reminder"),
    ("rm-panel", "opens from a click on a reminder"),
    ("cd-dialog", "opens from the countdown's menu"),
    ("vim-which-key", "Vim keys are a desktop keyboard's"),
    ("ed-list", "a menu's own scrolling list"),
    ("clash-menu", "needs two synced versions of a paragraph"),
    ("ttb-turn-menu", "needs a cell selection"),
    ("ttb-align-menu", "needs a cell selection"),
    ("cell-bg-panel", "needs a cell selection"),
    ("gx-more-menu", "opens from the Graph's bar"),
    ("gx-scope-menu", "opens from the Graph's bar"),
    ("card-menu", "opens from a Graph card"),
];
