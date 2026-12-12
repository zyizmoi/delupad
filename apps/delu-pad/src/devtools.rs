//! Scripted UI driver for development: `FDL_SCRIPT=steps.txt` replays input
//! into the window and `shot <name>` saves PNGs of the window to `FDL_SHOTS`
//! (default `target/shots` in the repo, never shared /tmp: A14-12). One step per line:
//!   wait <ms> | key <keystroke> | type <text> | move x y | click x y |
//!   dclick x y | rclick x y | drag x1 y1 x2 y2 | shot <name> | burst <name> n |
//!   mods shift|cmd|alt|ctrl… (held for the mouse steps after it; `mods none` lets go) |
//!   mark <text> (IME composition) | commit <text> | nkey <letter> (a real
//!   key press through AppKit, so the active input method sees it) |
//!   activate (make the window key; takes focus) | quit |
//!   pick <path>[|<path>...] (answers the next file dialog instead of showing it)
//!   row <title> | rrow <title> | hoverrow <title> (click, right-click or hover the sidebar row
//!   with that title: 我的文档, a document or folder, 设置, a page in 设置's list…, or
//!   the menu item (`design::MenuItem`); the
//!   topmost if several; no row shown by that title ends the run with exit code 3) |
//!   anchor <name> (click the middle of a tracked control, e.g. `create-sidebar`: 我的文档's "+",
//!   `doc-font-picker` / `ui-font-picker`: 外观's font lists, `font-del-<id>`: a downloaded font's delete) |
//!   window <n> (the steps after it play in the n-th window, 0 the main one, in the order they opened) |
//!   windows <n> (that many windows are open; else the run ends with exit code 3) |
//!   caret (logs `caret <y> of <height> at <top>`: the caret line's middle on the page, the page's top in the window) |
//!   sel [label] (logs the caret's unit, offset, x/y on the page, goal column and the text after it) |
//!   showing <title> (the document or folder page in front has that title; else the run ends with exit code 3) |
//!   frame (logs `frame <w> <h> sidebar <open> <width>`: the window's size and its sidebar) |
//!   url <delu://…> | url @<file> (a link handed over as `delu open` hands one, or the one in that file; logs the block selected after it) |
//!   origin window (the points of the mouse and file steps after it count from the window's)
//!   filedrag x y <path>[|<path>...] / filedrop x y / fileleave (files dragged in from the Finder) |
//!   downat / dragat / upat / moveat <name> [fx fy] (down, dragto, up or move at `fx fy` of a tracked
//!   control's or sidebar row's size from its top-left; default its middle)
//! For profiling: bench <n> <step> (runs the step n times, drawing a frame
//!   synchronously after each, and prints step / frame / editor-render times) |
//!   sleep <ms> (let the platform loop run: a visible window's display link ticks on its
//!   own) | pace <ms> <n> <step...> (one step n times, ms apart) |
//!   framesreset | frames <label> (the Perf HUD frame ring's figures since the reset)
//!   wheel x y dy [dx] (one scroll-wheel event; dx: sideways component).
//!   pinch x y delta (one trackpad pinch event; delta 0.1 zooms in 10%).
//! For demo videos: glide x y ms (eased pointer move from the last position) |
//!   scroll x y dy ms (eased wheel scroll) | record <file.mp4> | record stop |
//!   caption <text> (a timed note in the pointer track, for titles).
//!   A recording is 30 fps through ffmpeg (`FDL_RECORD_FPS` overrides). Frames are rendered offscreen, so
//!   they have no cursor, traffic lights or rounded corners; the pointer track
//!   goes to `<file>.cursor` for compositing those in afterwards.
#![allow(
    unsafe_code,
    reason = "the scripting driver for the UI harness: AppKit and CoreGraphics through Objective-C messages (feature devtools, never shipped)"
)]

mod priority;

use gpui::*;
use std::sync::Mutex;
use std::time::Duration;
use web_time::Instant;

fn fps() -> f64 {
    std::env::var("FDL_RECORD_FPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&f: &f64| f > 0.)
        .unwrap_or(30.)
}

/// `FDL_BASELINE`: the perf work of batch 5 (the cached touch sidebar, the lighter frames while the Graph moves) is
/// switched off, to measure the same build against what it replaced.
pub fn baseline() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FDL_BASELINE").is_some())
}

/// A script drives this run: other apps, dialogs and the updater stay out of it.
pub fn scripted() -> bool {
    std::env::var_os("FDL_SCRIPT").is_some() || crate::selftest::active()
}

/// Before any window opens in a script: windows stay off screen where they open (`native`).
pub fn before_windows() {
    #[cfg(target_os = "macos")]
    if std::env::var_os("FDL_SCRIPT").is_some() && std::env::var_os("FDL_NOPARK").is_none() {
        native::keep_windows_off_screen();
        native::accessory();
    }
}

/// Hide the pointer until it moves, as typing does, except in a script: that pointer is the user's,
/// on whatever they are doing (`setHiddenUntilMouseMoves` is the whole system's).
pub fn hide_cursor(cx: &mut App) {
    if !scripted() {
        cx.hide_cursor_until_mouse_moves();
    }
}

/// A scripted window opens parked (`parked`): what it would be fitted to or cascaded from
/// (another display's size) doesn't apply.
pub fn parks() -> bool {
    std::env::var_os("FDL_SCRIPT").is_some() && std::env::var_os("FDL_NOPARK").is_none()
}

/// Time spent in the editor's `render` during the last benched frame.
pub static RENDER_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Time spent in the root's own `render` (the Workspace's share, its children not included) during the
/// last benched frame.
pub static ROOT_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Times the root's `render` into `ROOT_NS` until dropped.
pub struct RootSpan(Instant);
impl Drop for RootSpan {
    fn drop(&mut self) {
        ROOT_NS.fetch_add(
            self.0.elapsed().as_nanos() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}
/// Held across the root's `render`.
pub fn root_timer() -> Option<RootSpan> {
    Some(RootSpan(Instant::now()))
}

/// A view type's name without its module path or generics: `delu_pad::app::Workspace` is `Workspace`.
fn short(name: &str) -> &str {
    let base = name.split('<').next().unwrap_or(name);
    base.rsplit("::").next().unwrap_or(base)
}

/// `{Editor: 1, Workspace: 1}`: counts per view type, each divided by `per` (the steps they were taken over).
fn counts_text(counts: &std::collections::BTreeMap<&'static str, u64>, per: usize) -> String {
    let mut merged = std::collections::BTreeMap::<&str, u64>::new();
    for (k, v) in counts {
        *merged.entry(short(k)).or_default() += v;
    }
    let items: Vec<String> = merged
        .iter()
        .map(|(k, v)| {
            let mean = *v as f64 / per.max(1) as f64;
            if mean.fract() == 0. {
                format!("{k}: {mean}")
            } else {
                format!("{k}: {mean:.2}")
            }
        })
        .collect();
    format!("{{{}}}", items.join(", "))
}

/// The Perf HUD ring as one log line (`frames <label>`): present intervals (the display-link
/// cadence), whole-frame costs (draw + present) and the phase split of the worst frames, so a
/// missed vsync can be blamed on layout, prepaint, paint or present without a screenshot of the
/// HUD. A present interval over 1.5 budgets is a skipped vsync; over 250 ms the ring records 0
/// (an idle pause), so sparse input (typing, the caret blink) shows in the cost figures and the
/// input-to-paint latency, not in the intervals.
fn frames_line(
    label: &str,
    samples: &[gpui::render_counts::FrameSample],
    refresh: Option<Duration>,
    active: bool,
    power: gpui::PowerMode,
    thermal: gpui::ThermalState,
) -> String {
    let budget_ns = refresh.map_or(16_666_667u128, |i| i.as_nanos().max(8_333_333));
    let budget_ms = budget_ns as f64 / 1e6;
    let ms = |ns: u32| ns as f64 / 1e6;
    let stats = |mut v: Vec<f64>| {
        if v.is_empty() {
            return "p50 - p95 - p99 - max -".to_string();
        }
        v.sort_by(f64::total_cmp);
        let at = |q: f64| {
            v.get(((v.len() as f64 - 1.) * q).round() as usize)
                .copied()
                .unwrap_or(0.)
        };
        format!(
            "p50 {:.2} p95 {:.2} p99 {:.2} max {:.2}",
            at(0.5),
            at(0.95),
            at(0.99),
            at(1.)
        )
    };
    let intervals: Vec<f64> = samples
        .iter()
        .filter(|s| s.present_interval_ns > 0)
        .map(|s| ms(s.present_interval_ns))
        .collect();
    let missed = intervals.iter().filter(|&&v| v > budget_ms * 1.5).count();
    let costs: Vec<f64> = samples
        .iter()
        .map(|s| ms(s.draw_ns.saturating_add(s.present_ns)))
        .collect();
    let over = costs.iter().filter(|&&v| v > budget_ms).count();
    let presents: Vec<f64> = samples.iter().map(|s| ms(s.present_ns)).collect();
    let inputs: Vec<f64> = samples
        .iter()
        .filter(|s| s.input_to_paint_ns > 0)
        .map(|s| ms(s.input_to_paint_ns))
        .collect();
    let phases = |s: &gpui::render_counts::FrameSample| {
        format!(
            "layout {:.2} prepaint {:.2} paint {:.2} present {:.2} trig {:?} line-miss {} atlas-miss {} ops {}",
            ms(s.request_layout_ns),
            ms(s.prepaint_ns),
            ms(s.paint_ns),
            ms(s.present_ns),
            s.trigger,
            s.line_misses,
            s.atlas_misses,
            s.scene.paint_operations
        )
    };
    let worst_iv = samples
        .iter()
        .filter(|s| s.present_interval_ns > 0)
        .max_by_key(|s| s.present_interval_ns);
    let worst_cost = samples
        .iter()
        .max_by_key(|s| s.draw_ns.saturating_add(s.present_ns));
    let who =
        |w: Option<&gpui::render_counts::FrameSample>| w.map_or_else(|| "none".into(), phases);
    format!(
        "frames {} refresh {} active {} power {:?} thermal {:?} budget {:.2} n {} iv {} missed {} of {} cost [{}] over {} present [{}] input [{}] worst-iv {} worst-cost {}",
        label,
        refresh.map_or_else(
            || "assumed60".into(),
            |i| format!("{:.2}", i.as_secs_f64() * 1e3)
        ),
        active,
        power,
        thermal,
        budget_ms,
        samples.len(),
        stats(intervals.clone()),
        missed,
        intervals.len(),
        stats(costs),
        over,
        stats(presents),
        stats(inputs),
        who(worst_iv),
        who(worst_cost),
    )
}

/// Last pointer position, and the cursor log of the running recording.
static POINTER: Mutex<(f32, f32)> = Mutex::new((640., 400.));
static CURSOR_LOG: Mutex<Option<(Instant, std::fs::File)>> = Mutex::new(None);
static PICK: Mutex<Option<Vec<std::path::PathBuf>>> = Mutex::new(None);
/// Inside a `bench` step: the window is borrowed, so native NSEvents sent to
/// the view would be dropped; pointer moves go to `Window::dispatch_event`.
static BENCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Where the scripted drag is (`down`, `dragto`, `dragby`).
static DRAG_AT: Mutex<(f32, f32)> = Mutex::new((0., 0.));
/// Where the points of later steps count from (`origin`), in window coordinates.
static ORIGIN: Mutex<(f32, f32)> = Mutex::new((0., 0.));
/// Modifier keys held for the mouse steps that follow (`mods shift cmd` / `mods none`), as NSEvent flags.
static MODS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// `mods` as GPUI's modifiers, for the steps dispatched as GPUI events (`wheel`, `pinch`).
fn held() -> Modifiers {
    let m = MODS.load(std::sync::atomic::Ordering::Relaxed);
    Modifiers {
        shift: m & 1 << 17 != 0,
        control: m & 1 << 18 != 0,
        alt: m & 1 << 19 != 0,
        platform: m & 1 << 20 != 0,
        function: false,
    }
}

/// The scripted answer to the next open / save dialog, if any.
/// Files a script is dragging over the window (`filedrag`), as the Finder would.
static FILE_DRAG: std::sync::Mutex<Option<Vec<std::path::PathBuf>>> = std::sync::Mutex::new(None);

pub fn file_drag() -> bool {
    FILE_DRAG.lock().unwrap().is_some()
}

pub fn take_pick() -> Option<Vec<std::path::PathBuf>> {
    PICK.lock().unwrap().take()
}

fn log_pointer(x: f32, y: f32, what: &str) {
    use std::io::Write;
    *POINTER.lock().unwrap() = (x, y);
    if let Some((start, f)) = CURSOR_LOG.lock().unwrap().as_mut() {
        let _ = writeln!(
            f,
            "{:.4} {x:.1} {y:.1} {what}",
            start.elapsed().as_secs_f64()
        );
    }
}

fn ease(t: f32) -> f32 {
    if t < 0.5 {
        4. * t * t * t
    } else {
        1. - (-2. * t + 2.).powi(3) / 2.
    }
}

thread_local! { static CURRENT: std::cell::Cell<Option<(AnyWindowHandle, usize)>> = const { std::cell::Cell::new(None) }; }
// The main window (`window 0`).
thread_local! { static MAIN: std::cell::Cell<Option<(AnyWindowHandle, usize)>> = const { std::cell::Cell::new(None) }; }
/// The recording under way: its start, and where its frames go.
type Frames = std::sync::mpsc::Sender<(f64, usize, usize, Vec<u8>)>;
thread_local! { static RECORDING: std::cell::RefCell<Option<(Instant, Frames)>> = const { std::cell::RefCell::new(None) }; }
static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A scripted window's options with it opening where `park` puts it first: past the right
/// edge of the rightmost display, a sliver showing. It never shows at the remembered spot
/// (mid-screen) while it waits to be parked. `park` still tries the other spots after.
#[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
pub fn parked(mut options: WindowOptions, cx: &App) -> WindowOptions {
    let _ = cx;
    if std::env::var_os("FDL_SCRIPT").is_none() || std::env::var_os("FDL_NOPARK").is_some() {
        return options;
    }
    #[cfg(target_os = "macos")]
    {
        let size = match options.window_bounds {
            Some(WindowBounds::Windowed(b)) => b.size,
            _ => gpui::size(px(1280.), px(800.)),
        };
        // GPUI's displays all start at 0,0: the screens' own frames say which edge is outer.
        if let Some((display, x, y)) =
            native::open_spot(f32::from(size.width) as f64, f32::from(size.height) as f64)
        {
            // Measured from that display's own top-left corner (main_window_options).
            options.window_bounds = Some(WindowBounds::Windowed(Bounds {
                origin: point(px(x as f32), px(y as f32)),
                size,
            }));
            options.display_id = Some(DisplayId::new(display));
        }
    }
    options
}

/// Move a scripted window off screen where it still renders (unless `FDL_NOPARK`).
async fn park(ns_view: usize, cx: &mut AsyncApp) {
    let _ = ns_view;
    cx.background_executor()
        .timer(Duration::from_millis(800))
        .await;
    #[cfg(target_os = "macos")]
    if std::env::var_os("FDL_NOPARK").is_none() {
        // Opened parked already (`parked`): kept where it is when it renders there. Moving it
        // again had AppKit pull it onto the screen's edge, over the user's windows, for a moment.
        native::behind(ns_view);
        cx.background_executor()
            .timer(Duration::from_millis(250))
            .await;
        if native::off_screen(ns_view) {
            return;
        }
        if let Some(origin) = native::park_candidates(ns_view).into_iter().next() {
            native::place(ns_view, origin);
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
        }
        if !native::off_screen(ns_view) {
            eprintln!("devtools: no off-screen spot found; the window stays where AppKit put it");
        }
        eprintln!(
            "devtools: parked, occlusion visible: {}",
            native::is_visible(ns_view)
        );
    }
}

thread_local! { static WINDOWS: std::cell::RefCell<Vec<(AnyWindowHandle, usize)>> = const { std::cell::RefCell::new(Vec::new()) }; }

/// A window opened beside the main one during a scripted run (a document's
/// own window): parked like it, and reachable with `window <n>`.
pub fn opened(window: &mut Window, cx: &mut App) {
    if std::env::var_os("FDL_SCRIPT").is_none() {
        return;
    }
    #[cfg(target_os = "macos")]
    let Some(ns_view) = ns_view_of(window) else {
        return;
    };
    #[cfg(not(target_os = "macos"))]
    let ns_view = 0usize;
    WINDOWS.with(|w| w.borrow_mut().push((window.window_handle(), ns_view)));
    cx.spawn(async move |cx| park(ns_view, cx).await).detach();
}

/// The windows a script can play in, those closed since left out: the main one first.
fn script_windows(
    main: (AnyWindowHandle, usize),
    cx: &mut AsyncApp,
) -> Vec<(AnyWindowHandle, usize)> {
    let open: Vec<AnyWindowHandle> = cx.update(|cx| cx.windows());
    WINDOWS.with(|w| {
        w.borrow_mut().retain(|(h, _)| open.contains(h));
        std::iter::once(main)
            .chain(w.borrow().iter().copied().filter(|(h, _)| *h != main.0))
            .collect()
    })
}

pub fn start(window: &mut Window, cx: &mut App) {
    let Ok(path) = std::env::var("FDL_SCRIPT") else {
        return;
    };
    let Ok(script) = std::fs::read_to_string(&path) else {
        eprintln!("devtools: cannot read {path}");
        return;
    };
    let handle = window.window_handle();
    #[cfg(target_os = "macos")]
    let Some(ns_view) = ns_view_of(window) else {
        return;
    };
    #[cfg(not(target_os = "macos"))]
    let ns_view = 0usize;
    #[cfg(target_os = "macos")]
    native::no_app_nap();
    // One script per run: a window opened later (first launch's pages hand
    // over to the main window) becomes where the rest of it plays.
    CURRENT.with(|c| c.set(Some((handle, ns_view))));
    MAIN.with(|c| c.set(Some((handle, ns_view))));
    if RUNNING.swap(true, std::sync::atomic::Ordering::Relaxed) {
        cx.spawn(async move |cx| park(ns_view, cx).await).detach();
        return;
    }
    cx.spawn(async move |cx| {
        // `FDL_RECORD_START=<file.mp4>`: recording from the window's first frame, before the script starts.
        let mut recording: Option<std::rc::Rc<std::cell::Cell<bool>>> = std::env::var("FDL_RECORD_START").ok().map(|f| start_recording(handle, &f, cx));
        park(ns_view, cx).await;
        // Only leading whitespace is insignificant: `type ab ` types a trailing space.
        for line in script.lines().map(str::trim_start).filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
            let Some((handle, ns_view)) = CURRENT.with(|c| c.get()) else { break };
            let _ = ns_view;
            let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
            // `row` / `rrow` / `hoverrow <title>`, `anchor <name>`: the same step at that row's (or control's)
            // middle, looked up in a fresh frame. Not there: stop rather than click into nothing.
            let resolved;
            let (cmd, rest) = match cmd {
                "row" | "rrow" | "hoverrow" | "anchor" => {
                    let name = rest.trim();
                    let at = handle.update(cx, |root, window, cx| {
                        // This frame's rows only: a sidebar row or menu not drawn since stays out.
                        rows_begin(window);
                        window.refresh();
                        window.draw(cx).clear(cx);
                        if cmd != "anchor" { return row_center(window, name); }
                        let ws = root.downcast::<crate::app::Workspace>().map_err(|_| "no workspace window".to_string())?;
                        let b = ws.read(cx).folder_page.anchor(name).or_else(|| probed_anchor(window, name)).ok_or(format!("no anchor {name:?}"))?;
                        Ok((f32::from(b.center().x).round(), f32::from(b.center().y).round()))
                    }).unwrap_or_else(|e| Err(e.to_string()));
                    match at {
                        Ok((x, y)) => {
                            eprintln!("devtools: {cmd} {name:?} at {x} {y}");
                            resolved = format!("{x} {y}");
                            (match cmd { "rrow" => "rclick", "hoverrow" => "move", _ => "click" }, resolved.as_str())
                        }
                        Err(e) => {
                            eprintln!("devtools: {cmd}: {e}");
                            std::process::exit(3);
                        }
                    }
                }
                // `downat` / `dragat` / `upat` / `moveat <name> [fx fy]`: press, drag, release or move
                // at a point of a tracked control or sidebar row, `fx fy` of its width and height
                // from its top-left (default its middle). Not there: stop, as `anchor` does.
                "downat" | "dragat" | "upat" | "moveat" => {
                    let words: Vec<&str> = rest.split_whitespace().collect();
                    let frac = (words.len() >= 3).then(|| (words[words.len() - 2].parse::<f32>().ok(), words[words.len() - 1].parse::<f32>().ok())).and_then(|(x, y)| x.zip(y));
                    let name = if frac.is_some() { words[..words.len() - 2].join(" ") } else { words.join(" ") };
                    let (fx, fy) = frac.unwrap_or((0.5, 0.5));
                    let at = handle.update(cx, |root, window, cx| {
                        rows_begin(window);
                        window.refresh();
                        window.draw(cx).clear(cx);
                        let ws = root.downcast::<crate::app::Workspace>().map_err(|_| "no workspace window".to_string())?;
                        let b = ws.read(cx).folder_page.anchor(&name).or_else(|| probed_anchor(window, &name)).map_or_else(|| row_bounds(window, &name), Ok)?;
                        Ok((f32::from(b.left() + b.size.width * fx).round(), f32::from(b.top() + b.size.height * fy).round()))
                    }).unwrap_or_else(|e| Err(e.to_string()));
                    match at {
                        Ok((x, y)) => {
                            eprintln!("devtools: {cmd} {name:?} at {x} {y}");
                            resolved = format!("{x} {y}");
                            (match cmd { "downat" => "down", "dragat" => "dragto", "upat" => "up", _ => "move" }, resolved.as_str())
                        }
                        Err(e) => { eprintln!("devtools: {cmd}: {e}"); std::process::exit(3); }
                    }
                }
                "origin" => {
                    let at = match rest.trim() {
                        "window" => Ok((0., 0.)),
                        o => Err(format!("unknown origin {o:?}")),
                    };
                    match at {
                        Ok(o) => { eprintln!("devtools: origin {} at {} {}", rest.trim(), o.0, o.1); *ORIGIN.lock().unwrap() = o; continue }
                        Err(e) => { eprintln!("devtools: origin: {e}"); std::process::exit(3); }
                    }
                }
                // `window <n>`: play in that window from here on; `windows <n>`: that many are open.
                "window" | "windows" => {
                    let all = match MAIN.with(|c| c.get()) { Some(main) => script_windows(main, cx), None => vec![] };
                    let n: usize = rest.trim().parse().unwrap_or(usize::MAX);
                    if cmd == "windows" && all.len() == n { eprintln!("devtools: windows {n}"); continue }
                    if cmd == "window" && let Some(w) = all.get(n) {
                        CURRENT.with(|c| c.set(Some(*w)));
                        // Let it draw once before the steps that follow.
                        let _ = w.0.update(cx, |_, window, cx| { window.refresh(); window.draw(cx).clear(cx); });
                        eprintln!("devtools: window {n}");
                        continue
                    }
                    eprintln!("devtools: {cmd}: wanted {}, {} open", rest.trim(), all.len());
                    std::process::exit(3);
                }
                // `url <delu://…>`: a link handed over as the system hands one (`delu open`);
                // logs the block selected afterwards, if any.
                "url" => {
                    // `url @file`: the link another process wrote there meanwhile.
                    let link = match rest.trim().strip_prefix('@') { Some(f) => std::fs::read_to_string(f).unwrap_or_default().trim().to_string(), None => rest.trim().to_string() };
                    let picked = handle.update(cx, |root, window, cx| {
                        let ws = root.downcast::<crate::app::Workspace>().ok()?;
                        ws.update(cx, |w, cx| {
                            w.open_link(&link, window, cx);
                            let ed = w.editor.as_ref()?.read(cx);
                            let id = *ed.core.block_sel_ids().first()?;
                            delu_doc::block_ref::items(&ed.core.doc).into_iter().find(|it| it.block.id == id).map(|it| delu_doc::block_ref::text_of(it.block))
                        })
                    }).ok().flatten();
                    eprintln!("devtools: url selected {picked:?}");
                    continue
                }
                // `showing <title>`: the document (or folder page) in front has that title; else stop as `row` does.
                "showing" => {
                    let want = rest.trim();
                    let shown = handle.update(cx, |root, _, cx| {
                        let ws = root.downcast::<crate::app::Workspace>().ok()?;
                        let w = ws.read(cx);
                        let id = match w.view { crate::app::View::Doc => w.current.as_deref()?, crate::app::View::Folder => w.folder_current.as_deref()?, _ => return None };
                        w.entries.iter().find(|e| e.id == id).map(|e| e.title.trim().to_string())
                    }).ok().flatten();
                    if shown.as_deref() == Some(want) { eprintln!("devtools: showing {want:?}"); continue }
                    eprintln!("devtools: showing: wanted {want:?}, in front: {shown:?}");
                    std::process::exit(3);
                }
                // `frame`: logs the window's size and its sidebar (`frame <w> <h> sidebar <open> <width>`).
                "frame" => {
                    let at = handle.update(cx, |root, window, cx| {
                        let ws = root.downcast::<crate::app::Workspace>().ok()?;
                        let w = ws.read(cx);
                        let s = window.window_bounds().get_bounds().size;
                        Some(format!("{} {} sidebar {} {}", f32::from(s.width).round(), f32::from(s.height).round(), w.sidebar_open, w.sidebar_w(window).round()))
                    }).ok().flatten();
                    eprintln!("devtools: frame {}", at.as_deref().unwrap_or("none"));
                    continue
                }
                // `caret`: logs where the caret's line sits on the page (`caret <y> of <height>`).
                // `sel`: logs the caret's unit, offset, place and goal column (`sel <label> unit …`).
                "sel" => {
                    let at = handle.update(cx, |root, _, cx| {
                        let ws = root.downcast::<crate::app::Workspace>().ok()?;
                        Some(ws.read(cx).editor.as_ref()?.read(cx).sel_probe())
                    }).ok().flatten();
                    eprintln!("devtools: sel {} {}", rest.trim(), at.unwrap_or_else(|| "none".into()));
                    continue
                }
                "caret" => {
                    let at = handle.update(cx, |root, _, cx| {
                        let ws = root.downcast::<crate::app::Workspace>().ok()?;
                        ws.read(cx).editor.as_ref()?.read(cx).caret_probe()
                    }).ok().flatten();
                    match at { Some((y, h, top)) => eprintln!("devtools: caret {y:.1} of {h:.1} at {top:.1}"), None => eprintln!("devtools: caret none") }
                    continue
                }
                _ => { resolved = shifted(cmd, rest); (cmd, resolved.as_str()) }
            };
            if cmd == "wait" {
                // Draw invalidated frames ourselves: the display link stops
                // while the screen is locked, and nothing would render.
                let end = Instant::now() + Duration::from_millis(rest.trim().parse().unwrap_or(100));
                // `FDL_ANIMATE`: a frame every 16ms, as the display link would
                // draw them for animations, recorded as drawn. Timers can't
                // keep that pace with the display asleep, so the main thread
                // waits between frames itself.
                if std::env::var_os("FDL_ANIMATE").is_some() {
                    let _ = handle.update(cx, |_, window, cx| {
                        while Instant::now() < end {
                            let t = Instant::now();
                            window.refresh();
                            window.draw(cx).clear(cx);
                            RECORDING.with(|r| {
                                if let Some((start, tx)) = &*r.borrow()
                                    && let Ok((w, h, px)) = frame(window, cx)
                                {
                                    let _ = tx.send((start.elapsed().as_secs_f64(), w, h, px));
                                }
                            });
                            // Spinning: a sleep, too, oversleeps several times over.
                            while t.elapsed() < Duration::from_millis(16) && Instant::now() < end {
                                std::thread::yield_now();
                            }
                        }
                    });
                    continue;
                }
                // `FDL_FRAMES`: a frame every 8 ms as a 120 Hz display link would ask while something
                // animates, the main thread free in between for whatever else is due (unlike
                // `FDL_ANIMATE`, which holds it), so the frame log shows what lands among the frames.
                let pace = frames_on();
                while Instant::now() < end {
                    cx.background_executor().timer(Duration::from_millis(if pace { 8 } else { 16 }).min(end - Instant::now())).await;
                    let _ = handle.update(cx, |_, window, cx| {
                        if pace { window.refresh(); }
                        if window.needs_draw() {
                            let t = Instant::now();
                            window.draw(cx).clear(cx);
                            if pace { frame_log(format!("devtools: whole-draw {:.4} {:.2}", since_launch(t), t.elapsed().as_secs_f64() * 1e3)); }
                        }
                    });
                }
                flush_frames();
                continue;
            }
            // `burst name n`: n captures ~8ms apart, to catch transient frames.
            if cmd == "burst" {
                let (name, n) = rest.trim().split_once(' ').unwrap_or((rest.trim(), "10"));
                let dir = shots_dir();
                for i in 0..n.trim().parse().unwrap_or(10) {
                    let path = format!("{dir}/{name}-{i:02}.png");
                    let _ = handle.update(cx, |_, window, cx| capture(window, cx, &path));
                    cx.background_executor().timer(Duration::from_millis(8)).await;
                }
                continue;
            }
            // `idle <ms>`: nothing is sent for that long; frames are drawn only when the window asks for one
            // (as in `wait`). Logs how many times the window drew and what rendered, so a settled window
            // must say `draws 0`: `devtools: idle <ms>ms draws <n> renders {..} reused {..}`.
            if cmd == "idle" {
                let ms: u64 = rest.trim().parse().unwrap_or(5000);
                let before = gpui::render_counts::snapshot();
                let end = Instant::now() + Duration::from_millis(ms);
                while Instant::now() < end {
                    cx.background_executor().timer(Duration::from_millis(16).min(end - Instant::now())).await;
                    let _ = handle.update(cx, |_, window, cx| {
                        if window.needs_draw() {
                            window.draw(cx).clear(cx);
                        }
                    });
                }
                let d = gpui::render_counts::snapshot().since(&before);
                eprintln!("devtools: idle {ms}ms draws {} renders {} reused {}", d.draws, counts_text(&d.renders, 1), counts_text(&d.reused, 1));
                continue;
            }
            // `sleep <ms>`: let the platform loop run on its own (a visible window's display
            // link ticks and animations advance) without drawing anything ourselves, unlike
            // `wait`, which draws on a timer. The fps probe's scenarios are built on it.
            if cmd == "sleep" {
                let ms: u64 = rest.trim().parse().unwrap_or(100);
                cx.background_executor().timer(Duration::from_millis(ms)).await;
                continue;
            }
            if cmd == "framesreset" {
                gpui::render_counts::clear_frames();
                eprintln!("devtools: frames reset");
                continue;
            }
            // `frames <label>`: the Perf HUD ring's figures for the frames since the last
            // `framesreset` (see `frames_line`).
            if cmd == "frames" {
                let label = rest.trim().to_string();
                let line = handle
                    .update(cx, |_, window, cx| {
                        let mut buf = vec![
                            gpui::render_counts::FrameSample::default();
                            gpui::render_counts::FRAME_SAMPLES
                        ];
                        let n = gpui::render_counts::copy_frames(&mut buf);
                        frames_line(
                            &label,
                            &buf[..n],
                            window.refresh_interval(cx),
                            window.is_window_active(),
                            cx.power_mode(),
                            cx.thermal_state(),
                        )
                    })
                    .unwrap_or_else(|e| format!("frames {label} error {e:#}"));
                eprintln!("devtools: {line}");
                continue;
            }
            // `pace <ms> <n> <step...>`: run one step n times, ms apart, like input arriving
            // at that pace (timers between, so vsync-paced rendering at 120 Hz gets its frames
            // in between at 8 ms). The step is a normal script step (`type x`, `wheel ...`);
            // a `{a..b}` token walks a..b over the repetitions, `{i}` is the index.
            if cmd == "pace" {
                let mut it = rest.trim().splitn(3, ' ');
                let ms: u64 = it.next().unwrap_or("16").parse().unwrap_or(16);
                let count: usize = it.next().unwrap_or("1").parse().unwrap_or(1);
                let step = it.next().unwrap_or("noop").trim_start().to_string();
                for i in 0..count {
                    let f = if count > 1 { i as f32 / (count - 1) as f32 } else { 0. };
                    let expanded: String = {
                        let mut out = String::with_capacity(step.len());
                        let mut rest = step.as_str();
                        while let Some(open) = rest.find('{') {
                            out.push_str(&rest[..open]);
                            let Some(close) = rest[open..].find('}') else { break };
                            let token = &rest[open + 1..open + close];
                            if token == "i" {
                                out.push_str(&i.to_string());
                            } else if let Some((a, b)) = token.split_once("..") {
                                let (a, b): (f32, f32) = (
                                    a.trim().parse().unwrap_or(0.),
                                    b.trim().parse().unwrap_or(0.),
                                );
                                out.push_str(&format!("{:.1}", a + f * (b - a)));
                            } else {
                                out.push_str(&rest[open..=open + close]);
                            }
                            rest = &rest[open + close + 1..];
                        }
                        out.push_str(rest);
                        out
                    };
                    let (scmd, srest) = expanded.split_once(' ').unwrap_or((expanded.as_str(), ""));
                    #[cfg(target_os = "macos")]
                    let handled = mouse_step(ns_view, scmd, &nums(srest));
                    #[cfg(not(target_os = "macos"))]
                    let handled = false;
                    if !handled {
                        let (scmd2, srest2) = (scmd.to_string(), srest.to_string());
                        let _ = handle.update(cx, |_, window, cx| run(&scmd2, &srest2, window, cx));
                    }
                    cx.background_executor().timer(Duration::from_millis(ms)).await;
                }
                continue;
            }
            if cmd == "bench" {
                let (n, step) = rest.trim().split_once(' ').unwrap_or((rest.trim(), "noop"));
                let (scmd, srest) = step.split_once(' ').unwrap_or((step, ""));
                let mut samples = vec![];
                // `FDL_SUBMIT`: also encode the drawn scene for Metal and run it on the GPU (`render_to_image`, which waits
                // for the pixels and reads them back, so a floor of a few ms is the readback): same build, same scene,
                // compare runs.
                let submit_on = std::env::var_os("FDL_SUBMIT").is_some();
                let mut submits: Vec<f64> = vec![];
                // Renders and reuses over every step and frame of this bench (render_counts.rs).
                let counts0 = gpui::render_counts::snapshot();
                for _ in 0..n.parse().unwrap_or(20) {
                    // the step, then (its effects and observers through, as
                    // after a real event) the frame
                    let t0 = Instant::now();
                    let _ = handle.update(cx, |_, window, cx| {
                        BENCHING.store(true, std::sync::atomic::Ordering::Relaxed);
                        run(scmd, srest, window, cx);
                        BENCHING.store(false, std::sync::atomic::Ordering::Relaxed);
                    });
                    let t1 = Instant::now();
                    let _ = handle.update(cx, |_, window, cx| {
                        RENDER_NS.store(0, std::sync::atomic::Ordering::Relaxed);
                        ROOT_NS.store(0, std::sync::atomic::Ordering::Relaxed);
                        window.draw(cx).clear(cx);
                        let render = RENDER_NS.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6;
                        let root = ROOT_NS.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6;
                        let frame_ms = t1.elapsed().as_secs_f64() * 1e3;
                        if submit_on {
                            let t2 = Instant::now();
                            let _ = window.render_to_image();
                            submits.push(t2.elapsed().as_secs_f64() * 1e3);
                        }
                        samples.push(((t1 - t0).as_secs_f64() * 1e3, frame_ms, render, root));
                    });
                    cx.background_executor().timer(Duration::from_millis(10)).await;
                }
                let counts = gpui::render_counts::snapshot().since(&counts0);
                let stat = |f: fn(&(f64, f64, f64, f64)) -> f64| {
                    let mut v: Vec<f64> = samples.iter().map(f).collect();
                    v.sort_by(f64::total_cmp);
                    let at = |q: f64| v.get(((v.len() as f64 - 1.) * q).round() as usize).copied().unwrap_or(0.);
                    format!("p50 {:.2} p95 {:.2} p99 {:.2} max {:.2}", at(0.5), at(0.95), at(0.99), at(1.))
                };
                let submit_text = if submits.is_empty() {
                    String::new()
                } else {
                    submits.sort_by(f64::total_cmp);
                    let at = |q: f64| submits[((submits.len() as f64 - 1.) * q).round() as usize];
                    format!(" submit [p50 {:.2} p95 {:.2} max {:.2}]", at(0.5), at(0.95), at(1.))
                };
                let mean = samples.iter().map(|s| s.1).sum::<f64>() / samples.len().max(1) as f64;
                let drops = samples.iter().filter(|s| s.1 > 1000. / 60.).count();
                let drops120 = samples.iter().filter(|s| s.1 > 1000. / 120.).count();
                eprintln!(
                    "bench {step:?} x{}: frame mean {mean:.2} drops {drops} over 8.3 {drops120}: step [{}] frame [{}] editor render [{}] root render [{}] ms renders {} reused {} draws {}{submit_text}",
                    samples.len(),
                    stat(|s| s.0),
                    stat(|s| s.1),
                    stat(|s| s.2),
                    stat(|s| s.3),
                    counts_text(&counts.renders, samples.len()),
                    counts_text(&counts.reused, samples.len()),
                    counts.draws as f64 / samples.len().max(1) as f64
                );
                continue;
            }
            if frames_on() && matches!(cmd, "click" | "dclick" | "key") { *STEP.lock().unwrap() = Some((format!("{cmd} {}", rest.trim()), Instant::now())); }
            let quit = cmd == "quit";
            if cmd == "record" || (quit && recording.is_some()) {
                if let Some(stop) = recording.take() {
                    stop.set(true);
                    RECORDING.with(|r| *r.borrow_mut() = None);
                    *CURSOR_LOG.lock().unwrap() = None;
                    // Lets the writer drain and ffmpeg finish the file.
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                }
                if cmd == "record" && rest.trim() != "stop" {
                    recording = Some(start_recording(handle, rest.trim(), cx));
                }
                if !quit {
                    continue;
                }
            }
            if cmd == "caption" {
                let (x, y) = *POINTER.lock().unwrap();
                log_pointer(x, y, &format!("caption {}", rest.trim()));
                continue;
            }
            #[cfg(target_os = "macos")]
            if cmd == "glide" {
                let n = nums(rest);
                if n.len() >= 3 {
                    let (x0, y0) = *POINTER.lock().unwrap();
                    let steps = (n[2] / 16.).max(1.) as usize;
                    for i in 1..=steps {
                        let t = ease(i as f32 / steps as f32);
                        let (x, y) = (x0 + (n[0] - x0) * t, y0 + (n[1] - y0) * t);
                        native::send(ns_view, native::MOVED, x, y, 0);
                        log_pointer(x, y, "move");
                        cx.background_executor().timer(Duration::from_millis(16)).await;
                    }
                }
                continue;
            }
            if cmd == "scroll" {
                let n = nums(rest);
                if n.len() >= 4 {
                    let steps = (n[3] / 16.).max(1.) as usize;
                    let mut done = 0.;
                    for i in 1..=steps {
                        let to = n[2] * ease(i as f32 / steps as f32);
                        let event = ScrollEvent {
                            position: point(px(n[0]), px(n[1])),
                            // Positive dy scrolls the content up (reading on).
                            delta: ScrollDelta::Pixels(point(px(0.), px(done - to))),
                            ..Default::default()
                        };
                        done = to;
                        let _ = handle.update(cx, |_, window, cx| {
                            window.dispatch_event(PlatformInput::Scroll(event), cx);
                        });
                        cx.background_executor().timer(Duration::from_millis(16)).await;
                    }
                }
                continue;
            }
            #[cfg(target_os = "macos")]
            if cmd == "activate" {
                native::activate(ns_view);
                cx.background_executor().timer(Duration::from_millis(300)).await;
                continue;
            }
            #[cfg(target_os = "macos")]
            if cmd == "place2" {
                native::place_second(ns_view);
                cx.background_executor().timer(Duration::from_millis(500)).await;
                continue;
            }
            #[cfg(target_os = "macos")]
            if cmd == "nkey" {
                native::key(ns_view, rest.trim());
                cx.background_executor().timer(Duration::from_millis(120)).await;
                continue;
            }
            #[cfg(target_os = "macos")]
            if cmd == "mark" || cmd == "commit" {
                // A frame first, as one always comes between a click and a
                // person's typing: a click that opens a text field gets its
                // input handler when that paints, and text sent before it went nowhere.
                let _ = handle.update(cx, |_, window, cx| {
                    if window.needs_draw() {
                        window.draw(cx).clear(cx);
                    }
                });
                native::ime(ns_view, cmd == "commit", rest);
                cx.background_executor().timer(Duration::from_millis(120)).await;
                continue;
            }
            if cmd == "check-export-safety" {
                cx.update(|cx| {
                    let handle = cx.windows().into_iter().find_map(|w| w.downcast::<crate::app::Workspace>()).unwrap();
                    handle.update(cx, |ws, window, cx| ws.check_export_safety(window, cx)).unwrap();
                });
                continue;
            }
            // `filedrag x y a|b`, `filedrop x y`, `fileleave`: files dragged in from the Finder.
            if matches!(cmd, "filedrag" | "filedrop" | "fileleave") {
                let mut it = rest.trim().splitn(3, ' ');
                let x: f32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.);
                let y: f32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.);
                let at = point(px(x), px(y));
                if cmd == "filedrag" {
                    let paths: Vec<std::path::PathBuf> = it.next().unwrap_or("").split('|').filter(|p| !p.is_empty()).map(std::path::PathBuf::from).collect();
                    *FILE_DRAG.lock().unwrap() = Some(paths);
                }
                let paths = if cmd == "fileleave" { FILE_DRAG.lock().unwrap().take(); None } else { FILE_DRAG.lock().unwrap().clone() };
                let drop = cmd == "filedrop";
                cx.update(|cx| {
                    let handle = cx.windows().into_iter().find_map(|w| w.downcast::<crate::app::Workspace>()).unwrap();
                    handle.update(cx, |ws, window, cx| match paths {
                        // Over the sidebar the tree takes it; otherwise the page.
                        Some(p) if drop => { FILE_DRAG.lock().unwrap().take(); ws.file_drag_at(at, p.clone(), cx); ws.file_drop_paths(p, window, cx); }
                        Some(p) => { ws.file_drag_at(at, p, cx); }
                        None => cx.notify(),
                    }).unwrap();
                });
                continue;
            }
            if cmd == "mods" {
                let flag = |w: &str| match w { "shift" => 1u64 << 17, "ctrl" => 1 << 18, "alt" => 1 << 19, "cmd" => 1 << 20, _ => 0 };
                MODS.store(rest.split_whitespace().map(flag).fold(0, |a, b| a | b), std::sync::atomic::Ordering::Relaxed);
                continue;
            }
            if cmd == "check-priority" {
                let ws = handle.downcast::<crate::app::Workspace>().unwrap();
                ws.update(cx, |ws, window, cx| priority::step(rest, ws, window, cx)).unwrap();
                continue;
            }
            if cmd == "check-save-safety" {
                cx.update(|cx| crate::app::check_save_safety(rest.trim(), cx));
                continue;
            }
            #[cfg(target_os = "macos")]
            let handled = mouse_step(ns_view, cmd, &nums(rest));
            #[cfg(not(target_os = "macos"))]
            let handled = false;
            if !handled {
                let _ = handle.update(cx, |_, window, cx| run(cmd, rest, window, cx));
            }
            if quit {
                cx.update(|cx| cx.quit());
                return;
            }
            // Let the frame settle before the next step.
            cx.background_executor().timer(Duration::from_millis(120)).await;
        }
        // A script that ends without `quit` quits anyway, so no scripted
        // window is left behind; `FDL_KEEP_OPEN` keeps it to look at.
        if std::env::var_os("FDL_KEEP_OPEN").is_none() {
            if let Some(stop) = recording.take() {
                stop.set(true);
                RECORDING.with(|r| *r.borrow_mut() = None);
                *CURSOR_LOG.lock().unwrap() = None;
                cx.background_executor().timer(Duration::from_millis(300)).await;
            }
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

type Drawn = std::cell::RefCell<std::collections::HashMap<WindowId, Vec<(String, Bounds<Pixels>)>>>;

thread_local! {
    /// The sidebar rows drawn in each window's last frame: title, and the part of the row on screen.
    static ROWS: Drawn = Default::default();
    /// Controls that `anchor_probe` named, the same way (the app's own anchors are `FolderPage::anchor`).
    static ANCHORS: Drawn = Default::default();
}

/// The sidebar is being built for a new frame: forget the last one's rows.
pub fn rows_begin(window: &Window) {
    let id = window.window_handle().window_id();
    ROWS.with(|r| r.borrow_mut().insert(id, vec![]));
    ANCHORS.with(|r| r.borrow_mut().insert(id, vec![]));
}

fn probe(list: &'static std::thread::LocalKey<Drawn>, title: SharedString) -> Option<AnyElement> {
    Some(
        canvas(
            move |b, window, _| {
                let shown = window.content_mask().bounds.intersect(&b);
                if shown.size.width > px(2.) && shown.size.height > px(2.) {
                    list.with(|r| {
                        r.borrow_mut()
                            .entry(window.window_handle().window_id())
                            .or_default()
                            .push((title.to_string(), shown))
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element(),
    )
}

/// Put inside a (relative) sidebar row or menu item (`design::MenuItem` does): records where
/// `title`'s row is drawn, for `row` and friends.
pub fn row_probe(title: impl Into<SharedString>) -> Option<AnyElement> {
    probe(&ROWS, title.into())
}

/// `FDL_FRAMES`: every frame of a window logs when it began (seconds since launch), how long it
/// took from the root's render to its last paint, and the gap since the frame before:
/// `devtools: frame-time <t> draw <ms> gap <ms>`. With it, `span` logs main-thread work over 1 ms
/// (`devtools: busy <what> at <t> <ms>`), so a dropped frame can be lined up with what ran then.
fn frames_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("FDL_FRAMES").is_some();
        #[cfg(target_os = "macos")]
        if on {
            native::no_nap();
        }
        on
    })
}
fn since_launch(t: Instant) -> f64 {
    static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    t.duration_since(*T0.get_or_init(Instant::now))
        .as_secs_f64()
}
thread_local! { static FRAME: std::cell::Cell<(Option<Instant>, Option<Instant>)> = const { std::cell::Cell::new((None, None)) }; }
thread_local! { static FRAME_INSTR: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
/// Instructions this process has retired (macOS; 0 elsewhere): a frame's cost that, unlike its
/// time, does not depend on the core it ran on or on what else the machine is doing.
fn instructions() -> u64 {
    #[cfg(target_os = "macos")]
    // SAFETY: `buf` is a live 64-u64 stack buffer the call fills on success.
    unsafe {
        unsafe extern "C" {
            fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
        }
        // rusage_info_v4: a 16-byte uuid, then u64s; ri_instructions is the 30th.
        let mut buf = [0u64; 64];
        if proc_pid_rusage(std::process::id() as i32, 4, buf.as_mut_ptr()) == 0 {
            return buf[2 + 29];
        }
    }
    0
}
/// The lines are kept and written out between frames (`flush_frames`): writing to the log as each
/// frame ends took about a millisecond of the frame.
static FRAME_LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn frame_log(line: String) {
    FRAME_LOG.lock().unwrap().push(line);
}
fn flush_frames() {
    let lines = std::mem::take(&mut *FRAME_LOG.lock().unwrap());
    if !lines.is_empty() {
        use std::io::Write;
        let _ = std::io::stderr().write_all((lines.join("\n") + "\n").as_bytes());
    }
}

/// A click or key just sent (`FDL_FRAMES`): the next frame logs how long after it it was
/// painted (`devtools: step <step> to frame <ms>`), the handler's work included.
static STEP: Mutex<Option<(String, Instant)>> = Mutex::new(None);
static FIRST_FRAME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Called first thing in the root's render.
pub fn frame_begin() {
    if frames_on() {
        FRAME_INSTR.with(|i| i.set(instructions()));
        FRAME.with(|f| f.set((Some(Instant::now()), f.get().1)));
    }
}

/// The root's last child: paints after the rest of the window.
pub fn frame_probe() -> Option<AnyElement> {
    if !frames_on() {
        return None;
    }
    Some(
        canvas(
            |_, _, _| {},
            |_, _, _, _| {
                FRAME.with(|f| {
                    let (Some(t0), last) = f.get() else { return };
                    let gap = last.map_or(0., |l| t0.duration_since(l).as_secs_f64() * 1e3);
                    let instr =
                        instructions().saturating_sub(FRAME_INSTR.with(|i| i.get())) as f64 / 1e6;
                    // The first frame at once, with the wall clock, for timing a launch from outside.
                    if FIRST_FRAME.swap(false, std::sync::atomic::Ordering::Relaxed) {
                        let epoch = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0., |d| d.as_secs_f64() * 1e3);
                        eprintln!(
                            "devtools: first-frame epoch-ms {epoch:.1} draw {:.2}",
                            t0.elapsed().as_secs_f64() * 1e3
                        );
                    }
                    if let Some((step, at)) = STEP.lock().unwrap().take() {
                        frame_log(format!(
                            "devtools: step {step} to frame {:.2}",
                            at.elapsed().as_secs_f64() * 1e3
                        ));
                    }
                    frame_log(format!(
                        "devtools: frame-time {:.4} draw {:.2} gap {gap:.2} minstr {instr:.2}",
                        since_launch(t0),
                        t0.elapsed().as_secs_f64() * 1e3
                    ));
                    f.set((None, Some(t0)));
                })
            },
        )
        .absolute()
        .size_0()
        .into_any_element(),
    )
}

/// Times main-thread work for `FDL_FRAMES` until dropped.
pub struct Span(&'static str, Instant);
impl Drop for Span {
    fn drop(&mut self) {
        let ms = self.1.elapsed().as_secs_f64() * 1e3;
        if ms > 1. {
            frame_log(format!(
                "devtools: busy {} at {:.4} {ms:.2}",
                self.0,
                since_launch(self.1)
            ));
        }
    }
}
pub fn span(what: &'static str) -> Option<Span> {
    frames_on().then(|| Span(what, Instant::now()))
}

/// Put inside a (relative) control to click by `anchor <name>`, where the app keeps no anchor
/// of its own (外观's font pickers, a downloaded font's delete button).
pub fn anchor_probe(name: impl Into<SharedString>) -> Option<AnyElement> {
    probe(&ANCHORS, name.into())
}

/// The middle of the control `anchor_probe` named `name` in this frame.
fn probed_anchor(window: &Window, name: &str) -> Option<Bounds<Pixels>> {
    ANCHORS.with(|r| {
        r.borrow()
            .get(&window.window_handle().window_id())
            .and_then(|v| v.iter().find(|(t, _)| t == name).map(|(_, b)| *b))
    })
}

/// The titles of the rows drawn in the window's last frame, for tests.
#[cfg(test)]
pub fn shown_rows(window: &Window) -> Vec<String> {
    ROWS.with(|r| {
        r.borrow()
            .get(&window.window_handle().window_id())
            .map_or_else(Vec::new, |v| v.iter().map(|(t, _)| t.clone()).collect())
    })
}

/// The middle of the topmost sidebar row titled `title` in the window's last frame.
fn row_center(window: &Window, title: &str) -> Result<(f32, f32), String> {
    row_bounds(window, title).map(|b| {
        (
            f32::from(b.center().x).round(),
            f32::from(b.center().y).round(),
        )
    })
}

/// The topmost sidebar row titled `title` in the window's last frame.
fn row_bounds(window: &Window, title: &str) -> Result<Bounds<Pixels>, String> {
    ROWS.with(|r| {
        let r = r.borrow();
        let rows = r
            .get(&window.window_handle().window_id())
            .map_or(&[][..], |v| &v[..]);
        rows.iter()
            .filter(|(t, _)| t == title)
            .min_by(|a, b| a.1.origin.y.partial_cmp(&b.1.origin.y).unwrap())
            .map(|(_, b)| *b)
            .ok_or_else(|| {
                format!(
                    "no sidebar row or menu item titled {title:?}; shown: {:?}",
                    rows.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>()
                )
            })
    })
}

/// `rest` of a step with its points moved by `ORIGIN`: the first point of the pointer and file steps,
/// both of `drag`'s, the inner step of `bench`. Offsets (`dragby`, wheel deltas) stay as written.
fn shifted(cmd: &str, rest: &str) -> String {
    let (ox, oy) = *ORIGIN.lock().unwrap();
    if (ox, oy) == (0., 0.) {
        return rest.to_string();
    }
    let points = match cmd {
        "move" | "click" | "dclick" | "rclick" | "down" | "dragto" | "up" | "mdown" | "mdragto"
        | "mup" | "wheel" | "pinch" | "glide" | "scroll" | "filedrag" | "filedrop" => 1,
        "drag" => 2,
        "bench" => {
            let (n, step) = rest.trim().split_once(' ').unwrap_or((rest.trim(), ""));
            let (scmd, srest) = step.split_once(' ').unwrap_or((step, ""));
            return format!("{n} {scmd} {}", shifted(scmd, srest));
        }
        _ => 0,
    };
    if points == 0 {
        return rest.to_string();
    }
    let mut out = vec![];
    let mut tail = rest.trim_start();
    for i in 0..points * 2 {
        let (v, t) = tail.split_once(' ').unwrap_or((tail, ""));
        let Ok(v) = v.parse::<f32>() else { break };
        out.push((v + if i % 2 == 0 { ox } else { oy }).to_string());
        tail = t.trim_start();
    }
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out.join(" ")
}

fn nums(s: &str) -> Vec<f32> {
    s.split_whitespace()
        .filter_map(|n| n.parse().ok())
        .collect()
}

/// Mouse input goes through AppKit (the GPUI view's NSResponder methods) so
/// it takes the same path as real events; it must run outside of any `App` borrow.
#[cfg(target_os = "macos")]
mod native {
    use core_graphics::geometry::{CGPoint, CGRect};
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};

    /// Scripted windows stay where they are put: AppKit pulls a titled window ordered in mostly off
    /// screen back onto the nearest display, with its opening animation, so each launch showed over
    /// the user's windows until `park` moved it out again. GPUI's window class gets
    /// `constrainFrameRect:toScreen:` that keeps the frame, and no animation. Scripts only.
    pub fn keep_windows_off_screen() {
        use objc::runtime::{Class, Sel, class_addMethod};
        extern "C" fn keep(_: &Object, _: Sel, frame: CGRect, _: *mut Object) -> CGRect {
            frame
        }
        extern "C" fn no_animation(_: &Object, _: Sel) -> isize {
            2
        } // NSWindowAnimationBehaviorNone
        // SAFETY: each class is a live GPUI window class; the IMPs match the
        // selectors' signatures and type encodings.
        unsafe {
            for name in ["GPUIWindow", "GPUIPanel"] {
                let Some(cls) = Class::get(name) else {
                    continue;
                };
                let cls = cls as *const Class as *mut Class;
                type Keep = extern "C" fn(&Object, Sel, CGRect, *mut Object) -> CGRect;
                type NoAnimation = extern "C" fn(&Object, Sel) -> isize;
                class_addMethod(
                    cls,
                    sel!(constrainFrameRect:toScreen:),
                    std::mem::transmute::<Keep, objc::runtime::Imp>(keep),
                    c"{CGRect={CGPoint=dd}{CGSize=dd}}@:{CGRect={CGPoint=dd}{CGSize=dd}}@".as_ptr(),
                );
                class_addMethod(
                    cls,
                    sel!(animationBehavior),
                    std::mem::transmute::<NoAnimation, objc::runtime::Imp>(no_animation),
                    c"q@:".as_ptr(),
                );
            }
        }
    }

    pub const MOVED: u64 = 5;

    /// `FDL_FRAMES`: keeps App Nap off the scripted (never active) app, as the user's own use
    /// does for the app in front, so its timers keep their time and frames come when asked.
    pub fn no_nap() {
        // NSActivityUserInitiated | NSActivityLatencyCritical
        let options: u64 = 0x00FFFFFF | 0xFF00000000;
        // SAFETY: processInfo is the singleton; the token is retained for the process lifetime.
        unsafe {
            let info: *mut Object = msg_send![class!(NSProcessInfo), processInfo];
            let reason: *mut Object =
                msg_send![class!(NSString), stringWithUTF8String: c"frame timing".as_ptr()];
            let token: *mut Object =
                msg_send![info, beginActivityWithOptions: options reason: reason];
            let _: *mut Object = msg_send![token, retain];
        }
    }
    pub const LEFT_DOWN: u64 = 1;
    pub const LEFT_UP: u64 = 2;
    pub const RIGHT_DOWN: u64 = 3;
    pub const RIGHT_UP: u64 = 4;
    pub const LEFT_DRAGGED: u64 = 6;
    pub const OTHER_DOWN: u64 = 25;
    pub const OTHER_UP: u64 = 26;
    pub const OTHER_DRAGGED: u64 = 27;

    /// Places scripted windows almost entirely past a screen edge that has no
    /// neighbouring display, so they neither cover the user's windows nor get
    /// covered (fully occluded windows stop rendering). Returns the candidate
    /// origins, best first: the rightmost spot first, so with several displays
    /// the sliver sits on the outer edge of the rightmost one rather than under
    /// the windows on the main display. The caller tries them until one stays
    /// visible (a sliver behind the Dock counts as occluded).
    pub fn park_candidates(ns_view: usize) -> Vec<CGPoint> {
        // SAFETY: `ns_view` is this window's NSView; its window is live for the call.
        let w: CGRect = unsafe {
            let win: *mut Object = msg_send![ns_view as *mut Object, window];
            msg_send![win, frame]
        };
        spots(w.size.width, w.size.height)
            .into_iter()
            .map(|(_, o)| o)
            .collect()
    }

    /// Where a scripted window of this size opens (the first of `park_candidates`):
    /// the display's id and the top-left corner measured from that display's top-left.
    pub fn open_spot(ww: f64, wh: f64) -> Option<(u64, f64, f64)> {
        let (screen, o) = spots(ww, wh).into_iter().next()?;
        // SAFETY: `screen` indexes the same screens list `spots` enumerated.
        unsafe {
            let list: *mut Object = msg_send![class!(NSScreen), screens];
            let sc: *mut Object = msg_send![list, objectAtIndex: screen];
            let f: CGRect = msg_send![sc, frame];
            let info: *mut Object = msg_send![sc, deviceDescription];
            let key: *mut Object =
                msg_send![class!(NSString), stringWithUTF8String: c"NSScreenNumber".as_ptr()];
            let number: *mut Object = msg_send![info, objectForKey: key];
            if number.is_null() {
                return None;
            }
            let id: u32 = msg_send![number, unsignedIntValue];
            // AppKit's y runs up from the main display's bottom; GPUI's down from the display's top.
            Some((
                id as u64,
                o.x - f.origin.x,
                f.origin.y + f.size.height - (o.y + wh),
            ))
        }
    }

    /// `park_candidates` for a window of `ww` × `wh`, each with the index of its screen.
    fn spots(ww: f64, wh: f64) -> Vec<(usize, CGPoint)> {
        use core_graphics::geometry::CGSize;
        // Wholly past the edge: no sliver shows. The bench draws each frame synchronously
        // (`window.draw`), so it needs no display-link callback, which an occluded window loses.
        const SLIVER: f64 = 0.;
        fn intersects(a: &CGRect, b: &CGRect) -> bool {
            a.origin.x < b.origin.x + b.size.width
                && b.origin.x < a.origin.x + a.size.width
                && a.origin.y < b.origin.y + b.size.height
                && b.origin.y < a.origin.y + a.size.height
        }
        // SAFETY: every index comes from this list's own count.
        unsafe {
            let list: *mut Object = msg_send![class!(NSScreen), screens];
            let n: usize = msg_send![list, count];
            let screens: Vec<CGRect> = (0..n)
                .map(|i| {
                    let sc: *mut Object = msg_send![list, objectAtIndex: i];
                    let f: CGRect = msg_send![sc, frame];
                    f
                })
                .collect();
            let mut out = vec![];
            for (i, s) in screens.iter().enumerate() {
                let (sx, sy, sw, sh) = (s.origin.x, s.origin.y, s.size.width, s.size.height);
                let mid_y = sy + (sh - wh) / 2.;
                for o in [
                    CGPoint::new(sx + sw - SLIVER, mid_y),
                    CGPoint::new(sx - ww + SLIVER, mid_y),
                    // Bottom corners first: a centred Dock hides the middle.
                    CGPoint::new(sx, sy - wh + SLIVER),
                    CGPoint::new(sx + sw - ww, sy - wh + SLIVER),
                    CGPoint::new(sx + (sw - ww) / 2., sy - wh + SLIVER),
                ] {
                    let r = CGRect::new(&o, &CGSize::new(ww, wh));
                    if !screens
                        .iter()
                        .enumerate()
                        .any(|(j, f)| j != i && intersects(&r, f))
                    {
                        out.push((i, o));
                    }
                }
            }
            out.sort_by(|a, b| b.1.x.total_cmp(&a.1.x));
            out
        }
    }

    /// `place` with the origin given as the top-left corner in screen
    /// coordinates (y down from the main display's top).
    pub fn place_top_left(ns_view: usize, x: f64, y: f64) {
        // SAFETY: `ns_view` is this window's NSView; its window is live for the call.
        unsafe {
            let win: *mut Object = msg_send![ns_view as *mut Object, window];
            let frame: CGRect = msg_send![win, frame];
            let list: *mut Object = msg_send![class!(NSScreen), screens];
            let main: *mut Object = msg_send![list, objectAtIndex: 0usize];
            let screen: CGRect = msg_send![main, frame];
            place(
                ns_view,
                CGPoint::new(x, screen.size.height - y - frame.size.height),
            );
        }
    }

    pub fn place(ns_view: usize, origin: CGPoint) {
        behind(ns_view);
        // SAFETY: `ns_view` is this window's NSView; its window is live for the call.
        unsafe {
            let win: *mut Object = msg_send![ns_view as *mut Object, window];
            let _: () = msg_send![win, setFrameOrigin: origin];
        }
    }

    /// Moves the window to the second screen's top-left area (the fps probe's fallback when
    /// the main display is covered by another app: an occluded window gets no display-link
    /// ticks at all). No-op with fewer than two screens.
    pub fn place_second(ns_view: usize) {
        // SAFETY: `count` is checked ≥ 2 before `objectAtIndex: 1`.
        unsafe {
            let view = ns_view as *mut Object;
            let win: *mut Object = msg_send![view, window];
            let screens: *mut Object = msg_send![class!(NSScreen), screens];
            let count: usize = msg_send![screens, count];
            if count < 2 {
                return;
            }
            let screen: *mut Object = msg_send![screens, objectAtIndex: 1usize];
            let frame: CGRect = msg_send![screen, frame];
            let win_frame: CGRect = msg_send![win, frame];
            let origin = CGPoint::new(
                frame.origin.x + 40.,
                frame.origin.y + frame.size.height - win_frame.size.height - 40.,
            );
            let _: () = msg_send![win, setFrameOrigin: origin];
        }
    }

    /// A parked window stays out of the user's way: an ordinary level (it never floats over
    /// anything), only the Space it opened on (NSWindowCollectionBehaviorDefault, so it neither
    /// joins every desktop nor full-screen Spaces: that showed it over the owner's work), out of the
    /// window cycle, kept when the app deactivates, and ordered to the back. Nothing here makes the
    /// window key or activates the app. Zed's pattern for a window that must not take over: gpui_macos
    /// `window.rs` opens with `orderFront` (no `makeKey`) when `focus` is false and keeps the
    /// normal level for ordinary windows (only popups and floating panels get another level).
    pub fn behind(ns_view: usize) {
        // SAFETY: `ns_view` is this window's NSView; its window is live for the call.
        unsafe {
            let win: *mut Object = msg_send![ns_view as *mut Object, window];
            let _: () = msg_send![win, setLevel: 0isize]; // NSNormalWindowLevel
            // NSWindowCollectionBehaviorDefault | ignoresCycle
            let _: () = msg_send![win, setCollectionBehavior: (1usize << 6)];
            let _: () = msg_send![win, setHidesOnDeactivate: false];
            let nil: *mut Object = std::ptr::null_mut();
            let _: () = msg_send![win, orderBack: nil];
        }
    }

    /// The scripted app is an accessory: no Dock icon or menu bar, and nothing a script does
    /// (a click, a key) makes it the active app. Windows still draw and take scripted input,
    /// which reaches the view directly, not through the window server.
    pub fn accessory() {
        // SAFETY: sharedApplication is the AppKit singleton.
        unsafe {
            let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
            let _: bool = msg_send![app, setActivationPolicy: 1isize]; // NSApplicationActivationPolicyAccessory
        }
    }

    /// Most of the window is past every display's edge (a sliver at most shows).
    pub fn off_screen(ns_view: usize) -> bool {
        // SAFETY: `ns_view` is this window's NSView; indices come from this list's count.
        unsafe {
            let win: *mut Object = msg_send![ns_view as *mut Object, window];
            let w: CGRect = msg_send![win, frame];
            let list: *mut Object = msg_send![class!(NSScreen), screens];
            let n: usize = msg_send![list, count];
            let shown: f64 = (0..n)
                .map(|i| {
                    let sc: *mut Object = msg_send![list, objectAtIndex: i];
                    let f: CGRect = msg_send![sc, frame];
                    let x = (w.origin.x + w.size.width).min(f.origin.x + f.size.width)
                        - w.origin.x.max(f.origin.x);
                    let y = (w.origin.y + w.size.height).min(f.origin.y + f.size.height)
                        - w.origin.y.max(f.origin.y);
                    x.max(0.) * y.max(0.)
                })
                .sum();
            shown < 0.1 * w.size.width * w.size.height
        }
    }

    /// Opts out of App Nap, which otherwise stretches timers to ~1s while
    /// the (unfocused, mostly off-screen) window is scripted.
    pub fn no_app_nap() {
        // SAFETY: processInfo is the singleton; `text` is a live &str copied by
        // initWithBytes, and the activity token is retained for the process lifetime.
        unsafe {
            let info: *mut Object = msg_send![class!(NSProcessInfo), processInfo];
            let reason: *mut Object = msg_send![class!(NSString), alloc];
            let text = "scripted UI run";
            let reason: *mut Object =
                msg_send![reason, initWithBytes: text.as_ptr() length: text.len() encoding: 4usize];
            // NSActivityUserInitiatedAllowingIdleSystemSleep | NSActivityLatencyCritical
            let activity: *mut Object = msg_send![info, beginActivityWithOptions: 0x00EF_FFFFu64 | 0xFF_0000_0000u64 reason: reason];
            let _: *mut Object = msg_send![activity, retain]; // held for the process lifetime
        }
    }

    pub fn is_visible(ns_view: usize) -> bool {
        const NS_WINDOW_OCCLUSION_STATE_VISIBLE: u64 = 1 << 1;
        // SAFETY: `ns_view` is this window's NSView; its window is live for the call.
        unsafe {
            let win: *mut Object = msg_send![ns_view as *mut Object, window];
            let state: u64 = msg_send![win, occlusionState];
            state & NS_WINDOW_OCCLUSION_STATE_VISIBLE != 0
        }
    }

    /// IME composition through the view's NSTextInputClient methods:
    /// `mark` = setMarkedText (pinyin in progress), `commit` = insertText.
    pub fn ime(ns_view: usize, commit: bool, text: &str) {
        #[repr(C)]
        struct NSRange {
            location: usize,
            length: usize,
        }
        // SAFETY: NSRange is two NSUInteger fields, matching "{_NSRange=QQ}".
        unsafe impl objc::Encode for NSRange {
            fn encode() -> objc::Encoding {
                unsafe { objc::Encoding::from_str("{_NSRange=QQ}") }
            }
        }
        // SAFETY: `view` is this window's NSView; `text` is a live &str copied by initWithBytes.
        unsafe {
            let view = ns_view as *mut Object;
            let s: *mut Object = msg_send![class!(NSString), alloc];
            let s: *mut Object = msg_send![s,
                initWithBytes: text.as_ptr()
                length: text.len()
                encoding: 4usize]; // NSUTF8StringEncoding
            let none = NSRange {
                location: isize::MAX as usize,
                length: 0,
            }; // NSNotFound (NSIntegerMax)
            if commit {
                let _: () = msg_send![view, insertText: s replacementRange: none];
            } else {
                let n = text.encode_utf16().count();
                let sel = NSRange {
                    location: n,
                    length: 0,
                };
                let _: () =
                    msg_send![view, setMarkedText: s selectedRange: sel replacementRange: none];
            }
        }
    }

    /// Makes the window key in the active app, so the input method serves it.
    /// Only for IME checks: it takes focus from whatever the user is doing.
    pub fn activate(ns_view: usize) {
        // SAFETY: the view's window and sharedApplication are live for the call.
        unsafe {
            let win: *mut Object = msg_send![ns_view as *mut Object, window];
            let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
            let _: bool = msg_send![app, setActivationPolicy: 0isize]; // NSApplicationActivationPolicyRegular
            let _: () = msg_send![app, activateIgnoringOtherApps: true];
            let nil: *mut Object = std::ptr::null_mut();
            let _: () = msg_send![win, makeKeyAndOrderFront: nil];
        }
    }

    /// Key down + up for a lowercase letter, delivered to the view's
    /// `keyDown:` so it goes through `interpretKeyEvents:` and the input method.
    pub fn key(ns_view: usize, letter: &str) {
        const CODES: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
        let Some(code) = CODES.find(letter) else {
            return;
        };
        // SAFETY: `view` is this window's NSView; `letter` is a live &str copied by initWithBytes.
        unsafe {
            let view = ns_view as *mut Object;
            let win: *mut Object = msg_send![view, window];
            let number: isize = msg_send![win, windowNumber];
            let nil: *mut Object = std::ptr::null_mut();
            let s: *mut Object = msg_send![class!(NSString), alloc];
            let s: *mut Object =
                msg_send![s, initWithBytes: letter.as_ptr() length: letter.len() encoding: 4usize];
            for (kind, sel) in [(10u64, true), (11u64, false)] {
                let ev: *mut Object = msg_send![class!(NSEvent),
                    keyEventWithType: kind
                    location: CGPoint::new(0., 0.)
                    modifierFlags: 0u64
                    timestamp: 0f64
                    windowNumber: number
                    context: nil
                    characters: s
                    charactersIgnoringModifiers: s
                    isARepeat: false
                    keyCode: code as u16];
                if sel {
                    let _: () = msg_send![view, keyDown: ev];
                } else {
                    let _: () = msg_send![view, keyUp: ev];
                }
            }
        }
    }

    pub fn send(ns_view: usize, kind: u64, x: f32, y: f32, clicks: i64) {
        // SAFETY: `view` is this window's NSView; the events are fresh
        // autoreleased NSEvents delivered once to the view.
        unsafe {
            let view = ns_view as *mut Object;
            let win: *mut Object = msg_send![view, window];
            let frame: CGRect = msg_send![view, frame];
            let loc = CGPoint::new(x as f64, frame.size.height - y as f64);
            let number: isize = msg_send![win, windowNumber];
            let nil: *mut Object = std::ptr::null_mut();
            let ev: *mut Object = msg_send![class!(NSEvent),
                mouseEventWithType: kind
                location: loc
                modifierFlags: super::MODS.load(std::sync::atomic::Ordering::Relaxed)
                timestamp: 0f64
                windowNumber: number
                context: nil
                eventNumber: 0isize
                clickCount: clicks
                pressure: 1.0f32];
            // the middle button: `mouseEventWithType` leaves the button
            // number 0 (left); set it on the CGEvent and rebuild the NSEvent
            let ev: *mut Object = if matches!(kind, OTHER_DOWN | OTHER_UP | OTHER_DRAGGED) {
                unsafe extern "C" {
                    fn CGEventSetIntegerValueField(
                        event: *mut std::ffi::c_void,
                        field: u32,
                        value: i64,
                    );
                }
                let cg: *mut std::ffi::c_void = msg_send![ev, CGEvent];
                CGEventSetIntegerValueField(cg, 3, 2); // kCGMouseEventButtonNumber
                msg_send![class!(NSEvent), eventWithCGEvent: cg]
            } else {
                ev
            };
            // Deliver straight to the view: going through `-[NSWindow sendEvent:]`
            // would require the window to be key, i.e. steal focus from the user.
            match kind {
                LEFT_DOWN => msg_send![view, mouseDown: ev],
                LEFT_UP => msg_send![view, mouseUp: ev],
                RIGHT_DOWN => msg_send![view, rightMouseDown: ev],
                RIGHT_UP => msg_send![view, rightMouseUp: ev],
                LEFT_DRAGGED => msg_send![view, mouseDragged: ev],
                OTHER_DOWN => msg_send![view, otherMouseDown: ev],
                OTHER_UP => msg_send![view, otherMouseUp: ev],
                OTHER_DRAGGED => msg_send![view, otherMouseDragged: ev],
                _ => msg_send![view, mouseMoved: ev],
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn ns_view_of(window: &Window) -> Option<usize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::AppKit(h) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    Some(h.ns_view.as_ptr() as usize)
}

/// Returns true when the step was a mouse step (handled natively).
#[cfg(target_os = "macos")]
fn mouse_step(view: usize, cmd: &str, n: &[f32]) -> bool {
    use native::*;
    if n.len() >= 2 && matches!(cmd, "move" | "click" | "dclick" | "rclick") {
        log_pointer(n[0], n[1], if cmd == "move" { "move" } else { "click" });
    }
    match cmd {
        "move" if n.len() >= 2 => send(view, MOVED, n[0], n[1], 0),
        "click" if n.len() >= 2 => {
            send(view, MOVED, n[0], n[1], 0);
            send(view, LEFT_DOWN, n[0], n[1], 1);
            send(view, LEFT_UP, n[0], n[1], 1);
        }
        "dclick" if n.len() >= 2 => {
            send(view, LEFT_DOWN, n[0], n[1], 1);
            send(view, LEFT_UP, n[0], n[1], 1);
            send(view, LEFT_DOWN, n[0], n[1], 2);
            send(view, LEFT_UP, n[0], n[1], 2);
        }
        "drag" if n.len() >= 4 => {
            send(view, MOVED, n[0], n[1], 0);
            send(view, LEFT_DOWN, n[0], n[1], 1);
            for i in 1..=8 {
                let t = i as f32 / 8.;
                send(
                    view,
                    LEFT_DRAGGED,
                    n[0] + (n[2] - n[0]) * t,
                    n[1] + (n[3] - n[1]) * t,
                    1,
                );
            }
            send(view, LEFT_UP, n[2], n[3], 1);
        }
        // Step-by-step drags, so frames render (and shots land) mid-drag. An
        // optional third number is the click count ("down x y 2": a double
        // click's second press, with frames in between).
        "down" if n.len() >= 2 => {
            *DRAG_AT.lock().unwrap() = (n[0], n[1]);
            send(view, MOVED, n[0], n[1], 0);
            send(
                view,
                LEFT_DOWN,
                n[0],
                n[1],
                n.get(2).map_or(1, |c| *c as i64),
            );
        }
        "dragto" if n.len() >= 2 => {
            *DRAG_AT.lock().unwrap() = (n[0], n[1]);
            send(view, LEFT_DRAGGED, n[0], n[1], 1)
        }
        // `dragby dx dy`: one drag step from the last `down` / `dragto` /
        // `dragby` point (so `bench 30 dragby 3 0` times a moving drag).
        "dragby" if n.len() >= 2 => {
            let (x, y) = {
                let mut d = DRAG_AT.lock().unwrap();
                d.0 += n[0];
                d.1 += n[1];
                *d
            };
            send(view, LEFT_DRAGGED, x, y, 1)
        }
        // `place x y`: the window's top-left at screen point (x, y) of the main
        // display, floating (for desktop shots; see tools/harness/README.md).
        "place" if n.len() >= 2 => place_top_left(view, n[0] as f64, n[1] as f64),
        "up" if n.len() >= 2 => send(view, LEFT_UP, n[0], n[1], n.get(2).map_or(1, |c| *c as i64)),
        // the middle button (the wheel pressed): `mdown`, `mdragto`, `mup`
        "mdown" if n.len() >= 2 => {
            send(view, MOVED, n[0], n[1], 0);
            send(view, OTHER_DOWN, n[0], n[1], 1)
        }
        "mdragto" if n.len() >= 2 => send(view, OTHER_DRAGGED, n[0], n[1], 1),
        "mup" if n.len() >= 2 => send(view, OTHER_UP, n[0], n[1], 1),
        _ => return false,
    }
    true
}

fn run(cmd: &str, rest: &str, window: &mut Window, cx: &mut App) {
    match cmd {
        "move" | "dragto" | "dragby" if BENCHING.load(std::sync::atomic::Ordering::Relaxed) => {
            let n = nums(rest);
            if n.len() >= 2 {
                let (x, y) = match cmd {
                    "move" => (n[0], n[1]),
                    "dragto" => {
                        *DRAG_AT.lock().unwrap() = (n[0], n[1]);
                        (n[0], n[1])
                    }
                    _ => {
                        let mut d = DRAG_AT.lock().unwrap();
                        d.0 += n[0];
                        d.1 += n[1];
                        *d
                    }
                };
                let pressed_button = (cmd != "move").then_some(MouseButton::Left);
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(x), px(y)),
                        pressed_button,
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
            }
        }
        // Synthesized right-button NSEvents report buttonNumber 0, so GPUI would
        // read them as left clicks; feed the right click to GPUI directly.
        "forget-uploads" => eprintln!(
            "devtools: forgot {} uploads",
            crate::editor::image::forget_uploads(window, cx)
        ),
        // `click x y` inside a bench: a left press and release at the point, as `rclick` does for the right
        // button (the NSEvent path used outside a bench needs the window unborrowed).
        // `clickrow <title>`: the same at the middle of the sidebar row (or menu item) with that title,
        // looked up in a freshly refreshed frame, so it keeps working once regions are cached.
        "click" | "clickrow" if BENCHING.load(std::sync::atomic::Ordering::Relaxed) => {
            let at = if cmd == "clickrow" {
                rows_begin(window);
                window.refresh();
                window.draw(cx).clear(cx);
                row_center(window, rest.trim()).map(|(x, y)| vec![x, y])
            } else {
                Ok(nums(rest))
            };
            match at {
                Ok(n) if n.len() >= 2 => {
                    let position = point(px(n[0]), px(n[1]));
                    let modifiers = Modifiers::default();
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position,
                            pressed_button: None,
                            modifiers,
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers,
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers,
                            click_count: 1,
                        }),
                        cx,
                    );
                }
                Ok(_) => eprintln!("devtools: {cmd} needs a point"),
                Err(e) => {
                    eprintln!("devtools: {cmd}: {e}");
                    std::process::exit(3);
                }
            }
        }
        "rclick" => {
            let n = nums(rest);
            if n.len() >= 2 {
                let position = point(px(n[0]), px(n[1]));
                let modifiers = Modifiers::default();
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        pressed_button: None,
                        modifiers,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Right,
                        position,
                        modifiers,
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Right,
                        position,
                        modifiers,
                        click_count: 1,
                    }),
                    cx,
                );
            }
        }
        "key" => {
            for k in rest.split_whitespace() {
                match crate::shortcuts::parse_key(k) {
                    Ok(ks) => {
                        let handled = window.dispatch_keystroke(ks.clone(), cx);
                        // and let it go, as a keyboard does: a focused button clicks on the key's release (GPUI's)
                        window
                            .dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: ks }), cx);
                        if std::env::var_os("FDL_TRACE").is_some() {
                            eprintln!(
                                "devtools: key {k} handled={handled} focused={:?}",
                                window.focused(cx).is_some()
                            );
                        }
                    }
                    Err(e) => eprintln!("devtools: bad keystroke {k}: {e:?}"),
                }
            }
        }
        "type" => {
            for ch in rest.chars() {
                let s = ch.to_string();
                let ks = Keystroke {
                    modifiers: Modifiers::default(),
                    key: if ch == ' ' { "space".into() } else { s.clone() },
                    key_char: Some(s),
                };
                window.dispatch_keystroke(ks, cx);
            }
        }
        // `clip html|text|image <file>`: what the next paste reads instead of the
        // system clipboard (`clip text` with HTML keeps its plain fallback).
        "clip" => {
            let (kind, path) = rest.trim().split_once(' ').unwrap_or((rest.trim(), ""));
            let mut fake = crate::clipboard::FAKE_CLIPBOARD.lock().unwrap();
            let cur = fake.get_or_insert_with(Default::default);
            match kind {
                "clear" => *cur = Default::default(),
                // what a copy put there (its text), for the script to check
                "save" => {
                    let _ = std::fs::write(path.trim(), &cur.text);
                }
                "image" => {
                    let bytes = std::fs::read(path.trim()).expect("clip image file");
                    let format = image::guess_format(&bytes)
                        .ok()
                        .and_then(|f| ImageFormat::from_mime_type(f.to_mime_type()))
                        .expect("clip image format");
                    cur.images.push(Image::from_bytes(format, bytes));
                }
                "html" => cur.html = Some(std::fs::read_to_string(path.trim()).unwrap_or_default()),
                _ => cur.text = std::fs::read_to_string(path.trim()).unwrap_or_default(),
            }
        }
        "pick" => {
            *PICK.lock().unwrap() = Some(
                rest.trim()
                    .split('|')
                    .map(std::path::PathBuf::from)
                    .collect(),
            )
        }
        // `deskshot name margin`: the window as it sits on screen, with
        // `margin` pt of whatever is below it (a wallpaper backdrop for the
        // 开始指南 screenshots) and the system's own corners and shadow.
        #[cfg(target_os = "macos")]
        "deskshot" => {
            let mut it = rest.split_whitespace();
            let name = it.next().unwrap_or("desk").to_string();
            let margin: f64 = it.next().and_then(|m| m.parse().ok()).unwrap_or(48.);
            let dir = shots_dir();
            let path = format!("{dir}/{name}.png");
            match desk_grab(window, margin).and_then(|(w, h, mut px)| {
                for p in px.as_chunks_mut::<4>().0 {
                    p.swap(0, 2);
                    p[3] = 255;
                }
                image::save_buffer(&path, &px, w as u32, h as u32, image::ColorType::Rgba8)
                    .map_err(Into::into)
            }) {
                Ok(()) => eprintln!("devtools: saved {path}"),
                Err(e) => eprintln!("devtools: capture failed: {e}"),
            }
        }
        "shot" => {
            let name = rest.trim().to_string();
            let dir = shots_dir();
            let path = format!("{dir}/{name}.png");
            match capture(window, cx, &path) {
                Ok(()) => eprintln!("devtools: saved {path}"),
                Err(e) => eprintln!("devtools: capture failed: {e}"),
            }
        }
        "wheel" => {
            let n = nums(rest);
            if n.len() >= 3 {
                let event = ScrollEvent {
                    position: point(px(n[0]), px(n[1])),
                    // An optional fourth number is a sideways component, as a
                    // trackpad swipe carries; positive reveals content on the right.
                    delta: ScrollDelta::Pixels(point(
                        px(-n.get(3).copied().unwrap_or(0.)),
                        px(-n[2]),
                    )),
                    modifiers: held(),
                    ..Default::default()
                };
                window.dispatch_event(PlatformInput::Scroll(event), cx);
            }
        }
        "pinch" => {
            let n = nums(rest);
            if n.len() >= 3 {
                let event = PinchEvent {
                    position: point(px(n[0]), px(n[1])),
                    delta: n[2],
                    modifiers: held(),
                    ..Default::default()
                };
                window.dispatch_event(PlatformInput::Pinch(event), cx);
            }
        }
        "resize" => {
            let n = nums(rest);
            if n.len() >= 2 {
                window.resize(size(px(n[0]), px(n[1])));
            }
        }
        "noop" => window.refresh(),
        "quit" => {}
        _ => eprintln!("devtools: unknown step {cmd} {rest}"),
    }
}

/// The window's content as tightly packed BGRA, rendered offscreen so it
/// works even while the window doesn't (occluded, screen locked). Falls back
/// to the window server's copy, which also has the system-drawn traffic lights.
fn frame(window: &mut Window, cx: &mut App) -> anyhow::Result<(usize, usize, Vec<u8>)> {
    if std::env::var_os("FDL_WINDOW_CAPTURE").is_none()
        && let Ok(image) = window.render_offscreen(cx)
    {
        let (w, h) = (image.width() as usize, image.height() as usize);
        let mut px = image.into_raw();
        // RGBA → BGRA, as the window server's capture has it.
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        return Ok((w, h, px));
    }
    grab(window)
}

/// Where `shot`/`burst`/`deskshot` PNGs go: `FDL_SHOTS`, or the repo's
/// `target/shots` — never shared /tmp, where another user's files (and a
/// screenshot of this window) would sit world-readable (A14-12).
fn shots_dir() -> String {
    if let Ok(d) = std::env::var("FDL_SHOTS") {
        return d;
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/shots");
    let _ = std::fs::create_dir_all(&dir);
    dir.to_string_lossy().into_owned()
}
#[cfg(target_os = "macos")]
fn capture(window: &mut Window, cx: &mut App, path: &str) -> anyhow::Result<()> {
    let (w, h, mut px) = frame(window, cx)?;
    // The offscreen frame has no system glass or desktop behind the clear
    // sidebar: lay it on the window colour full screen uses, not on black.
    let bg = Rgba::from(crate::theme::ca(crate::theme::craft::WINDOW, 1.));
    let bg = [bg.r, bg.g, bg.b].map(|c| c * 255.);
    for p in px.as_chunks_mut::<4>().0 {
        // BGRA (little-endian premultiplied first) → opaque RGBA.
        p.swap(0, 2);
        let rest = 1. - p[3] as f32 / 255.;
        for i in 0..3 {
            p[i] = (p[i] as f32 + bg[i] * rest).round().min(255.) as u8;
        }
        p[3] = 255;
    }
    image::save_buffer(path, &px, w as u32, h as u32, image::ColorType::Rgba8)?;
    Ok(())
}

/// The window as it sits on screen, tightly packed BGRA. Only this window
/// is captured (A14-12): the margin is ignored, so no other app's pixels
/// land in the PNG.
#[cfg(target_os = "macos")]
fn desk_grab(window: &Window, _margin: f64) -> anyhow::Result<(usize, usize, Vec<u8>)> {
    use core_graphics::geometry::{CGPoint, CGRect, CGSize};
    use core_graphics::window::{
        create_image, kCGWindowImageBestResolution, kCGWindowListOptionIncludingWindow,
    };
    use objc::{class, msg_send, sel, sel_impl};
    let view = ns_view_of(window).ok_or_else(|| anyhow::anyhow!("not an AppKit window"))?
        as *mut objc::runtime::Object;
    // SAFETY: `view` is this window's NSView; its window and the main
    // screen are live for the call.
    let (number, frame, screen_h): (isize, CGRect, f64) = unsafe {
        let win: *mut objc::runtime::Object = msg_send![view, window];
        let list: *mut objc::runtime::Object = msg_send![class!(NSScreen), screens];
        let main: *mut objc::runtime::Object = msg_send![list, objectAtIndex: 0usize];
        let screen: CGRect = msg_send![main, frame];
        (
            msg_send![win, windowNumber],
            msg_send![win, frame],
            screen.size.height,
        )
    };
    let top = screen_h - frame.origin.y - frame.size.height;
    let rect = CGRect::new(
        &CGPoint::new(frame.origin.x, top),
        &CGSize::new(frame.size.width, frame.size.height),
    );
    let img = create_image(
        rect,
        kCGWindowListOptionIncludingWindow,
        number as u32,
        kCGWindowImageBestResolution,
    )
    .ok_or_else(|| anyhow::anyhow!("CGWindowListCreateImage returned null"))?;
    let (w, h, stride) = (img.width(), img.height(), img.bytes_per_row());
    let data = img.data();
    let bytes = data.bytes();
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        out.extend_from_slice(&bytes[y * stride..y * stride + w * 4]);
    }
    Ok((w, h, out))
}

/// The window's pixels as tightly packed BGRA.
#[cfg(target_os = "macos")]
fn grab(window: &Window) -> anyhow::Result<(usize, usize, Vec<u8>)> {
    use core_graphics::geometry::{CGPoint, CGRect, CGSize};
    use core_graphics::window::{
        create_image, kCGWindowImageBoundsIgnoreFraming, kCGWindowListOptionIncludingWindow,
    };
    use objc::{msg_send, sel, sel_impl};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let RawWindowHandle::AppKit(h) = HasWindowHandle::window_handle(window)
        .map_err(|e| anyhow::anyhow!("{e:?}"))?
        .as_raw()
    else {
        anyhow::bail!("not an AppKit window")
    };
    let view = h.ns_view.as_ptr() as *mut objc::runtime::Object;
    // SAFETY: `view` is the window's NSView from its handle, live for the call.
    let number: isize = unsafe {
        let ns_window: *mut objc::runtime::Object = msg_send![view, window];
        msg_send![ns_window, windowNumber]
    };
    let img = create_image(
        CGRect::new(
            &CGPoint::new(f64::INFINITY, f64::INFINITY),
            &CGSize::new(0., 0.),
        ),
        kCGWindowListOptionIncludingWindow,
        number as u32,
        kCGWindowImageBoundsIgnoreFraming,
    )
    .ok_or_else(|| anyhow::anyhow!("CGWindowListCreateImage returned null"))?;
    let (w, h, stride) = (img.width(), img.height(), img.bytes_per_row());
    let data = img.data();
    let bytes = data.bytes();
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        out.extend_from_slice(&bytes[y * stride..y * stride + w * 4]);
    }
    Ok((w, h, out))
}

/// Starts capturing frames into ffmpeg; set the returned flag to stop.
fn start_recording(
    handle: AnyWindowHandle,
    path: &str,
    cx: &mut AsyncApp,
) -> std::rc::Rc<std::cell::Cell<bool>> {
    let stop = std::rc::Rc::new(std::cell::Cell::new(false));
    let start = Instant::now();
    *CURSOR_LOG.lock().unwrap() = std::fs::File::create(format!("{path}.cursor"))
        .ok()
        .map(|f| (start, f));
    let (x, y) = *POINTER.lock().unwrap();
    log_pointer(x, y, "move");
    let (tx, rx) = std::sync::mpsc::channel::<(f64, usize, usize, Vec<u8>)>();
    let out = path.to_string();
    let fps = fps();
    // Encoding runs off the main thread; frames that arrive late are repeated
    // so the video keeps wall-clock time.
    std::thread::spawn(move || {
        use std::io::Write;
        let mut ffmpeg: Option<std::process::Child> = None;
        let mut next = 0u64;
        while let Ok((t, w, h, mut px)) = rx.recv() {
            let enc = ffmpeg.get_or_insert_with(|| {
                let mut c = std::process::Command::new("ffmpeg");
                c.args([
                    "-y",
                    "-loglevel",
                    "error",
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "bgra",
                    "-s",
                    &format!("{w}x{h}"),
                    "-r",
                    &fps.to_string(),
                    "-i",
                    "-",
                ])
                .args([
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-crf",
                    "6",
                    "-pix_fmt",
                    "yuv444p",
                    &out,
                ])
                .stdin(std::process::Stdio::piped());
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    c.creation_flags(0x0800_0000);
                }
                c.spawn().expect("ffmpeg")
            });
            for p in px.as_chunks_mut::<4>().0 {
                p[3] = 255;
            }
            let stdin = enc.stdin.as_mut().unwrap();
            while next as f64 <= t * fps {
                if stdin.write_all(&px).is_err() {
                    return;
                }
                next += 1;
            }
        }
        if let Some(mut enc) = ffmpeg {
            drop(enc.stdin.take());
            let _ = enc.wait();
        }
        eprintln!("devtools: recorded {out} ({next} frames)");
    });
    RECORDING.with(|r| *r.borrow_mut() = Some((start, tx.clone())));
    let flag = stop.clone();
    cx.spawn(async move |cx| {
        while !flag.get() {
            let t = start.elapsed().as_secs_f64();
            if let Ok(Ok((w, h, px))) = handle.update(cx, |_, window, cx| frame(window, cx)) {
                let _ = tx.send((t, w, h, px));
            }
            cx.background_executor()
                .timer(Duration::from_millis(12))
                .await;
        }
    })
    .detach();
    stop
}

#[cfg(not(target_os = "macos"))]
fn capture(window: &mut Window, cx: &mut App, path: &str) -> anyhow::Result<()> {
    // The offscreen frame (Linux `render_to_image` in the wgpu platform
    // windows), laid on the window colour like the macOS capture: the clear
    // sidebar would otherwise show transparent black.
    let mut image = window.render_offscreen(cx)?;
    let bg = Rgba::from(crate::theme::ca(crate::theme::craft::WINDOW, 1.));
    let bg = [bg.r, bg.g, bg.b].map(|c| c * 255.);
    for p in image.pixels_mut() {
        let rest = 1. - p.0[3] as f32 / 255.;
        for i in 0..3 {
            p.0[i] = (p.0[i] as f32 + bg[i] * rest).round().min(255.) as u8;
        }
        p.0[3] = 255;
    }
    image.save(path)?;
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn grab(_: &Window) -> anyhow::Result<(usize, usize, Vec<u8>)> {
    anyhow::bail!("capture is only implemented on macOS")
}

#[cfg(test)]
mod count_tests {
    use super::{counts_text, short};

    #[test]
    fn view_names_lose_their_path_and_generics() {
        assert_eq!(short("delu_pad::app::Workspace"), "Workspace");
        assert_eq!(short("a::b::Pane<c::D>"), "Pane");
        assert_eq!(short("Plain"), "Plain");
    }

    #[test]
    fn counts_are_per_step_means() {
        let mut m = std::collections::BTreeMap::new();
        m.insert("x::Editor", 3u64);
        m.insert("y::Workspace", 3);
        m.insert("z::Workspace", 1);
        assert_eq!(counts_text(&m, 2), "{Editor: 1.50, Workspace: 2}");
        assert_eq!(counts_text(&Default::default(), 5), "{}");
    }

    #[test]
    fn a_snapshot_since_itself_is_empty() {
        let before = gpui::render_counts::snapshot();
        let d = gpui::render_counts::snapshot().since(&before);
        assert_eq!(d, Default::default());
    }
}
