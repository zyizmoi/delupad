//! What a held drag costs, measured headless with the real text system: frame time per pointer
//! move, per scroll step, at the drop and at Escape, and memory while held. Nothing is asserted:
//! times are printed, and a time is never a check. Library data is temporary. macOS only.
//!
//! ```sh
//! CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true DRAG_BENCH=50,500,3000 \
//!     cargo test --release -p delu-pad drag_bench -- --ignored --nocapture
//! ```
//!
//! The debug assertions are for the other tests in the binary, which use a GPUI probe that is
//! built only with them; compare runs made the same way, not with a shipped build.
//!
//! `DRAG_BENCH_COMMENTS=100` puts that many comments on the note first, spread down it.

use crate::app::Workspace;
use crate::editor::view::Editor;
use crate::shared_store::SharedStore;
use delu_doc::editor::core::{Pos, Selection, TITLE};
use delu_doc::model::BlockId;
use gpui::{
    AnyWindowHandle, AppContext, Entity, HeadlessAppContext, KeyDownEvent, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point,
    ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px,
};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

const SIZE: (f32, f32) = (1352., 1370.);

struct Bench {
    cx: HeadlessAppContext,
    any: AnyWindowHandle,
    editor: Entity<Editor>,
}

impl Bench {
    fn open(paragraphs: usize, wrapped: bool) -> Self {
        let lib = delu_doc::app_dirs::reset_test_root("drag-bench");
        let mut note = String::new();
        for i in 0..paragraphs {
            let _ = write!(note, "P{i:04} alpha beta gamma.");
            if wrapped {
                for _ in 0..8 {
                    note.push_str(
                        " Seeing is a set of habits, measuring one thing against another.",
                    );
                }
            }
            note.push_str("\n\n");
        }
        std::fs::write(lib.join("Bench.md"), note).expect("the note is written");
        crate::settings::clear_prefs_for_test();
        crate::settings::set_has_folders(false);
        delu_doc::store::Store::set_active_dir(&lib);
        crate::settings::load();
        let text = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
        let mut cx = HeadlessAppContext::with_platform(text, std::sync::Arc::new(()), || {
            gpui_platform::current_headless_renderer()
        });
        cx.update(|cx| {
            crate::delu_fonts::load(cx);
            cx.set_global(SharedStore::with_top_folders(
                delu_doc::top_folders::TopFolders::transient(),
            ));
            cx.global::<SharedStore>()
                .add_folder(&lib)
                .expect("the library folder");
        });
        cx.run_until_parked();
        let handle = cx
            .open_window(gpui::size(px(SIZE.0), px(SIZE.1)), |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
            .expect("a window");
        cx.run_until_parked();
        let ws = handle.root(&mut cx).expect("the workspace root");
        let id = cx
            .update(|app| {
                ws.read(app)
                    .entries
                    .iter()
                    .find(|e| e.meta.rel == "Bench.md")
                    .map(|e| e.id.clone())
            })
            .expect("the note is listed");
        handle
            .update(&mut cx, |w, window, cx| {
                w.open(&id, window, cx);
                w.set_paragraph_focus(true, false, cx);
            })
            .expect("the note opens");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(300));
        cx.run_until_parked();
        let editor = cx
            .update(|app| ws.read(app).editor.clone())
            .expect("an editor");
        let mut bench = Self {
            cx,
            any: handle.into(),
            editor,
        };
        let comments = std::env::var("DRAG_BENCH_COMMENTS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        handle
            .update(&mut bench.cx, |w, _, cx| {
                let Some(path) = w.reader.path.clone() else {
                    return;
                };
                let bridge = w.reader.bridge.as_mut().expect("the reader's mirror");
                for i in 0..comments {
                    let quote = format!("P{:04}", i * paragraphs / comments);
                    bridge
                        .annotate_user(&path, delu_annot::Kind::Comment, &quote, "", "", "c")
                        .expect("a comment");
                }
                w.reader_refresh(cx);
            })
            .expect("the comments");
        for _ in 0..3 {
            bench.frame();
        }
        bench
    }

    /// The typing pause, and whatever waited for it.
    fn pause(&mut self) -> Duration {
        let start = Instant::now();
        self.cx.advance_clock(Duration::from_millis(400));
        self.cx.run_until_parked();
        start.elapsed()
    }

    /// One frame as the app's loop draws it, after what it asked for.
    fn frame(&mut self) -> Duration {
        crate::clock::advance(Duration::from_millis(16));
        let start = Instant::now();
        let any = self.any;
        self.cx
            .update_window(any, |_, window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            })
            .expect("a frame");
        self.cx.run_until_parked();
        start.elapsed()
    }

    /// The event and the frame that shows it.
    fn send(&mut self, event: PlatformInput) -> Duration {
        let start = Instant::now();
        let any = self.any;
        self.cx
            .update_window(any, |_, window, cx| {
                window.dispatch_event(event, cx);
            })
            .expect("an event");
        self.cx.run_until_parked();
        start.elapsed() + self.frame()
    }

    fn down(&mut self, at: Point<Pixels>) {
        self.send(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }));
    }

    fn drag(&mut self, at: Point<Pixels>) -> Duration {
        self.send(PlatformInput::MouseMove(MouseMoveEvent {
            position: at,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        }))
    }

    fn up(&mut self, at: Point<Pixels>) -> Duration {
        self.send(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
        }))
    }

    fn escape(&mut self) -> Duration {
        self.send(PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke::parse("escape").expect("a key"),
            is_held: false,
            prefer_character_input: false,
        }))
    }

    fn wheel(&mut self, down: f32) -> Duration {
        self.send(PlatformInput::Scroll(ScrollEvent {
            position: point(px(SIZE.0 / 2.), px(SIZE.1 / 2.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-down))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        }))
    }

    /// Wheels down until paragraph `row` is at the top, or the page ends.
    fn scroll_to_row(&mut self, row: usize) {
        let mut last = None;
        loop {
            let editor = self.editor.clone();
            let top = self
                .cx
                .update(|app| editor.read(app).page.logical_scroll_top().item_ix);
            if top >= row || last == Some(top) {
                return;
            }
            last = Some(top);
            self.wheel(800.);
        }
    }

    /// An ordinary edit and its frame, to hold the drop against.
    fn type_letter(&mut self) -> Duration {
        let start = Instant::now();
        let editor = self.editor.clone();
        let any = self.any;
        self.cx
            .update_window(any, |_, window, cx| {
                editor.update(cx, |e, cx| {
                    e.core.insert_text("x");
                    e.changed(window, cx);
                });
            })
            .expect("a letter");
        self.cx.run_until_parked();
        start.elapsed() + self.frame()
    }

    fn paragraphs(&mut self) -> Vec<(BlockId, usize)> {
        let editor = self.editor.clone();
        self.cx.update(|app| {
            let e = editor.read(app);
            e.core
                .units()
                .iter()
                .filter(|u| u.text && u.id != TITLE)
                .map(|u| (u.id, e.core.len_of(u.id)))
                .collect()
        })
    }

    fn at(&mut self, id: BlockId, offset: usize) -> Point<Pixels> {
        let editor = self.editor.clone();
        self.cx.update(|app| {
            let e = editor.read(app);
            let cache = e.cache.borrow();
            let l = cache.get(&id).expect("the paragraph is painted");
            l.position_for(offset) + point(px(2.), l.line_height / 2.)
        })
    }

    fn select(&mut self, sel: Selection) {
        let editor = self.editor.clone();
        self.cx.update(|app| {
            editor.update(app, |e, cx| {
                e.core.sel = sel;
                cx.notify();
            });
        });
        self.cx.run_until_parked();
        self.frame();
        // The fog's crossfade.
        crate::clock::advance(Duration::from_millis(300));
        self.frame();
    }
}

fn rss_mb() -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps runs");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<f64>()
        .unwrap_or(0.)
        / 1024.
}

fn row(label: &str, mut times: Vec<Duration>) {
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let median = times.get(times.len() / 2).copied().unwrap_or_default();
    let worst = times.last().copied().unwrap_or_default();
    println!(
        "  {label:<28} median {:>8.2} ms   worst {:>8.2} ms   ({} frames)",
        ms(median),
        ms(worst),
        times.len()
    );
}

/// Which run is held.
#[derive(Clone, Copy, Debug)]
enum Held {
    Paragraphs,
    Words,
}

impl Held {
    fn selection(self, first: (BlockId, usize), second: (BlockId, usize)) -> Selection {
        match self {
            Held::Paragraphs => Selection {
                anchor: Pos::new(first.0, 0),
                head: Pos::new(second.0, second.1),
            },
            Held::Words => Selection {
                anchor: Pos::new(first.0, 6),
                head: Pos::new(first.0, 16),
            },
        }
    }
}

fn scenario(n: usize, wrapped: bool, held: Held) {
    let mut b = Bench::open(n, wrapped);
    let ps = b.paragraphs();
    let (first, second) = (ps[1], ps[2]);
    let sel = held.selection(first, second);
    b.select(sel);
    println!("{n} paragraphs, wrapped: {wrapped}, held: {held:?}");
    let before = rss_mb();
    let press = b.at(first.0, 8);
    b.down(press);
    b.drag(press + point(px(0.), px(12.)));

    // Near: back and forth over a few paragraphs under the run.
    let step = if wrapped { 60. } else { 23. };
    let near: Vec<_> = (0..16)
        .map(|i| {
            let k = if i < 8 { i } else { 15 - i } as f32;
            b.drag(point(press.x + px(3. * k), press.y + px(120. + step * k)))
        })
        .collect();
    row("near, move", near);
    let at = point(press.x, press.y + px(300.));
    row(
        "near, still pointer",
        (0..10)
            .map(|i| b.drag(at + point(px(2. * i as f32), px(0.))))
            .collect(),
    );

    // The page scrolls under the held run, a step and then a pointer move.
    let mut scrolled = Vec::new();
    for i in 0..30 {
        scrolled.push(b.wheel(90.));
        scrolled.push(b.drag(at + point(px(0.), px((i % 5) as f32 * 9.))));
    }
    row("scrolling under it", scrolled);

    // Far: the same moves with the place most of the note away.
    let away = std::env::var("DRAG_BENCH_FAR")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(n * 9 / 10);
    b.scroll_to_row(away);
    b.drag(at);
    let far: Vec<_> = (0..16)
        .map(|i| {
            let k = if i < 8 { i } else { 15 - i } as f32;
            b.drag(point(at.x + px(3. * k), at.y + px(step * k)))
        })
        .collect();
    row("far, move", far);
    row(
        "far, pointer in one place",
        (0..10)
            .map(|i| b.drag(at + point(px(2. * i as f32), px(0.))))
            .collect(),
    );
    let mut scrolled = Vec::new();
    for i in 0..10 {
        scrolled.push(b.wheel(-90.));
        scrolled.push(b.drag(at + point(px(0.), px((i % 5) as f32 * 9.))));
    }
    row("far, scrolling under it", scrolled);
    println!(
        "  memory held over before       {:>8.1} MB",
        rss_mb() - before
    );

    row("Escape", vec![b.escape()]);
    row("after Escape", (0..6).map(|_| b.frame()).collect());
    b.up(at);

    // Again in a fresh window, to the drop.
    drop(b);
    let mut b = Bench::open(n, wrapped);
    let ps = b.paragraphs();
    let (first, second) = (ps[1], ps[2]);
    let sel = held.selection(first, second);
    b.select(sel);
    let press = b.at(first.0, 8);
    b.down(press);
    b.drag(press + point(px(0.), px(12.)));
    b.scroll_to_row(away);
    b.drag(at);
    b.drag(at + point(px(0.), px(step)));
    row("drop, far", vec![b.up(at + point(px(0.), px(step)))]);
    row("after the drop", (0..6).map(|_| b.frame()).collect());
    row("the pause after it", vec![b.pause()]);
    row("one typed letter, to compare", vec![b.type_letter()]);
}

#[test]
#[ignore = "a measuring tool, not a check"]
fn drag_bench() {
    let Ok(sizes) = std::env::var("DRAG_BENCH") else {
        return;
    };
    for n in sizes
        .split(',')
        .filter_map(|s| s.trim().parse::<usize>().ok())
    {
        for wrapped in [false, true] {
            for held in [Held::Paragraphs, Held::Words] {
                scenario(n, wrapped, held);
            }
        }
    }
}
