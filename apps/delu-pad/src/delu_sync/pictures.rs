//! The pictures and the three steps of setting up sync (design/mockup-sync-cloudflare.html):
//! the same note on two devices with the server between them, what to press at Cloudflare,
//! and the steps as the page and a sheet show them. One path for desktop and phone.

use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::setup_ui::compact;
use crate::delu_theme::{self as delu, Token};
use crate::design::icon;

/// Which moment the picture of the three shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Scene {
    /// What a person gets.
    Page,
    /// The server is being made.
    Creating,
    /// It is made, and its address is asked.
    Connecting,
    /// It is there and joined to this device, and is being changed.
    Made,
    /// It is not in the account any more.
    Gone,
    /// Made and answering: the phone is still to come.
    Ready,
    /// A second device is in, under this name.
    In(SharedString),
}

/// One drawing of 96 by 68, its layers over each other: the face, the lines, the highlighter.
fn drawing(name: &str, dashed: bool) -> Div {
    // A phone's three stand closer: the drawings are smaller, so the words under them fit.
    let (w, h) = if compact() {
        (px(68.), px(48.))
    } else {
        (px(96.), px(68.))
    };
    let layer = |file: String, color: Hsla| {
        svg()
            .path(SharedString::from(format!("illus/sync-{file}.svg")))
            .absolute()
            .top_0()
            .left_0()
            .w(w)
            .h(h)
            .text_color(color)
    };
    let lines = if dashed {
        format!("{name}-todo")
    } else {
        name.to_owned()
    };
    let color = delu::color(if dashed { Token::Ink3 } else { Token::Ink2 });
    let mark = (name != "server" && !dashed)
        .then(|| layer(format!("{name}-mark"), delu::color(Token::HlMark)));
    div()
        .relative()
        .flex_none()
        .w(w)
        .h(h)
        .child(layer(format!("{name}-face"), delu::color(Token::Raised)))
        .children(mark)
        .child(layer(lines, color))
}

/// The server's small print says where it is, or that nobody on the way can read.
const LOCKED: &str = "end-to-end encrypted";

pub(super) fn scene(mode: Scene, phone: bool) -> AnyElement {
    let two = matches!(mode, Scene::Page | Scene::Ready | Scene::In(_));
    let label = match mode {
        Scene::Page => {
            "The same note on your computer and your phone. Your sync server between them is end-to-end encrypted"
        }
        Scene::Creating => "Your sync server is being created",
        Scene::Connecting => "Your sync server is created and connecting",
        Scene::Made => "Your computer is connected to your server",
        Scene::Gone => "Your computer is no longer connected to your server",
        Scene::Ready => {
            "Your server is ready, with Delu asleep on top. Your phone is still to come"
        }
        Scene::In(_) => "Your computer and your phone hold the same note",
    };
    // Under three narrow columns large text would break inside its words: a phone then
    // stands them under each other, the words beside each drawing.
    let stacked = compact() && crate::themes::system_text_scale() > 1.1;
    let thing = |drawn: Div, name: SharedString, small: Option<&'static str>| {
        let name = div()
            .max_w_full()
            .font_weight(FontWeight(650.))
            .text_color(delu::color(Token::Ink))
            .debug_selector(|| format!("delu-scene-{name}"))
            .child(name);
        let small = small.map(|words| div().text_color(delu::color(Token::Ink3)).child(words));
        if stacked {
            return div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(14.))
                .text_size(px(13.5))
                .line_height(px(17.))
                .child(drawn)
                .child(div().flex_1().min_w_0().child(name).children(small));
        }
        div()
            .flex_shrink_1()
            // A phone gives the server, whose small print has the longest word, the most.
            .flex_basis(px(match (compact(), small.is_some()) {
                (false, _) => 104.,
                (true, true) => 110.,
                (true, false) => 70.,
            }))
            .when(compact() && small.is_some(), |d| d.flex_shrink_0())
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .text_size(px(if compact() { 13.5 } else { 12.5 }))
            .line_height(px(17.))
            .child(drawn.mb(px(8.)))
            .child(name)
            .children(small)
    };
    let line = |open: bool| {
        let line = if stacked {
            // Down the middle of the drawings.
            div().h(px(20.)).my(px(6.)).ml(px(34.)).border_l(px(1.66))
        } else {
            div()
                .flex_1()
                .min_w(px(8.))
                .mt(px(if compact() { 24. } else { 34. }))
                .border_t(px(1.66))
        };
        line.border_color(delu::color(if open { Token::Rule3 } else { Token::Ink3 }))
            .when(open, |d| d.border_dashed())
    };
    let creating = mode == Scene::Creating;
    let mut server = drawing("server", creating);
    let asleep = matches!(mode, Scene::Ready | Scene::In(_));
    if asleep {
        let pad = svg()
            .path("illus/sync-pad.svg")
            .absolute()
            .left(px(if compact() { 21. } else { 35. }))
            .top(px(-17.))
            .size(px(26.))
            .text_color(delu::color(Token::Ink));
        server = server.child(
            // It hops once onto the server and is still.
            crate::design::motion::arrive("delu-scene-pad", pad)
                .from(0., -crate::design::motion::HOP)
                .over(crate::design::motion::SHORT),
        );
    }
    let mine = if phone {
        "Your computer"
    } else {
        "This device"
    };
    let small = match mode {
        Scene::Page | Scene::In(_) => LOCKED,
        _ => "at Cloudflare",
    };
    let mut row = div()
        .id("delu-scene")
        .debug_selector(|| "delu-scene".into())
        .role(Role::Image)
        .aria_label(label)
        .w_full()
        .flex()
        .items_start()
        .when(stacked, |d| d.flex_col())
        .py(px(8.))
        .when(asleep, |d| d.pt(px(28.)))
        .child(thing(drawing("laptop", false), mine.into(), None))
        .child(line(matches!(
            mode,
            Scene::Creating | Scene::Connecting | Scene::Gone
        )))
        .child(thing(server, "Your sync server".into(), Some(small)));
    if two {
        let name: SharedString = match &mode {
            _ if phone => "This phone".into(),
            Scene::In(name) => name.clone(),
            _ => "Your phone".into(),
        };
        let ready = mode == Scene::Ready;
        row = row
            .child(line(ready))
            .child(thing(drawing("phone", ready), name, None));
    }
    row.into_any_element()
}

/// Cloudflare's own page, so that it is recognised: its look, not ours, and always light.
/// The colours are the drawing's (`--cf-*`).
mod cf {
    pub(super) const PAGE: u32 = 0xfbfbfb;
    pub(super) const CARD: u32 = 0xffffff;
    pub(super) const LINE: u32 = 0xd9d9d9;
    pub(super) const INK: u32 = 0x1d1d1d;
    pub(super) const DIM: u32 = 0x5f5f5f;
    pub(super) const BLUE: u32 = 0x056dff;
}

fn cf_item(words: &'static str) -> Div {
    div()
        .min_h(px(26.))
        .w_full()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(8.))
        .py(px(3.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(cf::LINE))
        .bg(rgb(cf::CARD))
        .child(words)
}

fn cf_go(words: &'static str) -> Div {
    cf_item(words)
        .justify_center()
        .text_center()
        .bg(rgb(cf::BLUE))
        .border_color(rgb(cf::BLUE))
        .text_color(rgb(cf::CARD))
        .font_weight(FontWeight(650.))
}

fn cf_tick() -> Div {
    div()
        .flex_none()
        .size(px(14.))
        .rounded(px(4.))
        .bg(rgb(cf::BLUE))
        .flex()
        .items_center()
        .justify_center()
        .child(icon("check", 10., rgb(cf::CARD).into()))
}

fn cf_bar(width: f32) -> Div {
    div()
        .h(px(4.))
        .w(relative(width))
        .rounded(px(2.))
        .bg(rgb(cf::LINE))
}

fn cf_page(rows: Vec<Div>) -> Div {
    div()
        .w_full()
        .min_h(px(if compact() { 0. } else { 168. }))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(6.))
        .p(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(delu::color(Token::Rule2))
        .bg(rgb(cf::PAGE))
        .text_color(rgb(cf::INK))
        .text_size(px(11.))
        .line_height(px(14.))
        .children(rows)
}

fn cf_who(words: &'static str) -> Div {
    div()
        .w_full()
        .text_center()
        .font_weight(FontWeight(650.))
        .child(words)
}

/// The three pages at Cloudflare, in the order a newcomer meets them, with what to do on each.
pub(super) fn trio() -> AnyElement {
    let with = |words: &'static str| {
        cf_item(words)
            .justify_center()
            .font_weight(FontWeight(650.))
    };
    let pages = [
        cf_page(vec![
            cf_who("Sign up"),
            with("Google"),
            with("Apple"),
            with("GitHub"),
            div()
                .w_full()
                .text_center()
                .text_color(rgb(cf::DIM))
                .child("or email and password"),
        ]),
        cf_page(vec![
            cf_who("Delupad wants to access your account"),
            // The tick stands before the name, at the start.
            cf_item("Your account")
                .child(cf_tick())
                .flex_row_reverse()
                .justify_start(),
            cf_go("Review permissions"),
        ]),
        cf_page(vec![cf_bar(1.), cf_bar(0.7), cf_go("Authorize")]),
    ];
    const UNDER: [[&str; 2]; 3] = [
        [
            "Sign in or sign up",
            "Google, Apple or GitHub is quickest. Signing up with a password? Confirm your email, then come back here.",
        ],
        ["Choose your account", "Then press Review permissions."],
        ["Authorize", "Delupad takes it from there."],
    ];
    let phone = compact();
    let steps = pages
        .into_iter()
        .zip(UNDER)
        .enumerate()
        .map(|(i, (page, [title, small]))| {
            let words = div()
                .id(("delu-trio", i))
                .role(Role::ListItem)
                .aria_label(SharedString::from(format!("{title}. {small}")))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .font_weight(FontWeight(650.))
                        .text_color(delu::color(Token::Ink))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(if phone { 13.5 } else { 12.5 }))
                        .text_color(delu::color(Token::Ink3))
                        .child(small),
                );
            let one = div().flex_1().min_w_0().flex();
            if phone {
                // The words first, then the page beside them.
                one.flex_none()
                    .w_full()
                    .items_center()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().child(words))
                    .child(div().flex_1().min_w_0().child(page))
            } else {
                one.flex_col().gap(px(12.)).child(page).child(words)
            }
        });
    div()
        .w_full()
        .debug_selector(|| "delu-trio".into())
        .flex()
        .gap(px(16.))
        .when(phone, |d| d.flex_col())
        .children(steps)
        .into_any_element()
}

/// One of the things to press at Cloudflare, with its number.
fn numbered(number: &'static str, row: Div) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .flex_none()
                .size(px(16.))
                .rounded(px(8.))
                .bg(delu::color(Token::Ink))
                .text_color(delu::color(Token::Raised))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .font_weight(FontWeight(700.))
                .child(number),
        )
        .child(div().flex_1().min_w_0().child(row))
}

/// The two pages at Cloudflare for somebody who has an account, for a change to the server.
pub(super) fn cfpic() -> AnyElement {
    let dim = |words: &'static str| cf_item(words).text_color(rgb(cf::DIM));
    let first = cf_page(vec![
        cf_who("Delupad wants to access your account"),
        numbered(
            "1",
            cf_item("Your account")
                .child(cf_tick())
                .flex_row_reverse()
                .justify_start(),
        ),
        numbered("2", cf_go("Review permissions")),
        dim("Cancel"),
    ]);
    let second = cf_page(vec![
        cf_bar(1.),
        cf_bar(0.7),
        numbered("3", cf_go("Authorize")),
    ]);
    div()
        .id("delu-cfpic")
        .debug_selector(|| "delu-cfpic".into())
        .role(Role::Image)
        .aria_label(
            "At Cloudflare: 1, choose your account. 2, press Review permissions. 3, on the next page, press Authorize.",
        )
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().min_w_0().flex().child(first))
        .child(icon("chevron-right", 16., delu::color(Token::Ink3)))
        .child(div().flex_1().min_w_0().flex().child(second))
        .into_any_element()
}

/// A step already done, the current one, or one still to come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    Done,
    Now,
    Later,
}

fn reach(step: usize, current: usize) -> Reach {
    match step.cmp(&current) {
        std::cmp::Ordering::Less => Reach::Done,
        std::cmp::Ordering::Equal => Reach::Now,
        std::cmp::Ordering::Greater => Reach::Later,
    }
}

fn disc(number: usize, at: Reach, size: f32) -> Div {
    let d = div()
        .flex_none()
        .size(px(size))
        .rounded(px(size / 2.))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(if size > 20. { 12.5 } else { 11. }));
    match at {
        Reach::Done => d.border_color(delu::color(Token::Ink)).child(icon(
            "check",
            size / 2.,
            delu::color(Token::Ink),
        )),
        Reach::Now => d
            .border_color(delu::color(Token::Ink))
            .bg(delu::color(Token::Ink))
            .text_color(delu::color(Token::Paper))
            .child(number.to_string()),
        Reach::Later => d
            .border_color(delu::color(Token::Rule3))
            .text_color(delu::color(Token::Ink3))
            .child(number.to_string()),
    }
}

/// The words of one step: its title, then its line, before it is done and after.
pub(super) struct Step {
    pub(super) title: &'static str,
    pub(super) line: &'static str,
    pub(super) done_title: &'static str,
    pub(super) done_line: &'static str,
}

const CLOUDFLARE: Step = Step {
    title: "Connect Cloudflare",
    line: "Sign in or create a free account, then approve Delupad in a few clicks. The rest is automatic. No credit card required.",
    done_title: "Cloudflare connected",
    done_line: "Your sync server is ready.",
};
const OWN: Step = Step {
    title: "Connect your server",
    line: "Its address, and its setup password if it asks.",
    done_title: "Server connected",
    done_line: "Your sync server is ready.",
};
const KEY: Step = Step {
    title: "Save your recovery key",
    line: "It restores your notes if you lose all your devices.",
    done_title: "Recovery key saved",
    done_line: "Delupad doesn’t have a copy.",
};
const ADD: Step = Step {
    title: "Add another device",
    line: "An Android phone or another computer.",
    done_title: "Add another device",
    done_line: "An Android phone or another computer.",
};

/// The three steps on the page: `current` is 1 to 3, and its button stands beside it.
/// `own` is a server that is not set up through Cloudflare, `now` another line for the
/// current step.
pub(super) fn path(
    current: usize,
    own: bool,
    button: AnyElement,
    now: Option<&'static str>,
) -> AnyElement {
    let phone = compact();
    let steps = [if own { OWN } else { CLOUDFLARE }, KEY, ADD];
    let mut button = Some(button);
    let rows = steps.into_iter().enumerate().map(|(i, step)| {
        let number = i + 1;
        let at = reach(number, current);
        let (title, line) = match at {
            Reach::Done => (step.done_title, step.done_line),
            Reach::Now => (step.title, now.unwrap_or(step.line)),
            Reach::Later => (step.title, step.line),
        };
        let said = match at {
            Reach::Done => format!("Done: {title}. {line}"),
            _ => format!("{title}. {line}"),
        };
        let words = div()
            .id(("delu-step", number))
            .role(Role::ListItem)
            .aria_label(SharedString::from(said))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .line_height(px(24.))
                    .text_color(delu::color(Token::Ink))
                    .when(at == Reach::Now, |d| d.font_weight(FontWeight(650.)))
                    .child(title),
            )
            .child(
                div()
                    .max_w(px(360.))
                    .text_size(px(if phone { 13.5 } else { 12.5 }))
                    .text_color(delu::color(Token::Ink3))
                    .child(line),
            );
        let control = (at == Reach::Now).then(|| button.take()).flatten();
        let joined = div()
            .absolute()
            .left(px(11.))
            .top(px(28.))
            .bottom(px(4.))
            .w(px(1.66))
            .bg(delu::color(if at == Reach::Done {
                Token::Ink
            } else {
                Token::Rule2
            }));
        let top = div()
            .w_full()
            .flex()
            .items_start()
            .gap(px(12.))
            .child(disc(number, at, 24.))
            .child(words);
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .pb(px(if number == 3 { 4. } else { 20. }))
            .when(number < 3, |d| d.child(joined))
            .child(match control {
                Some(control) if phone => top
                    .flex_wrap()
                    .child(div().w_full().pl(px(36.)).child(control)),
                Some(control) => top.child(control),
                None => top,
            })
    });
    div()
        .w_full()
        .debug_selector(|| "delu-path".into())
        .pt(px(16.))
        .flex()
        .flex_col()
        .children(rows)
        .into_any_element()
}

/// The same three over a sheet, with names only. A phone names the current one and keeps the
/// others to their numbers, which a screen reader still hears.
pub(super) fn track(current: usize, own: bool) -> AnyElement {
    let phone = compact();
    let names = [
        if own { "Your server" } else { "Cloudflare" },
        "Recovery key",
        "Add a device",
    ];
    let rows = names.into_iter().enumerate().map(|(i, name)| {
        let number = i + 1;
        let at = reach(number, current);
        let said = match at {
            Reach::Done => format!("Done: {name}"),
            _ => name.to_owned(),
        };
        let shown = !phone || at == Reach::Now;
        div()
            .id(("delu-track", number))
            .role(Role::ListItem)
            .aria_label(SharedString::from(said))
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .when(number < 3, |d| d.flex_1())
            .when(at == Reach::Now, |d| {
                d.flex_shrink_0()
                    .text_color(delu::color(Token::Ink))
                    .font_weight(FontWeight(650.))
            })
            .child(disc(number, at, 18.))
            .when(shown, |d| d.child(div().min_w_0().truncate().child(name)))
            .when(number < 3, |d| {
                d.child(
                    div()
                        .flex_1()
                        .min_w(px(12.))
                        .h(px(1.))
                        .bg(delu::color(Token::Rule2)),
                )
            })
    });
    div()
        .w_full()
        .debug_selector(|| "delu-track".into())
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.5))
        .text_color(delu::color(Token::Ink3))
        .children(rows)
        .into_any_element()
}
