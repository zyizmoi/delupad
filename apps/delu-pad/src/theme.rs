//! Design tokens: the app's palette, type scale, shapes and shadows (light).
//! The layout departs in one place: a sunken sidebar on the window surface
//! and a full-bleed white note plane instead of floating panels.

use crate::delu_theme::{self as delu, Token};
use gpui::{Hsla, Rgba, WindowBackgroundAppearance, rgb};
use std::sync::atomic::{AtomicBool, Ordering};

// ---- dark mode
//
// Every colour here is designed for the light look. In dark mode the
// palette helpers (`c`, `ca`, `mix`, `ta`) and the theme files' colours
// pass through `adapt`, which mirrors lightness: the white page turns dark
// gray, near-black text near-white, tints dark tints, while vivid colours
// (the accent, coloured text) keep their hue and stay readable. Text
// highlights keep their light colours instead (`mark`, `on_mark`).
// `rgbaf` stays literal for shadows, scrims and controls drawn over images.

// ---- window glass

/// Whether windows sit on blurred glass. Never: design-notes section 9 has no blur or
/// translucency on any platform (Windows acrylic is off too).
pub fn glass() -> bool {
    false
}

pub fn window_background() -> WindowBackgroundAppearance {
    if glass() {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    }
}

#[cfg(not(test))]
static DARK: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
thread_local! {
    /// A test's own look, so tests running in parallel cannot flip each other's
    /// dark/black via the process-wide atomics (`settings::sync_dark` writes here).
    static TEST_DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static TEST_BLACK_DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[cfg(test)]
fn dark_flag() -> bool {
    TEST_DARK.with(std::cell::Cell::get)
}
#[cfg(not(test))]
fn dark_flag() -> bool {
    DARK.load(Ordering::Relaxed)
}
#[cfg(test)]
fn swap_dark_flag(on: bool) -> bool {
    TEST_DARK.with(|c| c.replace(on))
}
#[cfg(not(test))]
fn swap_dark_flag(on: bool) -> bool {
    DARK.swap(on, Ordering::Relaxed)
}
thread_local! {
    /// Exports and printing draw light whatever the window shows.
    static FORCE_LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The look a `with_dark` block draws in, over the window's (the component panel's light and dark side by side).
    static SCHEME: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static ADAPTED: std::cell::RefCell<std::collections::HashMap<[u32; 4], Hsla>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn dark() -> bool {
    !FORCE_LIGHT.with(|f| f.get()) && SCHEME.with(|s| s.get()).unwrap_or_else(dark_flag)
}

/// Full screen: no desktop behind the window, so the sidebar is a solid colour, not glass.
static FULLSCREEN: AtomicBool = AtomicBool::new(false);
pub fn fullscreen() -> bool {
    FULLSCREEN.load(Ordering::Relaxed)
}
/// Set from the main window each frame; true when it changed.
pub fn set_fullscreen(on: bool) -> bool {
    FULLSCREEN.swap(on, Ordering::Relaxed) != on
}
/// Switch the look; true when it changed.
pub fn set_dark(on: bool) -> bool {
    swap_dark_flag(on) != on
}

/// The black dark style (paper-mode spec section 9): in the dark look the page surfaces are
/// pure black. Effective only while dark; `settings::sync_dark` folds it into the look change.
#[cfg(not(test))]
static BLACK_DARK: AtomicBool = AtomicBool::new(false);
pub fn black_dark() -> bool {
    #[cfg(test)]
    {
        TEST_BLACK_DARK.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        BLACK_DARK.load(Ordering::Relaxed)
    }
}
/// Sets the black dark style; true when it changed.
pub fn set_black_style(on: bool) -> bool {
    #[cfg(test)]
    {
        TEST_BLACK_DARK.with(|c| c.replace(on)) != on
    }
    #[cfg(not(test))]
    {
        BLACK_DARK.swap(on, Ordering::Relaxed) != on
    }
}
/// Run `f` in the dark look (`true`) or the light one, whatever the window shows.
#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
pub fn with_dark<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let was = SCHEME.with(|s| s.replace(Some(on)));
    let r = f();
    SCHEME.with(|s| s.set(was));
    r
}
/// Run `f` with the light colours (HTML export, printing, copy as rich text).
pub fn light<R>(f: impl FnOnce() -> R) -> R {
    let was = FORCE_LIGHT.with(|l| l.replace(true));
    let r = f();
    FORCE_LIGHT.with(|l| l.set(was));
    r
}

/// The colour to draw for light-look colour `c`: itself, in dark mode its dark counterpart,
/// or under Paper mode's ink (light look) its black-on-white counterpart.
pub fn adapt(c: Hsla) -> Hsla {
    if crate::design::paper::ink() && !dark() {
        return paper_adapt(c);
    }
    if !dark() {
        return c;
    }
    // Delu's own tokens keep their exact dark values
    if let Some(d) = delu::dark_of(c) {
        return d;
    }
    let key = [c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits()];
    if let Some(d) = ADAPTED.with(|m| m.borrow().get(&key).copied()) {
        return d;
    }
    let d = to_dark(c);
    ADAPTED.with(|m| m.borrow_mut().insert(key, d));
    d
}

/// Paper mode's ink for a light-look colour: Delu's tokens keep their exact paper values;
/// the danger reds keep the spec's destructive ink; anything else is judged monochrome by
/// OKLab lightness and chroma — a coloured accent or link becomes black, a pale fill the
/// selection grey, a neutral the nearest paper grey. Colour alone never carries meaning here.
fn paper_adapt(c: Hsla) -> Hsla {
    if let Some(p) = delu::paper_of(c) {
        return p;
    }
    let x = Rgba::from(c);
    let rgb8 = |v: f32| (v * 255.).round() as u32;
    let hex8 = (rgb8(x.r) << 16) | (rgb8(x.g) << 8) | rgb8(x.b);
    let mut out: Hsla = gpui::rgb(match hex8 {
        // The danger reds both bases draw text with (craft R500, feishu R400/R500).
        0xe7000b | 0xf54a45 | 0xe22e28 => 0xb00020,
        _ => {
            let [l, oa, ob] = oklab(x.r, x.g, x.b);
            let chroma = (oa * oa + ob * ob).sqrt();
            if chroma >= 0.04 {
                if l >= 0.80 { 0xbdbdbd } else { 0x000000 }
            } else if l >= 0.95 {
                0xffffff
            } else if l >= 0.88 {
                0xececec
            } else if l >= 0.75 {
                0xbdbdbd
            } else if l >= 0.60 {
                0x999999
            } else if l >= 0.40 {
                0x767676
            } else if l >= 0.25 {
                0x555555
            } else {
                0x000000
            }
        }
    })
    .into();
    out.a = c.a;
    out
}

/// Lightness mirrored in OKLab: white → L 0.23 (the page, #1c1c1c), the
/// text (L 0.25) → L 0.91, black → white. Chroma and hue are kept; vivid
/// colours (chroma ≥ 0.14) keep their own lightness within 0.62–0.86, pale
/// ones follow the mirror, with a smooth blend between.
fn to_dark(c: Hsla) -> Hsla {
    let Rgba { r, g, b, a } = Rgba::from(c);
    let [ll, oa, ob] = oklab(r, g, b);
    let chroma = (oa * oa + ob * ob).sqrt();
    let mirror = (1.137 - 0.907 * ll).clamp(0., 1.);
    let t = ((chroma - 0.04) / 0.10).clamp(0., 1.);
    let t = t * t * (3. - 2. * t);
    let l2 = mirror + (ll.clamp(0.62, 0.86) - mirror) * t;
    srgb(l2, oa, ob, a)
}

/// WCAG relative luminance of an opaque colour.
fn luminance(c: Hsla) -> f32 {
    let Rgba { r, g, b, .. } = Rgba::from(c);
    let ch = |v: f32| {
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b)
}

/// Text in colour (a link, a font colour, a list marker) on the dark page, lifted until it reads:
/// vivid colours keep their own lightness in `to_dark`, which leaves a link blue or a red at about
/// 4:1 on the page; this raises the OKLab lightness (hue and chroma kept) until the colour is `min`
/// times the page's contrast (4.5 for text, 3 for marks). The light look and colours that already
/// read are unchanged.
pub fn lift(c: Hsla, min: f32) -> Hsla {
    if !dark() {
        return c;
    }
    let pc = Rgba::from(adapt(gpui::white()));
    let page = luminance(pc.into());
    // a translucent colour (Obsidian's faint greys) reads as what it makes over the page
    let Rgba { r, g, b, a } = Rgba::from(c);
    let over = |v: f32, p: f32| p + (v - p) * a;
    let c: Hsla = Rgba {
        r: over(r, pc.r),
        g: over(g, pc.g),
        b: over(b, pc.b),
        a: 1.,
    }
    .into();
    let reads = |x: Hsla, m: f32| (luminance(x) + 0.05) / (page + 0.05) >= m;
    if reads(c, min) {
        return c;
    }
    // lifted past `min`: antialiased strokes and 1px edges read about a tenth below their colour
    let min = min * 1.15;
    let reads = |x: Hsla| reads(x, min);
    let Rgba { r, g, b, a } = Rgba::from(c);
    let [l, oa, ob] = oklab(r, g, b);
    let mut up = l;
    while up < 0.98 {
        up = (up + 0.01).min(0.98);
        let x = srgb(up, oa, ob, a);
        if reads(x) {
            return x;
        }
    }
    srgb(0.98, oa, ob, a)
}

/// WCAG contrast of two opaque colours.
fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `fg` raised in OKLab lightness (hue and chroma kept) until it reads `min` times against `bg`,
/// with `lift`'s margin for antialiasing: coloured labels on their own tinted chip in the dark.
pub fn lift_on(fg: Hsla, bg: Hsla, min: f32) -> Hsla {
    if contrast(fg, bg) >= min {
        return fg;
    }
    let Rgba { r, g, b, a } = Rgba::from(fg);
    let [l, oa, ob] = oklab(r, g, b);
    let mut up = l;
    while up < 0.98 {
        up = (up + 0.01).min(0.98);
        let x = srgb(up, oa, ob, a);
        if contrast(x, bg) >= min * 1.15 {
            return x;
        }
    }
    srgb(0.98, oa, ob, a)
}

/// A literal fill lowered in OKLab lightness until white on it reads `min` times: a vivid swatch
/// that carries white figures (the countdown's tiles) without being mirrored light in the dark.
pub fn under_white(fill: Hsla, min: f32) -> Hsla {
    let w: Hsla = gpui::white();
    if contrast(fill, w) >= min {
        return fill;
    }
    let Rgba { r, g, b, a } = Rgba::from(fill);
    let [l, oa, ob] = oklab(r, g, b);
    let mut down = l;
    while down > 0.2 {
        down -= 0.01;
        let x = srgb(down, oa, ob, a);
        if contrast(x, w) >= min * 1.1 {
            return x;
        }
    }
    srgb(0.2, oa, ob, a)
}

/// The text highlight to draw for light-look highlight `c` (a marker colour at its strength, 35% or
/// 65%): in dark mode a deep tint of the same hue laid into the page, opaque, so the highlight reads
/// as a highlight without lighting up like a lamp (it used to be the light page's pale colour, a
/// bright block in the dark). Text on it keeps the dark page's ink, see `on_mark`.
pub fn mark(c: Hsla) -> Hsla {
    if crate::design::paper::ink() && !dark() {
        // The paper highlight fill; the ink underline that tells it from a selection is
        // painted with the highlight itself (delu_reader::marks).
        let mut p = delu::paper(delu::Token::HlMark);
        p.a = c.a;
        return p;
    }
    if !dark() {
        return c;
    }
    let Rgba { r, g, b, a } = Rgba::from(c);
    let Rgba {
        r: pr,
        g: pg,
        b: pb,
        ..
    } = Rgba::from(adapt(gpui::white()));
    // the stronger the marker, the more of its hue (35% → 0.22, 65% → 0.28): dark enough that the
    // page's ink reads on it at 4.5:1
    let k = 0.15 + 0.2 * a;
    let m = |v: f32, p: f32| p + (v - p) * k;
    Rgba {
        r: m(r, pr),
        g: m(g, pg),
        b: m(b, pb),
        a: 1.,
    }
    .into()
}

/// Text drawn on a highlight (`color`, already adapted). On the dark tint `mark` gives it stays the
/// dark page's ink, lifted where a coloured run would sink into its own tint (`lift`).
pub fn on_mark(c: Hsla) -> Hsla {
    if !dark() {
        return c;
    }
    lift(c, 4.5)
}

// sRGB ⇄ OKLab with Björn Ottosson's matrices, kept digit for digit.
#[allow(clippy::excessive_precision)]
fn oklab(r: f32, g: f32, b: f32) -> [f32; 3] {
    let lin = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}
/// OKLab → linear sRGB (unclamped: out of [0, 1] means out of gamut).
#[allow(clippy::excessive_precision)]
fn lrgb(l: f32, oa: f32, ob: f32) -> [f32; 3] {
    let l_ = l + 0.3963377774 * oa + 0.2158037573 * ob;
    let m_ = l - 0.1055613458 * oa - 0.0638541728 * ob;
    let s_ = l - 0.0894841775 * oa - 1.2914855480 * ob;
    let (l_, m_, s_) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_,
        -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_,
        -0.0041960863 * l_ - 0.7034186147 * m_ + 1.7076147010 * s_,
    ]
}
pub(crate) fn srgb(l: f32, oa: f32, ob: f32, a: f32) -> Hsla {
    let [r, g, b] = lrgb(l, oa, ob);
    let enc = |v: f32| {
        let v = v.clamp(0., 1.);
        if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        }
    };
    Rgba {
        r: enc(r),
        g: enc(g),
        b: enc(b),
        a,
    }
    .into()
}

pub fn c(hex: u32) -> Hsla {
    adapt(rgb(hex).into())
}

/// A surface above the page (menus, dialogs, toasts, buttons, the picked
/// segment): `light` in the light look; in dark mode a step lighter than the
/// page, as raised surfaces are.
pub fn raised(light: Hsla) -> Hsla {
    if dark() {
        rgbaf(0x2c, 0x2c, 0x2e, 1.)
    } else {
        light
    }
}

/// A literal colour, never adapted (shadows, scrims, glyphs over images).
pub fn rgbaf(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a,
    }
    .into()
}

/// `rgbaf` for the page and chrome: adapted in dark mode.
pub fn ta(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    adapt(rgbaf(r, g, b, a))
}

/// `hex` at opacity `a`.
pub fn ca(hex: u32, a: f32) -> Hsla {
    ta((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, a)
}

/// Colour blend: `a` moved `t` of the way to `b` (opaque result).
pub fn mix(a: u32, b: u32, t: f32) -> Hsla {
    let ch = |s: u32| -> (f32, f32) { (((a >> s) & 0xff) as f32, ((b >> s) & 0xff) as f32) };
    let m = |(x, y): (f32, f32)| (x + (y - x) * t).round() as u8;
    ta(m(ch(16)), m(ch(8)), m(ch(0)), 1.)
}

/// Delu Pad: the neutrals are the warm paper-and-ink tokens of `delu_theme` (so `N900` is `--ink`,
/// `N300` `--rule`), the former blue accent ramp `B*` is the neutral ink ramp (`B500` is `--ink`, `B100` `--paper-3`):
/// pear is never chrome, only the logo, Check me, the callout glyph and the writer's highlights (`Token::Hl*`).
///
/// The palette on the ramp names the code was written against
/// (`N*` neutrals, `B*` accent, `R*` / `O*` reds and oranges), so every
/// `craft::N300` still means "border", `N600` "secondary text" and so on.
/// Neutrals are measured greys; `B*` is built around the accent
/// (#3A85F7); `R*` / `O*` are Tailwind v4 ramps.
#[expect(
    dead_code,
    reason = "the documented craft colour ramp: older screens and upstream merges still name craft::N*/B*/R*/O* tokens"
)]
pub mod craft {
    pub const N00: u32 = 0xfdfcf8;
    /// Code block fill.
    pub const N50: u32 = 0xf9f6f1;
    /// Popover / quick-entry body.
    pub const N100: u32 = 0xf1eee7;
    /// Inactive chrome.
    pub const N200: u32 = 0xf1eee7;
    /// Code block border, card hairlines (opaque on white).
    pub const N300: u32 = 0xdedad2;
    /// Selected sidebar row, opaque.
    pub const N350: u32 = 0xe7e3da;
    pub const N400: u32 = 0xc2bdb4;
    /// Quaternary text, inactive glyphs.
    pub const N500: u32 = 0x9c9890;
    /// Secondary text (dates, meta).
    pub const N600: u32 = 0x66615a;
    pub const N650: u32 = 0x55504a;
    /// Sidebar rows (text at 85% on the sidebar).
    pub const N700: u32 = 0x443f39;
    /// Toolbar glyphs.
    pub const N800: u32 = 0x332e28;
    /// Text (`.page` color).
    pub const N900: u32 = 0x1c1712;
    pub const N950: u32 = 0x120e0a;
    pub const N1000: u32 = 0x000000;
    pub const B50: u32 = 0xf1eee7;
    pub const B100: u32 = 0xe7e3da;
    pub const B200: u32 = 0xdedad2;
    pub const B300: u32 = 0xc2bdb4;
    pub const B350: u32 = 0x8c877e;
    pub const B400: u32 = 0x8c877e;
    /// The accent: chrome that is "on" (a checked box, a resize handle, a sort arrow): `--ink`.
    pub const B500: u32 = 0x1c1712;
    pub const B600: u32 = 0x443f39;
    pub const B700: u32 = 0x66615a;
    pub const B800: u32 = 0x443f39;
    pub const B900: u32 = 0x1c1712;
    pub const R50: u32 = 0xfef2f2;
    pub const R100: u32 = 0xffe2e2;
    pub const R200: u32 = 0xffc9c9;
    pub const R300: u32 = 0xffa2a2;
    pub const R350: u32 = 0xff6467;
    pub const R400: u32 = 0xfb2c36;
    pub const R500: u32 = 0xe7000b;
    pub const R600: u32 = 0xc10007;
    pub const R700: u32 = 0x9f0712;
    pub const R800: u32 = 0x82181a;
    pub const R900: u32 = 0x460809;
    pub const O50: u32 = 0xfff7ed;
    pub const O100: u32 = 0xffedd4;
    pub const O200: u32 = 0xffd6a8;
    pub const O300: u32 = 0xffb86a;
    pub const O350: u32 = 0xff8904;
    pub const O400: u32 = 0xff6900;
    pub const O500: u32 = 0xf54900;
    pub const O600: u32 = 0xca3500;
    pub const O700: u32 = 0x9f2d00;
    pub const O800: u32 = 0x7e2a0c;
    pub const O900: u32 = 0x441306;

    /// The secondary accents some controls use (dialog buttons, countdown,
    /// focus rings, success): one accent family and a green.
    pub mod old {
        pub const B50: u32 = 0xf0f5fe;
        pub const B100: u32 = 0xe3edfd;
        pub const B200: u32 = 0xc6dafc;
        pub const B300: u32 = 0x9cc0fa;
        pub const B400: u32 = 0x5d99f8;
        pub const B500: u32 = 0x3a85f7;
        pub const B600: u32 = 0x2f74e0;
        pub const B700: u32 = 0x2660c0;
        pub const G500: u32 = 0x00c950;
        pub const O500: u32 = 0xfe9a00;
    }

    /// Window surfaces (measured on the key window).
    /// The sunken surface: the sidebar material, here the whole window
    /// behind the note.
    pub const WINDOW: u32 = 0xf1eee7;
    /// The chrome between floating panels.
    pub const CHROME: u32 = 0xe7e3da;
}

/// Delu Pad's bundled faces (assets/fonts/delu, SIL OFL; registered by `delu_fonts`): Bricolage
/// Grotesque for the interface and every AI word, Newsreader for the writer's prose, Geist Mono
/// for paths, code and file chrome. Same on every platform, so the app reads alike everywhere.
pub const UI_FONT: &str = "Bricolage Grotesque";
/// The writer's prose face.
pub const PROSE_FONT: &str = "Newsreader";
/// The interface's family unless 外观 › 界面字体 says otherwise; CJK and other scripts fall back to
/// the platform's fonts.
pub const SYSTEM_FONT: &str = UI_FONT;
pub const NUMERAL_FONT: &str = if cfg!(any(target_vendor = "apple", target_os = "windows")) {
    "Helvetica Neue"
} else {
    SYSTEM_FONT
};
/// Monospace: paths, code, key caps.
pub const MONO_FONT: &str = "Geist Mono";

/// The bundled symbol face for the keys no mono face carries (⌘ ⌥ ⌃ ↩ ⎋ ⌫ ⌦ ⇥). Only ever
/// reached through `design::badge::key_hint_font`, so its metrics stay the same on every platform.
pub const SYMBOL_FONT: &str = "Delu Symbols";

pub struct Theme;

impl Theme {
    pub fn text() -> Hsla {
        delu::color(Token::Ink)
    }
    /// Secondary text: dates, meta, captions of controls. Dark: shadcn's `muted-foreground`.
    pub fn text_caption() -> Hsla {
        delu::color(Token::Ink3)
    }
    pub fn text_placeholder() -> Hsla {
        delu::color(Token::Ink3)
    }
    /// Empty-block hints: placeholders are text at ~25%.
    pub fn block_placeholder() -> Hsla {
        delu::alpha(Token::Ink, 0.28)
    }
    /// Dark mode: 40%, as 30% of the light ink on a raised surface fades out (GitHub #319).
    pub fn text_disabled() -> Hsla {
        delu::color(Token::Ink4)
    }
    /// Toolbar glyphs.
    pub fn text_code() -> Hsla {
        delu::color(Token::Ink2)
    }
    /// The link colour: the content accent (#0087FF) blended half-way to the
    /// text colour, #0F5492 measured.
    pub fn link() -> Hsla {
        delu::link()
    }
    /// A hovered link or document chip: a step closer to the text colour.
    pub fn link_hover() -> Hsla {
        delu::color(Token::Ink)
    }
    pub fn primary() -> Hsla {
        c(craft::B500)
    }
    pub fn primary_500() -> Hsla {
        c(craft::B500)
    }
    pub fn primary_fill_1() -> Hsla {
        c(craft::B50)
    }
    /// The note: white page.
    pub fn bg_body() -> Hsla {
        delu::color(Token::Paper)
    }
    /// Light fills inside the note (code blocks, calm cards).
    pub fn bg_overlay() -> Hsla {
        delu::color(Token::Well)
    }
    pub fn line_divider() -> Hsla {
        delu::color(Token::Rule)
    }
    pub fn line_border() -> Hsla {
        delu::color(Token::Rule)
    }
    /// The 0.5pt edge of a folder page's document card, and the ring around it under the pointer.
    pub fn line_sheet() -> Hsla {
        ca(craft::N1000, 0.14)
    }
    pub fn ring_sheet() -> Hsla {
        ca(craft::N1000, 0.07)
    }
    pub fn fill_hover() -> Hsla {
        delu::alpha(Token::Paper3, 0.7)
    }
    pub fn fill_hover_strong() -> Hsla {
        delu::color(Token::Paper3)
    }
    pub fn fill_pressed() -> Hsla {
        delu::color(Token::Rule)
    }
    pub fn fill_turninto_active() -> Hsla {
        delu::color(Token::Paper3)
    }
    /// Text selection: the neutral `--sel`, never pear (pear means "already highlighted").
    pub fn selection() -> Hsla {
        delu::color(Token::Sel)
    }
    /// A block whose handle menu is open: `--paper-3`, the hover wash.
    pub fn block_hover() -> Hsla {
        delu::color(Token::Paper3)
    }
    /// Selected blocks: `--sel`.
    pub fn block_selected() -> Hsla {
        delu::color(Token::Sel)
    }
    pub fn handle_active() -> Hsla {
        delu::color(Token::Paper3)
    }
    pub fn size_cell() -> Hsla {
        c(craft::N100)
    }
    pub fn size_cell_border() -> Hsla {
        c(craft::N300)
    }
    pub fn size_cell_active() -> Hsla {
        c(craft::B300)
    }
    pub fn size_cell_disabled() -> Hsla {
        c(craft::B100)
    }
    /// Hairline drawn inside colour swatches (and the "none" swatch).
    pub fn swatch_border() -> Hsla {
        ca(craft::N1000, 0.08)
    }
    /// Hovered / focused to-do row.
    pub fn block_bg_area() -> Hsla {
        ca(craft::N1000, 0.03)
    }
    /// Done to-do text: faded to alpha 0.5.
    pub fn todo_done() -> Hsla {
        ca(craft::N900, 0.5)
    }
    pub fn shadow() -> Hsla {
        ca(craft::N1000, 0.08)
    }
    /// Ring of a code block / callout whose handle menu is open: `--rule-3`, the edge that identifies a control.
    pub fn code_hover_ring() -> Hsla {
        delu::color(Token::Rule3)
    }
    /// The focus decoration: a rounded bar in the text colour.
    pub fn quote_bar() -> Hsla {
        delu::color(Token::Rule2)
    }
    /// The caret is the accent, 2pt wide.
    pub fn caret() -> Hsla {
        delu::color(Token::Caret)
    }
    pub fn pinned() -> Hsla {
        delu::color(Token::HlEdge)
    }
    /// A callout with no colour of its own: the well fill.
    pub fn callout_fill() -> Hsla {
        delu::color(Token::Well)
    }
    /// The glyph tile of such a callout: the brand highlighter (`--hl`).
    pub fn callout_glyph() -> Hsla {
        delu::color(Token::Hl)
    }
    /// Table header row / column fill.
    pub fn table_header() -> Hsla {
        delu::color(Token::Well)
    }
    /// Table grid lines.
    pub fn table_line() -> Hsla {
        delu::color(Token::Rule)
    }
    pub fn table_bar_hover() -> Hsla {
        c(craft::N350)
    }
    pub fn table_bar_selected() -> Hsla {
        delu::color(Token::Sel)
    }
    pub fn danger_bar() -> Hsla {
        c(craft::R350)
    }
    pub fn danger_cell() -> Hsla {
        c(craft::R50)
    }
    pub fn danger() -> Hsla {
        c(craft::R500)
    }

    // ---- Delu Pad shell
    /// A light gray tint separates the sidebar from the white page while keeping wallpaper colors calm.
    /// The document pane paints its own opaque white surface.
    pub fn window() -> Hsla {
        delu::color(Token::Paper2)
    }

    /// Sidebar row label: text at 85%; dark: shadcn's `sidebar-foreground` (`foreground`), the
    /// adapted ink at 85% read faint on the dark glass (2026-11-26).
    pub fn sidebar_text() -> Hsla {
        delu::color(Token::Ink)
    }
    pub fn sidebar_hover() -> Hsla {
        delu::alpha(Token::Paper3, 0.6)
    }
    /// Selected sidebar row (measured #DEDEDF).
    pub fn sidebar_selected() -> Hsla {
        delu::color(Token::Paper3)
    }
    /// Dragging in the sidebar: the receiving folder's wash, the
    /// slot the row will land in, and the glow a landed row fades out from.
    pub fn sidebar_drop() -> Hsla {
        ca(craft::N1000, 0.05)
    }
    pub fn sidebar_drop_slot() -> Hsla {
        ca(craft::N1000, 0.08)
    }
    /// Section headers on the sidebar; dark: `sidebar-foreground`.
    pub fn sidebar_section() -> Hsla {
        delu::color(Token::Ink3)
    }
    /// Normal monochrome icons: #191919 measured from the supplied Claude Code screenshot; dark:
    /// `foreground`, as the design system's buttons (the old 60% ink, ≈#919396, read faint).
    pub fn icon() -> Hsla {
        delu::color(Token::Ink3)
    }
    /// Secondary glyphs (disclosure chevrons, a field's type, a breadcrumb's separator): as `icon` in
    /// the light; dark: `muted-foreground`.
    pub fn icon_muted() -> Hsla {
        delu::color(Token::Ink3)
    }
    /// Line above the sidebar footer (1pt, black 3.5%, #E8E8E9 on the sidebar).
    /// Line under the page title.
    /// White pill buttons on the note (back / + / share): hairline.
    pub fn button_border() -> Hsla {
        delu::color(Token::Rule2)
    }
    /// Inline code chip: #F8F8F8 in a #E2E3E3 rim (measured).
    pub fn code_chip() -> Hsla {
        delu::color(Token::Well)
    }
    pub fn code_chip_border() -> Hsla {
        delu::color(Token::Rule)
    }
    /// Code block surfaces.
    pub fn code_bg() -> Hsla {
        delu::color(Token::Well)
    }
    pub fn code_gutter() -> Hsla {
        delu::color(Token::Paper2)
    }
    pub fn code_gutter_line() -> Hsla {
        delu::color(Token::Rule)
    }
    pub fn code_border() -> Hsla {
        delu::color(Token::Rule)
    }
    pub fn code_line_number() -> Hsla {
        delu::color(Token::Ink3)
    }
    /// Captions under media and code (weight 300).
    pub fn caption() -> Hsla {
        delu::color(Token::Ink3)
    }
    /// The old accent menu highlight; kept as a theme token, menus now hover with `fill_hover`.
    pub fn menu_highlight() -> Hsla {
        delu::color(Token::Paper3)
    }
    /// Menus / popovers body (quick-entry & native menus).
    pub fn popover_bg() -> Hsla {
        delu::color(Token::Raised)
    }
    /// Dotted separator: dots at half the text colour.
    pub fn separator_dots() -> Hsla {
        ca(craft::N900, 0.5)
    }
    /// Open task box rim.
    pub fn todo_box() -> Hsla {
        delu::color(Token::Rule3)
    }
    /// Code text: plain tokens and punctuation in code blocks.
    pub fn code_text() -> Hsla {
        delu::color(Token::Ink2)
    }
}

/// 外观 › 界面字号: the sidebar and the settings page scale together.
/// Module level on purpose — callers reach it as `theme::ui_font()`.
pub fn ui_font() -> f32 {
    crate::settings::with_prefs(|p| match p.ui_font.as_str() {
        "small" => 12.,
        "large" => 15.,
        _ => 13.,
    })
}

/// The same scale for secondary rows (descriptions, counts).
pub fn ui_font_small() -> f32 {
    ui_font() - 1.
}

/// 外观 › 界面字体: the family the sidebar, menus and settings are drawn in.
/// `None` is the platform's own sans. (The note has its own setting; a theme
/// that names a family keeps it there.)
#[cfg(not(test))]
static UI_FAMILY: std::sync::RwLock<Option<&'static str>> = std::sync::RwLock::new(None);
#[cfg(test)]
thread_local! {
    static TEST_UI_FAMILY: std::cell::RefCell<Option<&'static str>> =
        const { std::cell::RefCell::new(None) };
}

pub fn set_ui_family(family: &str) {
    #[cfg(test)]
    {
        TEST_UI_FAMILY.with(|slot| {
            let mut slot = slot.borrow_mut();
            *slot = crate::fonts::value(*slot, family);
        });
    }
    #[cfg(not(test))]
    {
        crate::fonts::store(&UI_FAMILY, family);
    }
}

pub fn ui_family() -> &'static str {
    #[cfg(test)]
    {
        TEST_UI_FAMILY.with(|f| *f.borrow()).unwrap_or(SYSTEM_FONT)
    }
    #[cfg(not(test))]
    {
        UI_FAMILY.read().unwrap().unwrap_or(SYSTEM_FONT)
    }
}

/// Labels drawn as part of a document rather than around it — list numbers,
/// mentions, captions, a table's cells, a board: the platform's sans, which
/// neither 界面字体 nor 文档字体 changes (the latter is for prose).
pub const DOC_UI_FONT: &str = SYSTEM_FONT;

#[allow(unused_imports)]
pub use crate::palette::{
    BG_COLORS, CALLOUT_BG_COLORS, CELL_BG_COLORS, FONT_COLORS, HUES, bg_canon,
};

/// Display colours for the DocxXML colour names. The names and the values
/// `palette` matches pasted DocxXML HTML against stay as they are; the page
/// shows its own text colours, marker highlights and block-decoration
/// tints (Tailwind v4 ramps).
mod hue {
    /// (text, marker highlight, block fill light, block fill medium, border, swatch)
    pub const fn of(h: &str) -> Option<(u32, u32, u32, u32, u32, u32)> {
        Some(match h.as_bytes() {
            // Text: the block colours (gray #9EA4AA, red #EF052A, orange
            // #FF9200, yellow #F9BD00, green #009E68, blue #004ABD, violet
            // #5700FF) darkened 15%, as coloured text is darkened (#004ABD
            // blocks set #0445AA / #093E8F text, measured).
            b"gray" => (0x868b90, 0xb8c0c5, 0xf5f5f5, 0xebebeb, 0xe0e0e0, 0x9ea4aa),
            b"red" => (0xcb0424, 0xff9898, 0xfef2f2, 0xffe2e2, 0xffc9c9, 0xef052a),
            b"orange" => (0xd97c00, 0xffb86a, 0xfff7ed, 0xffedd4, 0xffd6a8, 0xff9200),
            b"yellow" => (0xd4a100, 0xfff100, 0xfefce8, 0xfef9c2, 0xfff085, 0xf9bd00),
            b"green" => (0x008658, 0x39ff91, 0xecfdf5, 0xd0fae5, 0xa4f4cf, 0x009e68),
            b"blue" => (0x003fa1, 0x72c2ff, 0xeff6ff, 0xdbeafe, 0xbedbff, 0x004abd),
            b"purple" => (0x4a00d9, 0xc49bff, 0xf5f3ff, 0xede9fe, 0xddd6ff, 0x5700ff),
            _ => return None,
        })
    }
}

/// `light-red` → ("red", false), `medium-red` / `red` → ("red", true).
fn split(name: &str) -> Option<(&str, bool)> {
    if let Some(h) = name.strip_prefix("light-") {
        return Some((h, false));
    }
    if let Some(h) = name.strip_prefix("medium-") {
        return Some((h, true));
    }
    hue::of(name).map(|_| (name, true))
}

/// Font colour swatches as the colour panel shows them (first = default).
pub fn text_color(name: &str) -> Option<Hsla> {
    hue::of(name).map(|h| lift(c(h.0), 4.5))
}

/// Text highlight: the marker colours at 35% (yellow #FFF100 → #FFFAA6
/// measured), 65% for the strong row.
pub fn bg_color(name: &str) -> Option<Hsla> {
    let (h, strong) = split(name)?;
    let m = hue::of(h)?;
    let (r, g, b) = ((m.1 >> 16) as u8, (m.1 >> 8) as u8, m.1 as u8);
    Some(mark(rgbaf(r, g, b, if strong { 0.65 } else { 0.35 })))
}

/// Block background (blocks, table cells): the block decoration, the
/// block colour at 7.5% (#004ABD → #ECF1FA measured); the strong row at 15%.
pub fn block_bg(name: &str) -> Option<Hsla> {
    let (h, strong) = split(name)?;
    let m = hue::of(h)?;
    Some(if strong {
        mix(m.5, craft::N00, 0.85)
    } else {
        mix(m.5, craft::N00, 0.925)
    })
}

/// Block palette swatch (what the picker shows for a block colour).
pub fn bg_swatch(name: &str) -> Option<Hsla> {
    let (h, strong) = split(name)?;
    let m = hue::of(h)?;
    Some(if strong { c(m.4) } else { c(m.3) })
}

/// Callout fill: the block decoration tint.
pub fn callout_bg(name: &str) -> Option<Hsla> {
    block_bg(name)
}

/// Callout border: one step deeper than its fill.
pub fn callout_border(name: &str) -> Option<Hsla> {
    let h = name
        .strip_prefix("light-")
        .or_else(|| name.strip_prefix("medium-"))
        .unwrap_or(name);
    let h = if h == "neutral" { "gray" } else { h };
    hue::of(h).map(|m| c(m.4))
}

/// Border picker swatches.
pub fn callout_border_swatch(name: &str) -> Option<Hsla> {
    hue::of(name).map(|m| c(m.5))
}

// ---- layout metrics (pt)

/// The sidebar is 273pt wide plus its 7pt inset; the sunken
/// sidebar keeps that footprint.
pub const SIDEBAR_WIDTH: f32 = 248.0;
pub const SIDEBAR_MIN: f32 = 220.0;
pub const SIDEBAR_MAX: f32 = 800.0;
/// The editor keeps at least this much room when the sidebar is dragged wider.
pub const SIDEBAR_MIN_CONTENT: f32 = 540.0;

/// (font size, line height, margin top, margin bottom) per block.
pub struct BlockMetrics {
    pub size: f32,
    pub line_height: f32,
    pub mt: f32,
    pub mb: f32,
}

/// The text styles on Mac (iOS px × 0.882353): Title 21 / 700,
/// Subtitle 19 / 700, Heading 18 / 600, Strong 16 / 600; H5+ are body size
/// at 600. Line heights are multipliers on the font's natural line
/// height (1.19em); margins are padding-top / -bottom.
pub fn heading_metrics(level: u8) -> BlockMetrics {
    // Paddings are px as pt: measured gaps match them unscaled.
    let (size, lh, mt, mb) = match level {
        1 => (21.0, 27.0, 48.0, 16.0),
        2 => (19.0, 25.0, 36.0, 16.0),
        3 => (18.0, 24.0, 28.0, 12.0),
        4 => (16.0, 25.0, 16.0, 16.0),
        _ => (15.0, 22.0, 13.0, 13.0),
    };
    BlockMetrics {
        size,
        line_height: lh,
        mt,
        mb,
    }
}

/// Body text: 15pt, 1.25 × natural line height ≈ 22pt; single-line
/// paragraphs repeat every 35pt, so 13pt between blocks.
///
/// These are the constants inherited from the upstream editor this app was forked from, not
/// the design's: the "Delu" document theme (`themes.rs`, the
/// `feishu` entry) overrides the page to the design's 20 / 31 prose, 24 H2 and a 620 wide column, so
/// what the screen shows follows the theme, not `BODY_SIZE` or `heading_metrics` (H2 19). Only a theme
/// that leaves those properties unset falls back to them.
pub const BODY_SIZE: f32 = 15.0;
pub const BLOCK_GAP: f32 = 13.0;

/// Prose weight: Newsreader 400, and 370 in the dark look (design-notes section 2: light type on a dark ground
/// blooms, so the dark page is a touch lighter; mockup `--prose-w`). A face without that instance gets its nearest.
pub fn prose_weight() -> gpui::FontWeight {
    gpui::FontWeight(if dark() { 370. } else { 400. })
}

/// Heading weight per level (Title / Subtitle 700, Heading / Strong 600).
pub fn heading_weight(level: u8) -> gpui::FontWeight {
    if level <= 2 {
        gpui::FontWeight::BOLD
    } else {
        gpui::FontWeight::SEMIBOLD
    }
}

/// Page title: Delu Pad uses 34 / 55.25 Bold, larger than the 21pt
/// reference `.pageTitle`, to match preview typography; the larger title is
/// an intentional deviation, not a measurement.
pub const TITLE: BlockMetrics = BlockMetrics {
    size: 38.0,
    line_height: 41.0,
    mt: 0.0,
    mb: 0.0,
};

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    /// `.SystemUIFont` loads, as the family fontconfig names for sans-serif.
    #[test]
    fn system_font_is_fontconfigs_sans() {
        use gpui::PlatformTextSystem;
        let family = gpui_platform_linux::system_ui_font_family();
        let ts = gpui_renderer_wgpu::CosmicTextSystem::new(&family);
        // The two names load the face twice, under separate ids: compare the faces.
        let face = |name: &str| {
            let id = ts
                .font_id(&gpui::font(name.to_string()))
                .unwrap_or_else(|e| panic!("{name} ({family}): {e}"));
            (
                format!("{:?}", ts.font_metrics(id)),
                "Delu Pad 中"
                    .chars()
                    .map(|c| ts.glyph_for_char(id, c))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(face(".SystemUIFont"), face(&family), "{family}");
    }
}

#[cfg(test)]
mod opaque_tests {
    use super::*;

    /// design-notes section 9: no blur, no translucency. Windows are opaque everywhere.
    #[test]
    fn windows_are_opaque() {
        assert!(!glass());
        assert!(matches!(
            window_background(),
            WindowBackgroundAppearance::Opaque
        ));
    }
}
