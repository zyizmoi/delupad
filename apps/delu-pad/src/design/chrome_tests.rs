//! Every surface that can sit at the window's top-left, in every size class: its first content
//! must stay clear of the traffic lights' box (`chrome::Host::lights_rect`). A surface is
//! registered here with the same `chrome` call its render code makes; `views_are_registered`
//! matches every `View` variant exhaustively, so a new view fails to compile until it is listed,
//! and `only_chrome_knows_the_lights` fails when a file outside `chrome.rs` reads the lights'
//! size again or a registered file stops using `chrome`.

use super::chrome::{Host, TITLE_BAR_HEIGHT, WindowControls};
use crate::app::View;
use crate::delu_mobile::{Layout, sidebar_beside};

const LAYOUTS: [Layout; 3] = [Layout::Compact, Layout::Overlay, Layout::Docked];

/// (x, y) where a surface's first content starts, in window coordinates.
type Start = (f32, f32);

/// The narrowest a sidebar beside the page can be.
const SIDEBAR_MIN: f32 = crate::theme::SIDEBAR_MIN;

/// Whether a top bar carries the Back and Forward pair (navigation spec 6.1).
#[derive(Clone, Copy)]
enum Arrows {
    /// Not a top bar (a sidebar header, a pane).
    NotABar,
    /// The bar calls `Workspace::nav_arrows`.
    Pair,
    /// A bar without the pair, and why.
    No(&'static str),
}

struct Surface {
    name: &'static str,
    arrows: Arrows,
    /// The source file that renders it (must use `chrome`).
    file: &'static str,
    /// A row that sits beside the sidebar when one is open (its x is then past the sidebar), not a pane.
    bar: bool,
    /// Where its first content starts, given the host, size class and whether the sidebar is open.
    /// `None`: not shown in that combination.
    start: fn(Host, Layout, bool) -> Option<Start>,
}

const SURFACES: &[Surface] = &[
    Surface {
        name: "main sidebar header",
        arrows: Arrows::NotABar,
        bar: false,
        file: "delu_shell.rs",
        start: |h, l, open| sidebar_beside(l, open).then(|| (h.row_lead(), 0.)),
    },
    Surface {
        name: "touch sidebar, drawer, phone library",
        arrows: Arrows::NotABar,
        bar: false,
        file: "delu_mobile/shell.rs",
        start: |h, _, _| Some((h.row_lead(), 0.)),
    },
    Surface {
        name: "settings sidebar",
        arrows: Arrows::NotABar,
        bar: false,
        file: "delu_settings.rs",
        start: |h, l, open| sidebar_beside(l, open).then(|| (h.row_lead(), 0.)),
    },
    Surface {
        name: "settings top bar",
        arrows: Arrows::Pair,
        bar: true,
        file: "delu_settings.rs",
        start: |h, l, open| Some((h.bar_lead(sidebar_beside(l, open), 20.), 0.)),
    },
    Surface {
        name: "page header (trash, folder, empty library)",
        arrows: Arrows::Pair,
        bar: true,
        file: "trash.rs",
        start: |h, l, open| Some((h.bar_lead(sidebar_beside(l, open), 20.), 0.)),
    },
    Surface {
        name: "graph header",
        arrows: Arrows::Pair,
        bar: true,
        file: "delu_graph/ui/graph_view.rs",
        start: |h, l, open| Some((h.bar_lead(sidebar_beside(l, open), 20.), 0.)),
    },
    Surface {
        name: "shell top bar, desktop and touch",
        arrows: Arrows::Pair,
        bar: true,
        file: "delu_shell.rs",
        start: |h, l, open| Some((h.bar_lead(sidebar_beside(l, open), 20.), 0.)),
    },
    Surface {
        name: "phone top bar",
        arrows: Arrows::No(
            "the phone has no Forward; its Back is the visible chevron in `chrome::phone_back` when history holds a place (spec 6.1)",
        ),
        bar: true,
        file: "delu_mobile/shell.rs",
        start: |h, l, open| {
            (l == Layout::Compact).then(|| (h.bar_lead(sidebar_beside(l, open), 20.), 0.))
        },
    },
    // The focus bar only has controls at its right; its lights are hidden with the bar.
    Surface {
        name: "focus bar",
        arrows: Arrows::No(
            "focus mode hides the pair with the rest of the chrome; the keys still work",
        ),
        bar: true,
        file: "focus.rs",
        start: |_, _, _| None,
    },
];

/// Every view's surfaces. Exhaustive: a new `View` fails to compile until it is listed.
fn surfaces_of(view: View) -> &'static [&'static str] {
    match view {
        View::Doc => &[
            "shell top bar, desktop and touch",
            "phone top bar",
            "focus bar",
        ],
        View::Default | View::Folder | View::Trash => &[
            "page header (trash, folder, empty library)",
            "touch sidebar, drawer, phone library",
        ],
        View::Settings => &["settings sidebar", "settings top bar"],
        View::Graph => &["graph header"],
        View::Quick(_) => &[
            "page header (trash, folder, empty library)",
            "touch sidebar, drawer, phone library",
        ],
    }
}

fn hosts() -> impl Iterator<Item = Host> {
    // macOS; the web, Windows, Android and most of Linux; Linux with one and three buttons on the left.
    [false, true].into_iter().flat_map(|fullscreen| {
        [(true, 0), (false, 0), (false, 1), (false, 3)]
            .into_iter()
            .map(move |(mac, left_buttons)| Host {
                mac,
                fullscreen,
                left_buttons,
            })
    })
}

#[test]
fn no_surface_starts_under_the_lights() {
    for host in hosts() {
        let Some((lx, ly, lw, lh)) = host.controls_rect() else {
            continue;
        };
        for layout in LAYOUTS {
            for open in [false, true] {
                for s in SURFACES {
                    let Some((x, y)) = (s.start)(host, layout, open) else {
                        continue;
                    };
                    let x = if s.bar && sidebar_beside(layout, open) {
                        x + SIDEBAR_MIN
                    } else {
                        x
                    };
                    let clear = x >= lx + lw || y >= ly + lh;
                    assert!(
                        clear,
                        "{} starts at ({x}, {y}) under the window controls ({lx}, {ly}, {lw}x{lh}): {host:?} {layout:?} open={open}",
                        s.name
                    );
                }
            }
        }
    }
}

#[test]
fn the_lights_fit_the_reserved_room() {
    let h = Host {
        mac: true,
        fullscreen: false,
        left_buttons: 0,
    };
    let (lx, ly, lw, lh) = h.controls_rect().expect("lights on macOS");
    assert!(
        (ly * 2. + lh - TITLE_BAR_HEIGHT).abs() < f32::EPSILON,
        "centred on the row"
    );
    assert!(super::chrome::TRAFFIC_LIGHT_PADDING >= lx + lw + 8.);
    assert_eq!(h.top_clear(), TITLE_BAR_HEIGHT);
    assert!(WindowControls::new(h, false).traffic_lights);
    assert!(!WindowControls::new(h, true).traffic_lights);
}

#[test]
fn fullscreen_web_and_android_reserve_nothing() {
    for (mac, fullscreen) in [(true, true), (false, false), (false, true)] {
        let h = Host {
            mac,
            fullscreen,
            left_buttons: 0,
        };
        assert_eq!(h.top_clear(), 0., "{h:?}");
        assert_eq!(h.bar_clear(false), 0., "{h:?}");
        assert!(h.controls_rect().is_none(), "{h:?}");
        assert!(
            (h.row_lead() - super::chrome::MARGIN).abs() < f32::EPSILON || h.mac,
            "no dots on the web: {h:?}"
        );
    }
}

#[test]
fn views_are_registered() {
    for view in [
        View::Doc,
        View::Default,
        View::Folder,
        View::Trash,
        View::Settings,
        View::Graph,
        View::Quick(crate::delu_shell::Quick::Pinned),
    ] {
        for name in surfaces_of(view) {
            assert!(
                SURFACES.iter().any(|s| s.name == *name),
                "{view:?}: {name} is not registered"
            );
        }
    }
}

#[test]
fn only_chrome_knows_the_lights() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for s in SURFACES {
        let text = std::fs::read_to_string(src.join(s.file)).expect("registered file");
        assert!(
            text.contains("chrome::"),
            "{} ({}) does not use design::chrome",
            s.name,
            s.file
        );
    }
    let banned = [
        "TRAFFIC_LIGHTS",
        "lights_w(",
        "LIGHTS_ROW",
        "LIGHTS_W",
        "pane_top(",
        "bar_left(",
        "lights_at(",
        "set_traffic_light_position",
    ];
    let mut stack = vec![src.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).expect("src dir").flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.ends_with(".rs") || name == "chrome.rs" || name == "chrome_tests.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&p).expect("source");
            for b in banned {
                for (n, line) in text.lines().enumerate() {
                    let code = line.split("//").next().unwrap_or("");
                    // positioning the lights is allowed only through chrome::lights_at
                    let ok = code.contains("chrome::lights_at(")
                        || code.contains("chrome::TRAFFIC_LIGHT");
                    assert!(
                        !code.contains(b) || ok || b == "lights_at(" && ok,
                        "{}:{} reads `{b}` outside design::chrome",
                        p.display(),
                        n + 1
                    );
                }
            }
        }
    }
}

/// `.title_bar()` calls per file (a drag region: a top bar or a header strip). A new one fails the
/// test below until it is listed here, and listed as a surface with its arrows decided.
const DRAG_REGIONS: &[(&str, usize)] = &[
    ("delu_graph/ui/graph_view.rs", 2),
    ("delu_mobile/shell.rs", 2),
    ("delu_settings.rs", 2),
    ("delu_shell.rs", 2),
    ("focus.rs", 1),
    ("trash.rs", 1),
    ("ui.rs", 1),
];

/// What gives an element the keys on a press of its own: `.track_focus(`, and `.tab_index(` or
/// `.focusable()`, which make GPUI mint it a handle. Per file, the calls of the first two in what is
/// meant to take the keys that way: what the pointer types in, or a control with keys of its own.
/// Everything else, every container above all, tracks its handle with `focus::HoldsFocus::holds`.
const TAKES_THE_POINTER: &[(&str, usize, usize)] = &[
    // rows and chips with keys; the fifth tab stop is the width strip, which holds
    ("delu_graph/ui/panel.rs", 4, 5),
    // a card's line, which opens its menu and keeps the keys; and its title, a link with a stop of its own
    ("delu_graph/ui/note_cards.rs", 1, 2),
    ("delu_mobile/bottom_bar.rs", 1, 0), // the notes pill
    ("design/control.rs", 1, 0),         // a slider
    ("design/focus.rs", 2, 0),           // `holds` and `holds_blank` themselves
    ("editor/render.rs", 1, 0),          // the text
    ("editor/view.rs", 1, 0),            // a clash's version label, a button
    ("input.rs", 1, 0),                  // a field
];

#[test]
fn only_what_takes_the_pointer_tracks_focus_itself() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).expect("src dir").flatten() {
            let p = e.path();
            if p.is_dir() {
                if !p.ends_with("render_tests") {
                    stack.push(p);
                }
                continue;
            }
            let rel = p
                .strip_prefix(&src)
                .expect("under src")
                .to_string_lossy()
                .replace('\\', "/");
            if !rel.ends_with(".rs") || rel == "design/chrome_tests.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&p).expect("source");
            let known = TAKES_THE_POINTER.iter().find(|(f, ..)| *f == rel);
            let (tracked, stops) = known.map_or((0, 0), |d| (d.1, d.2));
            for (call, known) in [
                (".track_focus(", tracked),
                (".tab_index(", stops),
                (".focusable()", 0),
            ] {
                assert_eq!(
                    count_in(&text, call),
                    known,
                    "{rel}: {call} a press on such an element takes the keys. A container uses `.holds(&handle)`; only what the pointer types in is listed in TAKES_THE_POINTER"
                );
            }
        }
    }
}

fn count_in(text: &str, needle: &str) -> usize {
    text.lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .map(|l| l.matches(needle).count())
        .sum()
}

#[test]
fn every_top_bar_has_the_arrows_or_says_why_not() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for s in SURFACES {
        assert_eq!(
            s.bar,
            !matches!(s.arrows, Arrows::NotABar),
            "{}: `bar` and `arrows` disagree",
            s.name
        );
        if let Arrows::No(why) = s.arrows {
            assert!(!why.is_empty(), "{}: say why it has no arrows", s.name);
        }
    }
    // each file draws the pair as often as it has bars that are meant to carry it
    for file in SURFACES.iter().map(|s| s.file) {
        let pairs = SURFACES
            .iter()
            .filter(|s| s.file == file && matches!(s.arrows, Arrows::Pair))
            .count();
        let text = std::fs::read_to_string(src.join(file)).expect("registered file");
        // the bars call the pair directly or through `chrome::leading`, which owns the slot
        let pair_calls = count_in(&text, "nav_arrows(") + count_in(&text, "chrome::leading(");
        assert!(
            pair_calls >= pairs,
            "{file}: {pairs} bars are registered with the arrow pair but it calls nav_arrows( or chrome::leading( fewer times"
        );
    }
    // a drag region nobody registered is a bar the registry has not seen
    let mut stack = vec![src.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).expect("src dir").flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let rel = p
                .strip_prefix(&src)
                .expect("under src")
                .to_string_lossy()
                .replace('\\', "/");
            if !rel.ends_with(".rs") || rel.starts_with("design/") {
                continue;
            }
            let n = count_in(
                &std::fs::read_to_string(&p).expect("source"),
                ".title_bar()",
            );
            let known = DRAG_REGIONS
                .iter()
                .find(|(f, _)| *f == rel)
                .map_or(0, |d| d.1);
            assert_eq!(
                n, known,
                "{rel}: {n} drag regions, the registry knows {known}: register the new top bar in SURFACES and DRAG_REGIONS, with its arrows decided"
            );
        }
    }
}
