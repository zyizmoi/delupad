//! Every surface that can sit at the window's top-left, in every size class: its first content
//! must stay clear of the traffic lights' box (`chrome::Host::lights_rect`). A surface is
//! registered here with the same `chrome` call its render code makes; `views_are_registered`
//! matches every `View` variant exhaustively, so a new view fails to compile until it is listed,
//! and `only_chrome_knows_the_lights` fails when a file outside `chrome.rs` reads the lights'
//! size again or a registered file stops using `chrome`.

use super::chrome::{Host, TITLE_BAR_HEIGHT, WindowControls};
use crate::app::View;
use crate::delu_mobile::{Layout, sidebar_beside};

const LAYOUTS: [Layout; 4] = [
    Layout::Compact,
    Layout::Medium,
    Layout::Expanded,
    Layout::Wide,
];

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

fn touch(layout: Layout) -> bool {
    layout != Layout::Wide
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
        start: |h, _, _| Some((0., h.top_clear())),
    },
    Surface {
        name: "settings sidebar",
        arrows: Arrows::NotABar,
        bar: false,
        file: "delu_settings.rs",
        start: |h, l, open| {
            sidebar_beside(l, open).then(|| (8., crate::delu_settings::nav_top_h(touch(l), 0., h)))
        },
    },
    Surface {
        name: "settings top bar, desktop",
        arrows: Arrows::Pair,
        bar: true,
        file: "delu_settings.rs",
        start: |h, l, open| (!touch(l)).then(|| (h.bar_lead(sidebar_beside(l, open), 20.), 0.)),
    },
    Surface {
        name: "settings top bar, touch",
        arrows: Arrows::Pair,
        bar: true,
        file: "delu_settings.rs",
        start: |h, l, open| touch(l).then(|| (4. + h.bar_clear(sidebar_beside(l, open)), 0.)),
    },
    Surface {
        name: "document header, folder and empty page header, trash header",
        arrows: Arrows::No(
            "the old document header: nothing calls it, the document bar is the shell top bar",
        ),
        bar: true,
        file: "app.rs",
        start: |h, l, open| {
            (!touch(l) || l == Layout::Expanded)
                .then(|| (h.bar_lead(sidebar_beside(l, open), 18.), 0.))
        },
    },
    Surface {
        name: "page header (trash, folder, empty library)",
        arrows: Arrows::Pair,
        bar: true,
        file: "trash.rs",
        start: |h, l, open| Some((h.bar_lead(sidebar_beside(l, open), 18.), 0.)),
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
        start: |h, l, open| {
            let beside = sidebar_beside(l, open);
            Some(if touch(l) {
                (4. + h.bar_clear(beside), 0.)
            } else {
                (h.bar_lead(beside, 20.), 0.)
            })
        },
    },
    Surface {
        name: "phone top bar",
        arrows: Arrows::No("the phone has one chevron that names where Back goes (spec 6.1)"),
        bar: true,
        file: "delu_mobile/shell.rs",
        start: |h, l, open| {
            (l == Layout::Compact).then(|| (4. + h.bar_clear(sidebar_beside(l, open)), 0.))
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
            "document header, folder and empty page header, trash header",
            "shell top bar, desktop and touch",
            "phone top bar",
            "focus bar",
        ],
        View::Default | View::Folder | View::Trash => &[
            "page header (trash, folder, empty library)",
            "touch sidebar, drawer, phone library",
        ],
        View::Settings => &[
            "settings sidebar",
            "settings top bar, desktop",
            "settings top bar, touch",
        ],
        View::Graph => &["graph header"],
        View::List(_) => &[
            "page header (trash, folder, empty library)",
            "touch sidebar, drawer, phone library",
        ],
    }
}

fn hosts() -> impl Iterator<Item = Host> {
    [false, true].into_iter().flat_map(|fullscreen| {
        [true, false]
            .into_iter()
            .map(move |mac| Host { mac, fullscreen })
    })
}

#[test]
fn no_surface_starts_under_the_lights() {
    for host in hosts() {
        let Some((lx, ly, lw, lh)) = host.lights_rect() else {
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
                        "{} starts at ({x}, {y}) under the lights ({lx}, {ly}, {lw}x{lh}): {host:?} {layout:?} open={open}",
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
    };
    let (lx, ly, lw, lh) = h.lights_rect().expect("lights on macOS");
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
        let h = Host { mac, fullscreen };
        assert_eq!(h.top_clear(), 0., "{h:?}");
        assert_eq!(h.bar_clear(false), 0., "{h:?}");
        assert!(h.lights_rect().is_none(), "{h:?}");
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
        View::List(crate::delu_shell::Quick::Today),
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
    ("delu_mobile/shell.rs", 1),
    ("delu_settings.rs", 3),
    ("delu_shell.rs", 2),
    ("focus.rs", 1),
    ("trash.rs", 1),
    ("ui.rs", 1),
];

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
        assert!(
            count_in(&text, "nav_arrows(") >= pairs,
            "{file}: {pairs} bars are registered with the arrow pair but it calls nav_arrows( fewer times"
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
