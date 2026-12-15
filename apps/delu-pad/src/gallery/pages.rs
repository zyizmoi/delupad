//! The panel's pages: each one's live pieces (Live), then still states to compare (Still states).

use super::*;
use crate::design::focus::{Focusable, Roving, focusable};
use crate::design::{
    Badge, Button, ButtonSize, Card, Dialog, Field, Item, Kbd, Label, MenuItem, MenuLabel,
    MenuSeparator, Popover, Radio, Segment, Segmented, Separator, Slider, Switch, Textarea, Toast,
    ToastTone, geo,
};

type Cx<'a> = Context<'a, Gallery>;

const TYPES: [(&str, &str); 6] = [
    ("ft-text", "Text"),
    ("ft-select", "Single select"),
    ("ft-multi", "Multi select"),
    ("ft-number", "Number"),
    ("ft-date", "Date"),
    ("ft-check", "Checkbox"),
];
const OPTIONS: [(&str, u8); 5] = [
    ("Next", 9),
    ("Reading", 0),
    ("Finished", 1),
    ("Set aside", 3),
    ("Abandoned", 4),
];
const OPS: [&str; 6] = [
    "Is",
    "Is not",
    "Contains",
    "Does not contain",
    "Is empty",
    "Is not empty",
];
const FIELDS: [(&str, &str); 5] = [
    ("ft-text", "Title"),
    ("ft-text", "Author"),
    ("ft-select", "Status"),
    ("ft-number", "Pages"),
    ("star", "Rating"),
];

/// A checkbox to click.
fn check(k: K, cx: &mut Cx, on: bool) -> Focusable {
    focusable(div().id(k).cursor_default().child(checkbox(on)), 6.)
        .on_click(tap(cx, move |g, _, _| g.flip(k)))
}
/// A switch to click.
fn toggle(k: K, cx: &mut Cx, on: bool, enabled: bool) -> Focusable {
    focusable(
        div()
            .id(k)
            .when(enabled, |d| {
                d.cursor_default()
                    .on_click(tap(cx, move |g, _, _| g.flip(k)))
            })
            .child(switch(on, enabled)),
        10.,
    )
    .disabled(!enabled)
}
/// A segmented control whose segments pick.
fn segs(g: &Gallery, k: K, opts: &[&'static str], cx: &mut Cx) -> Segmented {
    let mut s = Segmented::new().named(k);
    for (i, o) in opts.iter().enumerate() {
        s = s.child(
            Segment::new((k.0, k.1 * 16 + i), o.to_string())
                .selected(g.at(k) == i)
                .on_click(tap(cx, move |g, _, _| {
                    g.pick.insert(k, i);
                })),
        );
    }
    s
}
/// Option colours to pick from, `n` of them.
fn swatches(g: &Gallery, k: K, n: u8, size: f32, cx: &mut Cx) -> Div {
    let mut d = div().flex().flex_wrap().gap(px(8.));
    for s in 0..n {
        let (bg, fg) = tag_colors(s);
        let on = g.at(k) == s as usize;
        d = d.child(
            swatch((k.0, k.1 * 32 + s as usize), bg, size, on)
                .flex()
                .items_center()
                .justify_center()
                .when(on, |d| d.child(icon("check", 12., fg)))
                .on_click(tap(cx, move |g, _, _| {
                    g.pick.insert(k, s as usize);
                })),
        );
    }
    d
}
/// A slider to press and drag: the value in tenths (`pick`).
fn slider(g: &Gallery, cx: &mut Cx) -> Stateful<Div> {
    let at = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
    let (rec, a, b, td) = (at.clone(), at.clone(), at.clone(), at);
    let set = |g: &mut Gallery, x: Pixels, bd: Bounds<Pixels>| {
        let t = (f32::from(x - bd.left()) - 8.) / (f32::from(bd.size.width) - 16.);
        g.pick
            .insert(("sld", 0), (t.clamp(0., 1.) * 10.).round() as usize);
    };
    let keys = cx.listener(|g, v: &f32, _, cx| {
        g.pick.insert(("sld", 0), (v * 10.).round() as usize);
        cx.notify();
    });
    div()
        .id("sld-live")
        .debug_selector(|| "sld-live".to_owned())
        .w(px(200.))
        .relative()
        .py(px(2.))
        .child(
            Slider::new("sld-l", g.at(("sld", 0)) as f32 / 10.)
                .keys(0.1, move |v, window, cx| keys(&v, window, cx)),
        )
        .child(
            canvas(move |bd, _, _| rec.set(bd), {
                let rec = td;
                let ent = cx.entity();
                move |_bd, _, window, _cx| {
                    // Touch drags never become mouse events: claim presses
                    // on the slider with prevent_default and drive the same
                    // value from the touch's start position (P11 pattern).
                    let rec2 = rec.clone();
                    let ent2 = ent.clone();
                    window.on_mouse_event(move |ev: &TouchDragEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        let bd = rec2.get();
                        // On touch the slider's hit area is the shared 48dp floor
                        // (design::Slider through focus::touch_target); the claim
                        // gate takes the same height (the value maths keeps `bd`).
                        let gate =
                            if crate::delu_mobile::touch_density() && bd.size.height < px(48.) {
                                let grow = (px(48.) - bd.size.height) / 2.;
                                Bounds::new(
                                    point(bd.origin.x, bd.origin.y - grow),
                                    size(bd.size.width, px(48.)),
                                )
                            } else {
                                bd
                            };
                        match ev.phase {
                            TouchPhase::Started if gate.contains(&ev.start_position) => {
                                window.prevent_default();
                                ent2.update(cx, |g, cx| {
                                    set(g, ev.start_position.x, bd);
                                    cx.notify();
                                });
                            }
                            TouchPhase::Moved if gate.contains(&ev.start_position) => {
                                ent2.update(cx, |g, cx| {
                                    set(g, ev.position.x, bd);
                                    cx.notify();
                                });
                            }
                            _ => {}
                        }
                    });
                }
            })
            .absolute()
            .inset_0(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |g, e: &MouseDownEvent, _, cx| {
                set(g, e.position.x, a.get());
                cx.notify()
            }),
        )
        .on_mouse_move(cx.listener(move |g, e: &MouseMoveEvent, _, cx| {
            if e.pressed_button == Some(MouseButton::Left) {
                set(g, e.position.x, b.get());
                cx.notify()
            }
        }))
}
/// A menu of `items` (glyph, name), the picked one ticked: picking sets `k` and closes.
fn choices(
    g: &Gallery,
    k: K,
    items: &[(&'static str, &'static str)],
    w: f32,
    cx: &mut Cx,
) -> Popover {
    let mut m = Popover::new(("menu", k.1)).menu().occlude().w(px(w));
    for (i, (glyph, name)) in items.iter().enumerate() {
        m = m.child(
            MenuItem::new((k.0, 100 + i))
                .icon(glyph.to_string())
                .label(name.to_string())
                .checked(g.at(k) == i)
                .on_click(tap(cx, move |g, _, _| {
                    g.pick.insert(k, i);
                    g.open = None;
                })),
        );
    }
    m
}
/// A small select of `items`, the picked one shown.
fn small_select(g: &Gallery, k: K, items: &'static [&'static str], w: f32, cx: &mut Cx) -> Div {
    let list: Vec<(&str, &str)> = items.iter().map(|s| ("", *s)).collect();
    let menu = choices(g, k, &list, w.max(140.), cx);
    drop(
        g,
        k,
        select_box(k, items[g.at(k).min(items.len() - 1)])
            .open(g.open == Some(k))
            .w(px(w)),
        menu,
        cx,
    )
}
/// A field picker (glyph and name), `w` wide.
fn field_select(g: &Gallery, k: K, w: f32, cx: &mut Cx) -> Div {
    let (glyph, name) = FIELDS[g.at(k) % FIELDS.len()];
    let menu = choices(g, k, &FIELDS, 200., cx);
    drop(
        g,
        k,
        pick_box(
            k,
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(icon(glyph, 14., color::muted_foreground()))
                .child(t(name)),
        )
        .open(g.open == Some(k))
        .w(px(w)),
        menu,
        cx,
    )
}
/// Shuts the gallery's submenu when the pointer reaches a sibling row (Radix).
fn shut(cx: &mut Cx) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    crate::design::sub_hover(cx.listener(|g: &mut Gallery, on: &bool, _, cx| {
        if *on && g.is(("sub", 0)) {
            g.on.remove(&("sub", 0));
            cx.notify();
        }
    }))
}
fn two(live: Div, still: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(32.))
        .child(group("Live", live))
        .child(group("Still states", still))
}

// ---- Buttons ----

pub fn buttons(g: &mut Gallery, _w: &mut Window, cx: &mut Cx) -> Div {
    let gg = geo();
    let n = g.at(("tool", 0));
    let variants = |sz: ButtonSize, tag: &'static str, cx: &mut Cx| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                Button::primary((tag, 0usize))
                    .sized(sz)
                    .label("OK")
                    .on_click(says(cx, "OK")),
            )
            .child(
                Button::outline((tag, 1usize))
                    .sized(sz)
                    .label("Cancel")
                    .on_click(says(cx, "Cancel")),
            )
            .child(
                Button::secondary((tag, 2usize))
                    .sized(sz)
                    .label("Secondary")
                    .on_click(says(cx, "Secondary")),
            )
            .child(
                Button::ghost((tag, 3usize))
                    .sized(sz)
                    .icon("plus")
                    .label("Add")
                    .on_click(says(cx, "Add")),
            )
            .child(
                Button::destructive((tag, 4usize))
                    .sized(sz)
                    .label("Delete")
                    .on_click(says(cx, "Delete")),
            )
            .child(
                Button::link((tag, 5usize))
                    .sized(sz)
                    .label("Learn more")
                    .on_click(says(cx, "Learn more")),
            )
    };
    let live = div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(item(
            "Lg 40 high (primary / outline / secondary / text / destructive / link)",
            variants(ButtonSize::Lg, "bl", cx),
        ))
        .child(item(
            &format!("Default {} high", gg.button_h),
            variants(ButtonSize::Default, "bd", cx),
        ))
        .child(item(
            &format!("Sm {} high", gg.button_sm_h),
            variants(ButtonSize::Sm, "bs", cx),
        ))
        .child(item(
            "Xs 24 high (text-xs, icon 12)",
            variants(ButtonSize::Xs, "bxs", cx),
        ))
        .child(item(
            "Icon buttons · icon-lg 40 / icon 36 / icon-sm 32 / toolbar 28 / icon-xs 24",
            div().flex().items_center().gap(px(8.)).children(
                [
                    ButtonSize::Lg,
                    ButtonSize::Default,
                    ButtonSize::Sm,
                    ButtonSize::Tool,
                    ButtonSize::Xs,
                ]
                .into_iter()
                .enumerate()
                .map(|(i, sz)| {
                    Button::outline(("bis", i))
                        .sized(sz)
                        .icon("plus")
                        .on_click(says(cx, "Icon button"))
                }),
            ),
        ))
        .child(
            row()
                .child(item(
                    &format!("Icon buttons · toolbar {} high", gg.tool_h),
                    div()
                        .flex()
                        .gap(px(4.))
                        .child(Button::ghost("bi0").icon("undo").on_click(says(cx, "Undo")))
                        .child(Button::ghost("bi1").icon("redo").on_click(says(cx, "Redo")))
                        .child(
                            Button::ghost("bi2")
                                .icon("search")
                                .on_click(says(cx, "Search")),
                        )
                        .child(
                            Button::ghost("bi3")
                                .icon("ellipsis")
                                .on_click(says(cx, "More")),
                        ),
                ))
                .child(item(
                    "Small icon buttons 24 (paging, ✕)",
                    div()
                        .flex()
                        .gap(px(4.))
                        .child(
                            Button::ghost("bx-p")
                                .icon("chevron-left")
                                .sized(ButtonSize::Xs)
                                .on_click(says(cx, "Previous")),
                        )
                        .child(
                            Button::ghost("bx-n")
                                .icon("chevron-right")
                                .sized(ButtonSize::Xs)
                                .on_click(says(cx, "Next")),
                        )
                        .child(close_btn("bx-x").on_click(says(cx, "Close"))),
                ))
                .child(item(
                    "Tool buttons (click to add one)",
                    tool_btn("b-t", "text-search", n).on_click(tap(cx, |g, _, _| {
                        let n = g.at(("tool", 0));
                        g.pick.insert(("tool", 0), (n + 1) % 4);
                    })),
                ))
                .child(item(
                    "On / off (click to toggle)",
                    Button::ghost("b-sel")
                        .icon("view-settings")
                        .label("Field config")
                        .selected(g.is(("bsel", 0)))
                        .on_click(tap(cx, |g, _, _| g.flip(("bsel", 0)))),
                ))
                .child(item(
                    "With dropdown",
                    Button::outline("bdd")
                        .label("Sort")
                        .icon_end("chevron-down")
                        .has_popup()
                        .on_click(says(cx, "Sort")),
                )),
        );
    let ghost_hover = if crate::theme::dark() {
        color::muted_half()
    } else {
        color::muted()
    };
    let still = row()
        .child(item(
            "Hovered (primary / outline / secondary / text / destructive)",
            div()
                .flex()
                .gap(px(8.))
                .child(
                    Button::primary("bh0")
                        .label("OK")
                        .bg(color::primary_hover()),
                )
                .child(
                    Button::outline("bh1")
                        .label("Cancel")
                        .bg(if crate::theme::dark() {
                            color::field_hover()
                        } else {
                            color::muted()
                        }),
                )
                .child(
                    Button::secondary("bh6")
                        .label("Secondary")
                        .bg(color::secondary_hover()),
                )
                .child(
                    Button::ghost("bh2")
                        .icon("plus")
                        .label("Add")
                        .bg(ghost_hover),
                )
                .child(
                    Button::destructive("bh7")
                        .label("Delete")
                        .bg(color::destructive_hover()),
                ),
        ))
        .child(item(
            "Text buttons · hovered / on (Toggle pressed, menu open)",
            div()
                .flex()
                .gap(px(8.))
                .child(
                    Button::ghost("bh4")
                        .icon("view-settings")
                        .label("Field config")
                        .bg(ghost_hover),
                )
                .child(
                    Button::ghost("bh5")
                        .icon("view-settings")
                        .label("Field config")
                        .selected(true),
                )
                .child(
                    Button::outline("bh8")
                        .label("Sort")
                        .icon_end("chevron-down")
                        .has_popup()
                        .selected(true),
                ),
        ))
        .child(item(
            "Text buttons on overlays · hovered / on (one shade up in dark)",
            Popover::new("bpop")
                .padded()
                .flex_row()
                .child(
                    Button::ghost("bp0")
                        .icon("view-settings")
                        .label("Hovered")
                        .bg(if crate::theme::dark() {
                            color::accent_hover()
                        } else {
                            color::muted()
                        }),
                )
                .child(
                    Button::ghost("bp1")
                        .icon("view-settings")
                        .label("On")
                        .selected(true),
                ),
        ))
        .child(item(
            "Disabled",
            div()
                .flex()
                .gap(px(8.))
                .child(Button::primary("bx0").label("OK").disabled(true))
                .child(Button::outline("bx1").label("Cancel").disabled(true))
                .child(
                    Button::ghost("bx2")
                        .icon("plus")
                        .label("Add")
                        .disabled(true),
                ),
        ))
        .child(item("Tool button · on", tool_btn("s-t", "sort-down", 2)));
    two(live, still)
}

// ---- Fields ----

pub fn fields(g: &mut Gallery, w: &mut Window, cx: &mut Cx) -> Div {
    let gg = geo();
    let k = ("type", 0);
    let (glyph, name) = TYPES[g.at(k)];
    let trigger = Field::select(k)
        .open(g.open == Some(k))
        .w(px(220.))
        .child(icon(glyph, 16., color::muted_foreground()))
        .child(t(name));
    let menu = choices(g, k, &TYPES, 220., cx);
    let typed = g.inputs.name.read(cx).text.chars().count();
    let area = text_in(
        &g.inputs.area,
        Textarea::new(box_id(&g.inputs.area)).focused(typing(&g.inputs.area, w, cx)),
        cx,
    )
    .w(px(300.))
    .h(px(76.));
    let lab = |s: &str, el: AnyElement| {
        div()
            .flex()
            .flex_col()
            .gap(px(gg.label_gap))
            .child(Label::new(s.to_string()))
            .child(el)
    };
    let live = row()
        .child(item(
            &format!("Field ({typed} chars)"),
            field_in(&g.inputs.name, w, cx).w(px(220.)),
        ))
        .child(item(
            &format!("Field · Sm {} high (search box)", gg.field_sm_h),
            small_in(&g.inputs.search, "search", w, cx).w(px(220.)),
        ))
        .child(item("Select", drop(g, k, trigger, menu, cx)))
        .child(item(
            "Small select (field)",
            field_select(g, ("fld", 0), 148., cx),
        ))
        .child(item(
            "Small select (value)",
            small_select(g, ("op", 0), &OPS, 108., cx),
        ))
        .child(item("Textarea (formula)", area))
        .child(item(
            "Label + Field",
            lab(
                "Document title",
                field_in(&g.inputs.rename, w, cx).into_any_element(),
            )
            .w(px(220.)),
        ));
    let still = row()
        .child(item(
            "Empty",
            Field::new("f0").w(px(220.)).child(faint("Enter a title")),
        ))
        .child(item(
            "Filled",
            Field::new("f1").w(px(220.)).child(t("Reading log")),
        ))
        .child(item(
            "Typing",
            Field::new("f2")
                .focused(true)
                .w(px(220.))
                .child(t("Reading log"))
                .child(div().w(px(1.)).h(px(16.)).bg(color::foreground())),
        ))
        .child(item(
            "Disabled",
            Field::new("f3")
                .disabled(true)
                .w(px(220.))
                .child("Reading log"),
        ))
        .child(item(
            "Invalid (aria-invalid)",
            Field::new("f4")
                .invalid(true)
                .w(px(220.))
                .child(t("Reading log")),
        ))
        .child(item(
            "Select · disabled",
            Field::select("f7")
                .disabled(true)
                .w(px(220.))
                .child(t("Text")),
        ))
        .child(item(
            "Textarea · typing / disabled",
            div()
                .flex()
                .gap(px(8.))
                .child(
                    Textarea::new("ta1")
                        .focused(true)
                        .w(px(160.))
                        .child(t("=SUM(A)")),
                )
                .child(
                    Textarea::new("ta2")
                        .disabled(true)
                        .w(px(160.))
                        .child(t("=SUM(A)")),
                ),
        ))
        .child(item(
            "Label · helper text",
            div()
                .flex()
                .flex_col()
                .gap(px(gg.label_gap))
                .child(Label::new("Document title"))
                .child(Field::new("f8").w(px(220.)).child(t("Weekly report")))
                .child(Label::new("Shown in the sidebar and tabs").muted()),
        ))
        .child(item(
            "Select · open",
            Field::select("f6")
                .open(true)
                .w(px(220.))
                .child(icon("ft-text", 16., color::muted_foreground()))
                .child(t("Text")),
        ))
        .child(item(
            "Small select (option)",
            pick_box(
                "s-pt",
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(tag("Reading", 0))
                    .child(tag("Next", 9)),
            )
            .w(px(200.)),
        ));
    two(live, still)
}

// ---- Choice controls ----

pub fn toggles(g: &mut Gallery, _w: &mut Window, cx: &mut Cx) -> Div {
    let live = row()
        .child(item(
            "Checkbox",
            div()
                .flex()
                .gap(px(16.))
                .child(check(("chk", 0), cx, g.is(("chk", 0))))
                .child(check(("chk", 1), cx, g.is(("chk", 1)))),
        ))
        .child(item(
            "With text",
            focusable(
                div()
                    .id("chk-l")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_default()
                    .child(checkbox(g.is(("chk", 2))))
                    .child(t("Allow multiple")),
                6.,
            )
            .on_click(tap(cx, |g, _, _| g.flip(("chk", 2)))),
        ))
        .child(item(
            "Switch",
            div()
                .flex()
                .gap(px(16.))
                .child(toggle(("sw", 0), cx, g.is(("sw", 0)), true))
                .child(toggle(("sw", 1), cx, g.is(("sw", 1)), true)),
        ))
        .child(item(
            "Segmented (two parts)",
            segs(g, ("seg", 0), &["A → Z", "Z → A"], cx).w(px(200.)),
        ))
        .child(item(
            "Segmented (four parts)",
            segs(g, ("seg", 1), &["Low", "Medium", "High", "Very high"], cx).w(px(260.)),
        ))
        .child(item(
            "Segmented (icons)",
            Segmented::new()
                .named("seg-ic")
                .child(
                    Segment::new("seg-ic-0", "")
                        .icon("view-grid")
                        .selected(g.at(("seg-ic", 0)) == 0)
                        .on_click(tap(cx, |g, _, _| {
                            g.pick.insert(("seg-ic", 0), 0);
                        })),
                )
                .child(
                    Segment::new("seg-ic-1", "")
                        .icon("view-list")
                        .selected(g.at(("seg-ic", 0)) == 1)
                        .on_click(tap(cx, |g, _, _| {
                            g.pick.insert(("seg-ic", 0), 1);
                        })),
                ),
        ))
        .child(item(
            "Radio",
            Roving::new(
                "rd-group",
                div().flex().gap(px(16.)).children((0..2).map(|i| {
                    focusable(
                        div()
                            .id(("rd", i))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .cursor_default()
                            .child(Radio::new(g.at(("rd", 0)) == i))
                            .child(t(["Text only", "All content"][i])),
                        6.,
                    )
                    .picked(g.at(("rd", 0)) == i)
                    .on_click(tap(cx, move |g, _, _| {
                        g.pick.insert(("rd", 0), i);
                    }))
                })),
            )
            .picks(),
        ))
        .child(item(
            "Swatch (options, fill, board colours)",
            swatches(g, ("sw-c", 0), 10, 22., cx).w(px(200.)),
        ))
        .child(item("Slider (press and drag)", slider(g, cx)));
    let still = row()
        .child(item(
            "Checkbox · off / on / partial / disabled",
            div()
                .flex()
                .gap(px(16.))
                .child(checkbox(false))
                .child(checkbox(true))
                .child(checkbox(false).partial(true))
                .child(checkbox(true).disabled(true)),
        ))
        .child(item(
            "Radio · off / on / disabled",
            div()
                .flex()
                .gap(px(16.))
                .child(Radio::new(false))
                .child(Radio::new(true))
                .child(Radio::new(true).disabled(true)),
        ))
        .child(item(
            "Switch · off / on / disabled",
            div()
                .flex()
                .gap(px(16.))
                .child(switch(false, true))
                .child(switch(true, true))
                .child(switch(true, false)),
        ))
        .child(item(
            "Slider · 0 / 40% / mixed / disabled",
            div()
                .w(px(200.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(Slider::new("sld0", 0.))
                .child(Slider::new("sld1", 0.4))
                .child(Slider::new("sld2", 0.7).mixed(true))
                .child(Slider::new("sld3", 0.6).disabled(true)),
        ))
        .child(item(
            "Segmented · one part disabled",
            Segmented::new()
                .named("sgd")
                .w(px(260.))
                .child(Segment::new("sgd0", "Low").selected(true))
                .child(Segment::new("sgd1", "Medium"))
                .child(Segment::new("sgd2", "High").disabled(true)),
        ));
    two(live, still)
}

// ---- Badges ----

pub fn badges(g: &mut Gallery, _w: &mut Window, cx: &mut Cx) -> Div {
    let mut tags = div().flex().flex_wrap().gap(px(6.)).w(px(320.));
    for (slot, name) in [
        "Blue", "Green", "Yellow", "Orange", "Red", "Pink", "Purple", "Teal", "Sky", "Grey",
    ]
    .iter()
    .enumerate()
    {
        let k = ("tag", slot);
        let s = (slot + g.at(k)) % 20;
        tags = tags.child(
            div()
                .id(k)
                .cursor_default()
                .child(tag(name, s as u8))
                .on_click(tap(cx, move |g, _, _| {
                    let n = g.at(k);
                    g.pick.insert(k, n + 10);
                })),
        );
    }
    const CHIPS: [&str; 3] = ["Status is Reading", "Pages > 300", "Author is not empty"];
    let mut chips = div().flex().flex_wrap().gap(px(6.)).w(px(360.));
    for &i in g.rows["chips"].iter() {
        chips = chips.child(
            div()
                .id(("cx", i))
                .cursor_default()
                .child(Badge::new(CHIPS[i]).closable())
                .on_click(tap(cx, move |g, _, cx| {
                    g.rows.get_mut("chips").unwrap().retain(|&c| c != i);
                    g.say("Removed a filter condition", cx);
                })),
        );
    }
    if g.rows["chips"].is_empty() {
        chips = chips.child(ghost_btn("cx-reset", "undo", "Restore").on_click(tap(
            cx,
            |g, _, _| {
                g.rows.insert("chips", vec![0, 1, 2]);
            },
        )));
    }
    let live = row()
        .child(item(
            "Badge · option colours (click for one shade darker)",
            tags,
        ))
        .child(item("Badge · removable (click to remove)", chips));
    let still = row()
        .child(item(
            "Badge · secondary / default / outline / destructive",
            div()
                .flex()
                .gap(px(8.))
                .child(Badge::new("Draft"))
                .child(Badge::primary("New"))
                .child(Badge::outline("Read-only"))
                .child(Badge::destructive("Expired")),
        ))
        .child(item(
            "Related / people",
            div()
                .flex()
                .gap(px(8.))
                .child(link_chip("Objectivity"))
                .child(person("Okafor", 0))
                .child(person("Lin", 4)),
        ))
        .child(item(
            "Kbd",
            div()
                .flex()
                .gap(px(4.))
                .child(Kbd::new("⌘"))
                .child(Kbd::new("⇧"))
                .child(Kbd::new("F")),
        ))
        .child(item(
            "KbdGroup · chord",
            crate::design::KbdGroup::new(vec![
                vec!["⌘".into(), "K".into()],
                vec!["⌘".into(), "S".into()],
            ]),
        ));
    div()
        .flex()
        .flex_col()
        .gap(px(32.))
        .child(group("Live", live))
        .child(group("Read-only", still))
}

// ---- Menus ----

/// The field menu's lines: glyph, label, danger; "" a rule.
const FIELD_MENU: [(&str, &str, bool); 11] = [
    ("pen-line", "Edit field/column", false),
    ("copy", "Copy field/column", false),
    ("indent-decrease", "Insert field/column left", false),
    ("indent-increase", "Insert field/column right", false),
    ("", "", false),
    ("sort-down", "Sort A to Z", false),
    ("text-search", "Filter by this field", false),
    ("view-list", "Group by this field", false),
    ("", "", false),
    ("eye", "Hide field", false),
    ("bin", "Delete field", true),
];

/// A menu line that says what it was and closes its menu.
fn act(id: impl Into<ElementId>, label: &'static str, cx: &mut Cx) -> MenuItem {
    MenuItem::new(id)
        .label(label)
        .on_click(tap(cx, move |g, _, cx| {
            g.open = None;
            g.say(format!("Clicked \"{label}\""), cx);
        }))
}

fn field_menu(id: &'static str, hovered: Option<usize>, cx: &mut Cx) -> Popover {
    let mut m = Popover::new(id).menu().occlude().w(px(232.));
    for (i, (glyph, label, danger)) in FIELD_MENU.iter().enumerate() {
        if label.is_empty() {
            m = m.child(menu_rule());
            continue;
        }
        m = m.child(
            act((id, i), label, cx)
                .icon(glyph.to_string())
                .destructive(*danger)
                .selected(hovered == Some(i)),
        );
    }
    m
}

/// The single-select's option list: a search that narrows it, the options, New option with what was typed.
fn option_list(g: &Gallery, k: K, w: &Window, cx: &mut Cx) -> Popover {
    let q = g.inputs.menu_search.read(cx).text.clone();
    let mut m = Popover::new(("opts", k.1))
        .occlude()
        .w(px(248.))
        .py(px(6.))
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(8.))
                .pb(px(6.))
                .child(small_in(&g.inputs.menu_search, "search", w, cx)),
        );
    for (i, (name, slot)) in OPTIONS.iter().enumerate() {
        if !q.is_empty() && !name.to_lowercase().contains(&q.to_lowercase()) {
            continue;
        }
        m = m.child(
            list_row((k.0, 200 + i))
                .child(div().flex_1().flex().child(tag(name, *slot)))
                .when(g.at(k) == i, |d| {
                    d.child(icon("check", 14., color::foreground()))
                })
                .on_click(tap(cx, move |g, _, _| {
                    g.pick.insert(k, i);
                    g.open = None;
                })),
        );
    }
    if !q.is_empty() && !OPTIONS.iter().any(|o| o.0.eq_ignore_ascii_case(&q)) {
        m = m.child(
            list_row("ol-new")
                .child(icon("plus", 14., color::muted_foreground()))
                .child(
                    div()
                        .text_color(color::muted_foreground())
                        .child("New option"),
                )
                .child(tag(&q, 4))
                .on_click(tap(cx, move |g, _, cx| {
                    g.open = None;
                    g.say("Created a new option", cx);
                })),
        );
    }
    m
}

pub fn menus(g: &mut Gallery, w: &mut Window, cx: &mut Cx) -> Div {
    let kind = |k: &str| {
        img(format!("illus/kinds/{k}.svg"))
            .flex_none()
            .size(px(18.))
    };
    // the app's menus
    let doc = Popover::new("am-doc")
        .menu()
        .occlude()
        .w(px(220.))
        .child(act("d1", "Page width", cx).icon("page-width").submenu(true))
        .child(
            act("d2", "Find and replace", cx)
                .icon("search")
                .shortcut("⌘F"),
        )
        .child(MenuSeparator::new())
        .child(
            MenuItem::new("d3")
                .icon("pin")
                .label("Pin")
                .checked(g.is(("pin", 0)))
                .on_click(tap(cx, |g, _, _| {
                    g.flip(("pin", 0));
                    g.open = None;
                })),
        )
        .child(act("d5", "Duplicate", cx).icon("copy").shortcut("⌘D"))
        .child(MenuSeparator::new())
        .child(act("d6", "Download as", cx).icon("download").submenu(true))
        .child(
            MenuItem::new("d7")
                .icon("info")
                .label("Document info")
                .disabled(true),
        )
        .child(MenuSeparator::new())
        .child(act("d8", "Delete", cx).icon("bin").destructive(true));
    let new = Popover::new("am-new")
        .menu()
        .occlude()
        .w(px(200.))
        .child(act("n1", "Document", cx).leading(kind("doc")))
        .child(MenuSeparator::new())
        .child(act("n4", "Folder", cx).icon("folder"));
    let mut sort = Popover::new("am-sort")
        .menu()
        .occlude()
        .w(px(200.))
        .child(MenuLabel::new("Sort by"));
    for (i, s) in ["Recently viewed", "Recently modified", "Name"]
        .into_iter()
        .enumerate()
    {
        sort = sort.child(
            MenuItem::new(("s", i))
                .label(s)
                .checked(g.at(("sortby", 0)) == i)
                .on_click(tap(cx, move |g, _, _| {
                    g.pick.insert(("sortby", 0), i);
                })),
        );
    }
    let sort = sort.child(MenuSeparator::new()).child(
        MenuItem::new("s4")
            .label("Folders first")
            .checked(g.is(("sort", 3)))
            .on_click(tap(cx, |g, _, _| g.flip(("sort", 3)))),
    );
    let mut modes = Popover::new("am-modes").menu().occlude().w(px(260.));
    for (i, (glyph, s, d)) in [
        ("pen-line", "Edit", "Change the document any time"),
        ("eye", "Read", "Look only, cannot mistype"),
    ]
    .into_iter()
    .enumerate()
    {
        modes = modes.child(
            MenuItem::new(("md", i))
                .icon(glyph)
                .label(s)
                .description(d)
                .checked(g.at(("mode", 0)) == i)
                .on_click(tap(cx, move |g, _, _| {
                    g.pick.insert(("mode", 0), i);
                    g.open = None;
                })),
        );
    }
    let mode = ["Edit", "Read"][g.at(("mode", 0))];
    let app = row()
        .child(item(
            "The … menu (submenu, shortcuts, checks, disabled, destructive)",
            drop(
                g,
                ("doc", 0),
                Button::ghost("doc-b").icon("ellipsis").has_popup(),
                doc,
                cx,
            ),
        ))
        .child(item(
            "New menu (illustration icons)",
            drop(
                g,
                ("new", 0),
                Button::outline("new-b")
                    .icon("plus")
                    .label("New")
                    .icon_end("chevron-down")
                    .has_popup(),
                new,
                cx,
            ),
        ))
        .child(item(
            "Sort menu (title, checks, stays open when picked)",
            drop(
                g,
                ("sortm", 0),
                Button::ghost("sort-b")
                    .icon("sort-down")
                    .label("Sort")
                    .has_popup(),
                sort,
                cx,
            ),
        ))
        .child(item(
            "Mode menu (two lines)",
            drop(
                g,
                ("modem", 0),
                Button::ghost("mode-b")
                    .label(mode)
                    .icon_end("chevron-down")
                    .has_popup(),
                modes,
                cx,
            ),
        ));
    // the field and option menus
    let k = ("opt", 0);
    let (name, slot) = OPTIONS[g.at(k)];
    let fm = field_menu("fm", None, cx);
    let opts = option_list(g, k, w, cx);
    let more = Popover::new("more")
        .menu()
        .occlude()
        .w(px(220.))
        .child(menu_title("View"))
        .child(act("mm1", "Export as CSV", cx).icon("export"))
        .child(act("mm2", "Copy as Markdown table", cx).icon("copy"));
    let table = row()
        .child(item(
            "Field menu",
            drop(
                g,
                ("fm", 0),
                Button::outline("fm-b")
                    .label("Field menu")
                    .icon_end("chevron-down")
                    .has_popup(),
                fm,
                cx,
            ),
        ))
        .child(item(
            "Single-select option list (searchable)",
            drop(
                g,
                k,
                pick_box("opt-b", div().flex().child(tag(name, slot)))
                    .open(g.open == Some(k))
                    .w(px(200.)),
                opts,
                cx,
            ),
        ))
        .child(item(
            "Dropdown select",
            small_select(g, ("op", 1), &OPS, 140., cx),
        ))
        .child(item(
            "The … menu",
            drop(
                g,
                ("more", 0),
                Button::ghost("more-b").icon("ellipsis").has_popup(),
                more,
                cx,
            ),
        ));
    let mut dropl = Popover::new("g-dl").menu().w(px(160.));
    for (i, s) in OPS.iter().enumerate() {
        dropl = dropl.child(
            list_row(("sdl", i))
                .selected(i == 4)
                .child(
                    div()
                        .flex_1()
                        .text_color(color::foreground())
                        .child(s.to_string()),
                )
                .when(i == 2, |d| d.child(icon("check", 14., color::foreground()))),
        );
    }
    // a submenu, as Radix: open on its row, shut when the pointer reaches a sibling; its row lit while it is open
    let sub_k = ("sub", 0);
    let sub_open = g.is(sub_k);
    let mut sub = Popover::new("s-sub").menu().submenu().w(px(160.));
    for (i, s) in ["Standard", "Wider", "Full width"].into_iter().enumerate() {
        sub = sub.child(
            MenuItem::new(("sw", i))
                .label(s)
                .checked(g.at(("width", 0)) == i)
                .on_click(tap(cx, move |g, _, cx| {
                    g.pick.insert(("width", 0), i);
                    g.on.remove(&("sub", 0));
                    g.say(format!("Page width: {s}"), cx);
                })),
        );
    }
    let doc_live = Popover::new("s-doc")
        .menu()
        .w(px(220.))
        .child(
            MenuItem::new("sd1")
                .icon("page-width")
                .label("Page width")
                .submenu(true)
                .open(sub_open)
                .on_hover(crate::design::sub_hover(cx.listener(
                    move |g, on: &bool, _, cx| {
                        if *on && !g.is(sub_k) {
                            g.on.insert(sub_k);
                            cx.notify();
                        }
                    },
                )))
                .on_click(tap(cx, move |g, _, _| g.flip(sub_k)))
                .when(sub_open, |d| {
                    d.child(
                        div().absolute().top_0().left_0().child(
                            deferred(
                                crate::design::beside(
                                    Bounds::new(
                                        point(px(0.), px(-crate::design::menu::PAD)),
                                        size(px(220. - 2. * crate::design::menu::PAD), px(0.)),
                                    ),
                                    4.,
                                    false,
                                )
                                .position_mode(AnchoredPositionMode::Local)
                                .child(sub),
                            )
                            .with_priority(1),
                        ),
                    )
                }),
        )
        .child(
            MenuItem::new("sd2")
                .icon("search")
                .label("Find and replace")
                .shortcut("⌘F")
                .on_hover(shut(cx))
                .on_click(says(cx, "Find and replace")),
        )
        .child(
            MenuItem::new("sd5")
                .icon("copy")
                .label("Duplicate")
                .shortcut("⌘D")
                .on_hover(shut(cx))
                .on_click(says(cx, "Duplicate")),
        )
        .child(
            MenuItem::new("sd7")
                .icon("info")
                .label("Document info")
                .disabled(true)
                .on_hover(shut(cx)),
        )
        .child(
            MenuItem::new("sd8")
                .icon("bin")
                .label("Delete")
                .destructive(true)
                .on_hover(shut(cx))
                .on_click(says(cx, "Delete")),
        );
    let lit = Popover::new("s-lit")
        .menu()
        .w(px(220.))
        .child(MenuLabel::new("My account"))
        .child(
            MenuItem::new("sl1")
                .icon("pen-line")
                .label("Rename")
                .shortcut("⌘R")
                .selected(true),
        )
        .child(MenuItem::new("sl2").inset().label("An indented item"))
        .child(MenuItem::new("sl3").label("Show grid").checked(true))
        .child(MenuSeparator::new())
        .child(
            MenuItem::new("sl4")
                .icon("bin")
                .label("Delete")
                .destructive(true)
                .selected(false),
        );
    let lit_d = Popover::new("s-litd")
        .menu()
        .w(px(220.))
        .child(
            MenuItem::new("sd-1")
                .icon("copy")
                .label("Duplicate")
                .shortcut("⌘D"),
        )
        .child(
            MenuItem::new("sd-2")
                .icon("bin")
                .label("Delete")
                .shortcut("⌫")
                .destructive(true)
                .selected(true),
        );
    let still = row().child(item("Keyboard row lit (title, shortcut, indent, check)", lit)).child(item("Destructive item lit", lit_d)).child(item("Submenu (hover \"Page width\" to open, click to close): the parent row stays lit while open; the submenu shuts when the pointer moves to a sibling row (Radix)", doc_live).max_w(px(300.))).child(item("Field menu · second item hovered", field_menu("sfm", Some(1), cx))).child(item("Dropdown select · fifth item hovered", dropl));
    div()
        .flex()
        .flex_col()
        .gap(px(32.))
        .child(group("Live · app", app))
        .child(group("Live · fields", table))
        .child(group("Submenus and still states", still))
}

// ---- Dialogs ----

/// The field form's body: title, type (its list unfolds in place), options, allow multiple.
fn form_body(g: &Gallery, w: &Window, cx: &mut Cx) -> Div {
    let gg = geo();
    let lab = |s: &str, el: AnyElement| {
        div()
            .flex()
            .flex_col()
            .gap(px(gg.label_gap))
            .child(field_label(s.to_string()))
            .child(el)
    };
    let k = ("type", 1);
    let unfolded = g.is(("types-open", 0));
    let (glyph, name) = TYPES[g.at(k)];
    let mut types = inset_list("ft-list").child(menu_title("Basics"));
    for (i, (glyph, name)) in TYPES.iter().enumerate() {
        types = types.child(
            menu_row(("ftl", i))
                .icon(glyph.to_string())
                .label(name.to_string())
                .checked(g.at(k) == i)
                .on_click(tap(cx, move |g, _, _| {
                    g.pick.insert(k, i);
                    g.on.remove(&("types-open", 0));
                })),
        );
    }
    let trigger = Field::select("fo-t")
        .open(unfolded)
        .child(icon(glyph, 16., color::muted_foreground()))
        .child(t(name))
        .on_click(tap(cx, |g, _, _| g.flip(("types-open", 0))));
    let mut opts = div().flex().flex_col().gap(px(6.));
    for (n, &slot) in g.rows["opts"].iter().enumerate() {
        let label = OPTIONS
            .iter()
            .find(|o| o.1 as usize == slot)
            .map_or("New option", |o| o.0);
        opts = opts.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    swatch(("fo-c", n), tag_colors(slot as u8).0, 20., false).on_click(tap(
                        cx,
                        move |g, _, _| {
                            let v = g.rows.get_mut("opts").unwrap();
                            v[n] = (v[n] + 1) % 10;
                        },
                    )),
                )
                .child(input_box(("fo-i", n)).flex_1().child(t(label)))
                .child(close_btn(("fo-x", n)).on_click(tap(cx, move |g, _, _| {
                    g.rows.get_mut("opts").unwrap().remove(n);
                }))),
        );
    }
    let opts = opts.child(
        div()
            .flex()
            .child(
                ghost_btn("fo-add", "plus", "Add option").on_click(tap(cx, |g, _, _| {
                    let v = g.rows.get_mut("opts").unwrap();
                    let next = (v.last().copied().unwrap_or(0) + 1) % 10;
                    v.push(next);
                })),
            ),
    );
    div()
        .flex()
        .flex_col()
        .gap(px(gg.popover_gap))
        .child(lab(
            "Title",
            field_in(&g.inputs.title, w, cx).into_any_element(),
        ))
        .child(lab(
            "Field type",
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(trigger)
                .when(unfolded, |d| d.child(types))
                .into_any_element(),
        ))
        .when(matches!(g.at(k), 1 | 2), |d| {
            d.child(lab("Options", opts.into_any_element()))
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(t("Allow multiple"))
                .child(toggle(("multi", 0), cx, g.is(("multi", 0)), true)),
        )
}
fn form_footer(cx: &mut Cx) -> Div {
    div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(plain_btn("fo-c", "Cancel").on_click(tap(cx, |g, _, cx| {
            g.dialog = None;
            g.say("Cancelled", cx);
        })))
        .child(primary_btn("fo-o", "OK").on_click(tap(cx, |g, _, cx| {
            g.dialog = None;
            let s = g.inputs.title.read(cx).text.clone();
            g.say(format!("Saved field \"{s}\""), cx);
        })))
}

/// The open dialog over a scrim: a click on the scrim, Cancel, OK or Esc closes it.
pub fn dialog(g: &mut Gallery, which: &'static str, w: &mut Window, cx: &mut Cx) -> Div {
    let close = |id: &'static str, label: &'static str, cx: &mut Cx| {
        Button::outline(id)
            .label(label)
            .on_click(tap(cx, |g, _, _| g.dialog = None))
    };
    let card = match which {
        "delete" => Dialog::alert("dg1")
            .occlude()
            .title("Delete \"Weekly report\"?")
            .description("The document moves to the trash; it can be restored for 30 days.")
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(close("dg1-n", "Cancel", cx))
                    .child(Button::destructive("dg1-y").label("Delete").on_click(tap(
                        cx,
                        |g, _, cx| {
                            g.dialog = None;
                            g.say("Deleted (not really)", cx);
                        },
                    ))),
            ),
        "rename" => Dialog::new("dg2")
            .occlude()
            .title("Rename")
            .closable(tap(cx, |g, _, _| g.dialog = None))
            .child(field_in(&g.inputs.rename, w, cx))
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(close("dg2-n", "Cancel", cx))
                    .child(
                        Button::primary("dg2-y")
                            .label("OK")
                            .on_click(tap(cx, |g, _, cx| {
                                g.dialog = None;
                                let s = g.inputs.rename.read(cx).text.clone();
                                g.say(format!("Renamed to \"{s}\""), cx);
                            })),
                    ),
            ),
        _ => Dialog::new("dg3")
            .occlude()
            .w(px(400.))
            .title("New field")
            .closable(tap(cx, |g, _, _| g.dialog = None))
            .child(form_body(g, w, cx))
            .footer(form_footer(cx)),
    };
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("scrim")
                .absolute()
                .inset_0()
                .bg(color::overlay())
                .occlude()
                .on_click(tap(cx, |g, _, _| g.dialog = None)),
        )
        .child(card)
}

pub fn dialogs(g: &mut Gallery, w: &mut Window, cx: &mut Cx) -> Div {
    let open = |b: Button, which: &'static str, cx: &mut Cx| {
        b.on_click(tap(cx, move |g, _, _| g.dialog = Some(which)))
    };
    let live = row()
        .child(item(
            "Confirm (destructive)",
            open(
                Button::destructive("o1").label("Delete document…"),
                "delete",
                cx,
            ),
        ))
        .child(item(
            "Form (rename)",
            open(Button::outline("o2").label("Rename…"), "rename", cx),
        ))
        .child(item(
            "Form · new field",
            open(Button::primary("o3").label("New field…"), "field", cx),
        ))
        // one input draws in one place: while a dialog holds the form, it is not drawn here too
        .child(item(
            "The form dialog itself (type unfolds, options add/remove, swatches cycle)",
            if g.dialog.is_some() {
                small("(in the dialog)").into_any_element()
            } else {
                Popover::new("form")
                    .padded()
                    .w(px(340.))
                    .child(form_body(g, w, cx))
                    .child(form_footer(cx))
                    .into_any_element()
            },
        ));
    let still = row()
        .child(item(
            "AlertDialog · confirm (no ×)",
            Dialog::alert("s-dg1")
                .title("Delete \"Weekly report\"?")
                .description("The document moves to the trash; it can be restored for 30 days.")
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(Button::outline("s-dg1-n").label("Cancel"))
                        .child(Button::destructive("s-dg1-y").label("Delete")),
                ),
        ))
        .child(item(
            "Dialog · form (typing, with ×)",
            Dialog::new("s-dg2")
                .w(px(420.))
                .title("Rename")
                .closable(|_, _, _| {})
                .child(
                    Field::new("s-dg2-f")
                        .focused(true)
                        .child(t("Weekly report · week 47")),
                )
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(Button::outline("s-dg2-n").label("Cancel"))
                        .child(Button::primary("s-dg2-y").label("OK")),
                ),
        ));
    two(live, still)
}

// ---- Cards ----

pub fn cards(g: &mut Gallery, _w: &mut Window, cx: &mut Cx) -> Div {
    let line = |k: K, title: &'static str, about: &'static str, cx: &mut Cx| {
        Item::new(title).description(Some(about)).child(
            div()
                .id(k)
                .cursor_default()
                .on_click(tap(cx, move |g, _, _| g.flip(k)))
                .child(Switch::new(g.is(k))),
        )
    };
    let card = Card::new("card-live")
        .w(px(420.))
        .child(line(
            ("card-sw", 0),
            "Spell check",
            "Wavy underline under misspelled words while typing",
            cx,
        ))
        .child(Separator::new())
        .child(line(
            ("card-sw", 1),
            "Auto-close brackets",
            "Completes the closing bracket when you type an opening one",
            cx,
        ));
    // ScrollArea: a menu capped by `Popover::fit` and a square box, each under the shared scrollbar
    let long = (0..14usize).fold(
        Popover::new("sa-menu").menu().fit(200.).w(px(200.)),
        |d, i| {
            d.child(
                MenuItem::new(("sa-item", i))
                    .icon("doc")
                    .label(format!("Item {}", i + 1))
                    .on_click(says(cx, "Scroll menu")),
            )
        },
    );
    let boxed = {
        thread_local! { static H: ScrollHandle = ScrollHandle::new(); }
        let h = H.with(|h| h.clone());
        div()
            .id("sa-box")
            .w(px(220.))
            .h(px(160.))
            .border_1()
            .border_color(color::border())
            .overflow_y_scroll()
            .track_scroll(&h)
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .children((0..16usize).map(|i| t(&format!("Body line {}", i + 1))))
            .child(crate::design::scroll::bar("gallery-sa-box", &h, 0.))
    };
    let live = row()
        .child(item(
            "Card + Item (settings group, switches clickable)",
            card,
        ))
        .child(item(
            "ScrollArea · height-capped menu (hover to show scroll, draggable)",
            long,
        ))
        .child(item("ScrollArea · boxed", boxed));
    let still = row().child(item(
        "Separator · horizontal / vertical",
        div()
            .w(px(200.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(t("Top"))
            .child(Separator::new())
            .child(
                div()
                    .h(px(20.))
                    .flex()
                    .gap(px(12.))
                    .child(t("Left"))
                    .child(Separator::new().vertical())
                    .child(t("Right")),
            ),
    ));
    two(live, still)
}

// ---- Toasts ----

const LONG: &str = "Opened \"My Obsidian vault (reading notes, work logs and travel plans from 2019—2026 are all here)\" in place; edits made in Obsidian will show here directly, and edits made here are written back to the original files";

/// The toasts the Toasts page's buttons and samples show.
fn sample(which: usize) -> Toast {
    match which {
        0 => Toast::new(ToastTone::Success, "Copied as Markdown"),
        1 => Toast::new(ToastTone::Error, "Export failed, please retry"),
        2 => Toast::new(ToastTone::Info, "Importing…"),
        3 => Toast::new(ToastTone::Success, "Copied \"Weekly report\" to \"Work\"")
            .description("The original folder is unchanged"),
        4 => Toast::new(ToastTone::Success, "Deleted \"Weekly report\"").action("Undo", |_, _| {}),
        5 => Toast::new(ToastTone::Info, LONG),
        _ => Toast::new(ToastTone::Info, "Syncing 3 files")
            .description("Click the × at the top left to dismiss it for now")
            .close_button(),
    }
}

pub fn toasts(_g: &mut Gallery, _w: &mut Window, cx: &mut Cx) -> Div {
    let push = |id: &'static str, name: &'static str, which: &'static [usize], cx: &mut Cx| {
        Button::outline(id).label(name).on_click(cx.listener(
            move |_, _, window: &mut Window, cx| {
                for &i in which {
                    let t = sample(i);
                    // the action says it ran, here at the panel's foot
                    let t = if i == 4 {
                        let me = cx.entity().downgrade();
                        t.action("Undo", move |_, cx| {
                            let _ = me.update(cx, |g, cx| {
                                g.say("Undid \"Deleted \\\"Weekly report\\\"\"", cx)
                            });
                        })
                    } else {
                        t
                    };
                    crate::design::toast::show(window.window_handle(), t, cx);
                }
            },
        ))
    };
    let live = row().child(item(
        "Pops up at the top of the window (hover pauses and expands, Esc closes the frontmost one)",
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .w(px(560.))
            .child(push("tp-ok", "Success", &[0], cx))
            .child(push("tp-err", "Error", &[1], cx))
            .child(push("tp-info", "Info", &[2], cx))
            .child(push("tp-desc", "With description", &[3], cx))
            .child(push("tp-act", "With undo (6 s)", &[4], cx))
            .child(push("tp-long", "Long text", &[5], cx))
            .child(push("tp-close", "With close button", &[6], cx))
            .child(push("tp-stack", "Three at once (stacking)", &[0, 3, 4], cx)),
    ));
    let col = |v: &[usize]| {
        v.iter()
            .fold(div().flex().flex_col().gap(px(14.)), |d, &i| {
                d.child(sample(i))
            })
    };
    let still = row()
        .child(item("Toast · success / error / info", col(&[0, 1, 2])))
        .child(item(
            "With description / action / close button",
            col(&[3, 4, 6]),
        ))
        .child(item(
            "Long text: wraps, ellipsis after three lines",
            col(&[5]),
        ));
    two(live, still)
}

// ---- Panels ----

pub fn panels(g: &mut Gallery, w: &mut Window, cx: &mut Cx) -> Div {
    let gg = geo();
    let mut filter = Popover::new("p-filter")
        .padded()
        .gap(px(gg.panel_gap))
        .w(px(560.))
        .child(panel_title("Set filter conditions"))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(text_sm()))
                .text_color(color::muted_foreground())
                .child("Match")
                .child(small_select(g, ("all", 0), &["All", "Any"], 76., cx))
                .child("conditions"),
        );
    for (n, &c) in g.rows["filter"].clone().iter().enumerate() {
        let value = if n == 1 && c == 1 {
            small_in(&g.inputs.value, "", w, cx)
                .flex_1()
                .into_any_element()
        } else {
            pick_box(
                ("pf-v", c),
                div()
                    .flex()
                    .gap(px(4.))
                    .child(tag("Reading", 0))
                    .child(tag("Next", 9)),
            )
            .flex_1()
            .into_any_element()
        };
        filter = filter.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(field_select(g, ("pf-f", c), 148., cx))
                .child(small_select(g, ("pf-o", c), &OPS, 108., cx))
                .child(div().flex_1().flex().child(value))
                .child(close_btn(("pf-x", c)).on_click(tap(cx, move |g, _, _| {
                    g.rows.get_mut("filter").unwrap().retain(|&x| x != c);
                }))),
        );
    }
    let filter = filter.child(div().flex().child(
        ghost_btn("pf-add", "plus", "Add condition").on_click(tap(cx, |g, _, _| {
            let v = g.rows.get_mut("filter").unwrap();
            let n = v.iter().max().map_or(0, |m| m + 1);
            v.push(n);
            g.pick.insert(("pf-f", n), 2);
        })),
    ));
    let mut sort = Popover::new("p-sort")
        .padded()
        .gap(px(gg.panel_gap))
        .w(px(400.))
        .child(panel_title("Set sort conditions"));
    for &c in g.rows["sort"].clone().iter() {
        sort = sort.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(field_select(g, ("ps-f", c), 140., cx))
                .child(segs(g, ("ps-s", c), &["A → Z", "Z → A"], cx).flex_1())
                .child(close_btn(("ps-x", c)).on_click(tap(cx, move |g, _, _| {
                    g.rows.get_mut("sort").unwrap().retain(|&x| x != c);
                }))),
        );
    }
    let sort = sort.child(
        div().flex().child(
            ghost_btn("ps-add", "plus", "Add sort").on_click(tap(cx, |g, _, _| {
                let v = g.rows.get_mut("sort").unwrap();
                let n = v.iter().max().map_or(0, |m| m + 1);
                v.push(n);
            })),
        ),
    );
    let mut list = Popover::new("p-fl").menu().w(px(280.)).child(
        div()
            .h(px(36.))
            .px(px(12.))
            .mb(px(4.))
            .flex()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(color::border())
            .child(icon("search", 14., color::placeholder()))
            .child(faint("Search fields")),
    );
    for (i, (glyph, name)) in FIELDS.iter().enumerate() {
        let first = i == 0;
        let shown = first || g.is(("fl", i));
        let fg = if shown {
            color::foreground()
        } else {
            color::placeholder()
        };
        list = list.child(
            list_row(("pl", i))
                .h(px(34.))
                .gap(px(6.))
                .when(!first, |d| {
                    d.child(icon("grip-vertical", 14., color::placeholder()))
                })
                .child(icon(
                    glyph,
                    15.,
                    if shown {
                        color::muted_foreground()
                    } else {
                        color::placeholder()
                    },
                ))
                .child(div().text_color(fg).child(name.to_string()))
                .when(first, |d| {
                    d.child(icon("ft-lock", 14., color::muted_foreground()))
                })
                .child(div().flex_1())
                .when(!first, |d| d.child(toggle(("fl", i), cx, shown, true))),
        );
        if first {
            list = list.child(menu_rule());
        }
    }
    let list = list
        .child(menu_rule())
        .child(
            div()
                .px(px(6.))
                .flex()
                .gap(px(4.))
                .child(
                    ghost_btn("pl-a", "", "Show all").on_click(tap(cx, |g, _, _| {
                        for i in 1..5 {
                            g.on.insert(("fl", i));
                        }
                    })),
                )
                .child(
                    ghost_btn("pl-n", "", "Hide all").on_click(tap(cx, |g, _, _| {
                        for i in 1..5 {
                            g.on.remove(&("fl", i));
                        }
                    })),
                ),
        )
        .child(menu_rule())
        .child(menu_item("pl-add", "plus", "New field", false).on_click(says(cx, "New field")));
    let pk = g.at(("pk", 0));
    let color_panel = Popover::new("p-color")
        .padded()
        .gap(px(gg.panel_gap))
        .w(px(560.))
        .child(panel_title("Set fill conditions"))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(swatch("pk-s", tag_colors(pk as u8).0, gg.field_sm_h, true))
                .child(field_select(g, ("pk-f", 0), 120., cx))
                .child(small_select(g, ("pk-o", 0), &OPS, 108., cx))
                .child(pick_box("pk-v", div().flex().child(tag("Set aside", 3))).flex_1())
                .child(close_btn("pk-x").on_click(says(cx, "Delete condition"))),
        )
        .child(swatches(g, ("pk", 0), 10, 22., cx))
        .child(div().flex().child(
            ghost_btn("pk-add", "plus", "Add condition").on_click(says(cx, "Add condition")),
        ));
    let live = row()
        .child(item(
            "Filter (conditions add/remove, field and operator pickable, values typeable)",
            filter,
        ))
        .child(item("Sort", sort))
        .child(item("Field config (toggle show/hide)", list))
        .child(item("Fill (click a swatch to recolour)", color_panel));
    div()
        .flex()
        .flex_col()
        .gap(px(32.))
        .child(group("Live", live))
}

// ---- Toolbars ----

pub fn bars(g: &mut Gallery, _w: &mut Window, cx: &mut Cx) -> Div {
    const TOOLS: [(&str, usize); 6] = [
        ("view-settings", 1),
        ("text-search", 2),
        ("view-list", 1),
        ("sort-down", 2),
        ("list", 1),
        ("palette", 1),
    ];
    let mut tools = div().flex().items_center().gap(px(4.)).child(
        Button::ghost("tb-a")
            .icon("plus")
            .on_click(says(cx, "Add record")),
    );
    for (i, (glyph, n)) in TOOLS.iter().enumerate() {
        let k = ("tb", i);
        tools = tools.child(
            tool_btn(k, glyph, if g.is(k) { *n } else { 0 })
                .on_click(tap(cx, move |g, _, _| g.flip(k))),
        );
    }
    let bar = div()
        .w(px(620.))
        .h(px(44.))
        .px(px(12.))
        .flex()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(line())
        .child(tools)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    Button::ghost("tb-u")
                        .icon("undo")
                        .on_click(says(cx, "Undo")),
                )
                .child(
                    Button::ghost("tb-r")
                        .icon("redo")
                        .on_click(says(cx, "Redo")),
                )
                .child(
                    Button::ghost("tb-f")
                        .icon("search")
                        .on_click(tap(cx, |g, _, _| {
                            g.on.remove(&("find-off", 0));
                        })),
                )
                .child(
                    Button::ghost("tb-m")
                        .icon("ellipsis")
                        .on_click(says(cx, "More")),
                ),
        );
    let selbar = if g.is(("sel-off", 0)) {
        ghost_btn("sb-back", "undo", "Select 3 again")
            .on_click(tap(cx, |g, _, _| {
                g.on.remove(&("sel-off", 0));
            }))
            .into_any_element()
    } else {
        Popover::new("selbar")
            .h(px(44.))
            .px(px(12.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(t("3 records selected"))
            .child(div().w(px(1.)).h(px(16.)).bg(color::border()))
            .child(ghost_btn("sb-1", "copy", "Duplicate").on_click(says(cx, "Duplicate")))
            .child(ghost_btn("sb-2", "bin", "Delete").on_click(says(cx, "Delete")))
            .child(
                ghost_btn("sb-3", "x", "Clear selection").on_click(tap(cx, |g, _, _| {
                    g.on.insert(("sel-off", 0));
                })),
            )
            .into_any_element()
    };
    let at = g.at(("found", 0));
    let find = if g.is(("find-off", 0)) {
        small("Closed (click the toolbar search to reopen)").into_any_element()
    } else {
        Popover::new("find")
            .h(px(40.))
            .w(px(320.))
            .px(px(10.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(icon("search", 14., color::placeholder()))
            .child(text_in(
                &g.inputs.find,
                div().flex_1().min_w_0().flex().items_center(),
                cx,
            ))
            .child(small(&format!("{}/7", at + 1)))
            .child(
                Button::ghost("fb-p")
                    .icon("chevron-left")
                    .sized(ButtonSize::Xs)
                    .on_click(tap(cx, |g, _, _| {
                        let n = g.at(("found", 0));
                        g.pick.insert(("found", 0), (n + 6) % 7);
                    })),
            )
            .child(
                Button::ghost("fb-n")
                    .icon("chevron-right")
                    .sized(ButtonSize::Xs)
                    .on_click(tap(cx, |g, _, _| {
                        let n = g.at(("found", 0));
                        g.pick.insert(("found", 0), (n + 1) % 7);
                    })),
            )
            .child(
                Button::ghost("fb-x")
                    .icon("x")
                    .sized(ButtonSize::Xs)
                    .on_click(tap(cx, |g, _, _| {
                        g.on.insert(("find-off", 0));
                    })),
            )
            .into_any_element()
    };
    // The focus mode header: empty until the pointer is on it (`focus::focus_bar`)
    let lit = g.is(("focus-top", 0));
    let focus = div()
        .id("focus-top")
        .w(px(420.))
        .h(px(48.))
        .px(px(12.))
        .flex()
        .items_center()
        .border_b_1()
        .border_color(line())
        .on_hover(tap(cx, |g, _, _| g.flip(("focus-top", 0))))
        .justify_end()
        .child(
            div()
                .opacity(if lit { 1. } else { 0. })
                .child(crate::focus::exit_button("focus-exit").on_click(says(cx, "Exit"))),
        );
    let live = row()
        .child(item("Toolbar (tools toggle on click)", bar))
        .child(item("Action bar after selecting records", selbar))
        .child(item("In-table search (typeable, previous / next)", find))
        .child(item("Focus mode top bar (appears on hover)", focus));
    div()
        .flex()
        .flex_col()
        .gap(px(32.))
        .child(group("Live", live))
}

// ---- Table ----

/// A toolbar as the editor's selection toolbar lays it out: T▾ | ≡▾ | six marks, A▾ | More.
fn text_toolbar(
    id: &'static str,
    pressed: [bool; 6],
    open: Option<usize>,
    live: Option<&Gallery>,
    cx: &mut Cx,
) -> crate::design::Toolbar {
    use crate::design::{ButtonGroup, ButtonGroupSeparator, Toggle, Toolbar};
    const MARKS: [&str; 6] = [
        "bold",
        "strikethrough",
        "italic",
        "underline",
        "link",
        "code",
    ];
    let trigger = |k: usize, ic: &'static str| {
        Button::ghost((id, k))
            .sized(ButtonSize::Sm)
            .editor_icon(ic)
            .icon_end("chevron-down")
            .has_popup()
            .selected(open == Some(k))
    };
    let turn = if live.is_some() {
        trigger(0, "type").on_click(tap(cx, |g, _, _| g.flip(("tb-turn", 0))))
    } else {
        trigger(0, "type")
    };
    let mut bar = Toolbar::new(id)
        .child(turn)
        .child(ButtonGroupSeparator::new())
        .child(trigger(1, "align-left"))
        .child(ButtonGroupSeparator::new());
    for (i, ic) in MARKS.iter().enumerate() {
        let k = ("tbm", i);
        let t = Toggle::new((id, 10 + i))
            .editor_icon(*ic)
            .pressed(match live {
                Some(g) => g.is(k),
                None => pressed[i],
            });
        bar = bar.child(if live.is_some() && i != 4 {
            t.on_click(tap(cx, move |g, _, _| g.flip(k)))
        } else {
            t
        });
    }
    // the A shows the last colours (content): the editor's default, the light-yellow highlight
    let hl = crate::editor_theme::bg_color("light-yellow").unwrap_or(color::muted());
    let a = div()
        .size(px(20.))
        .rounded(px(2.))
        .bg(hl)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(16.))
        .text_color(crate::theme::on_mark(color::foreground()))
        .child("A");
    bar.child(
        ButtonGroup::new()
            .child(Button::ghost((id, 20usize)).sized(ButtonSize::Sm).child(a))
            .child(
                Button::ghost((id, 21usize))
                    .sized(ButtonSize::Sm)
                    .icon("chevron-down")
                    .has_popup()
                    .selected(open == Some(2)),
            ),
    )
    .child(ButtonGroupSeparator::new())
    .child(
        Button::ghost((id, 22usize))
            .sized(ButtonSize::Sm)
            .editor_icon("layout-grid")
            .has_popup()
            .selected(open == Some(3)),
    )
}

pub fn toolbars(g: &mut Gallery, _w: &mut Window, cx: &mut Cx) -> Div {
    use crate::design::toolbar::block_handle;
    use crate::design::{ButtonGroup, Toggle, ToggleSize};
    let open = g.is(("tb-turn", 0)).then_some(0);
    let turn = text_toolbar("tbl", [false; 6], open, Some(g), cx);
    let turn = if open.is_some() {
        turn.overlay(
            div().absolute().top(px(44.)).left(px(4.)).child(
                Popover::new("tbl-menu")
                    .menu()
                    .w(px(200.))
                    .child(
                        MenuItem::new("tbl-m0")
                            .editor_icon("type")
                            .label("Body")
                            .checked(true)
                            .on_click(tap(cx, |g, _, _| g.flip(("tb-turn", 0)))),
                    )
                    .child(
                        MenuItem::new("tbl-m1")
                            .editor_icon("heading-1")
                            .label("Heading 1")
                            .checked(false)
                            .on_click(tap(cx, |g, _, _| g.flip(("tb-turn", 0)))),
                    ),
            ),
        )
    } else {
        turn
    };
    let toggles = div().flex().items_center().gap(px(4.)).children(
        ["bold", "italic", "underline"]
            .iter()
            .enumerate()
            .map(|(i, ic)| {
                let k = ("tgl", i);
                Toggle::new(k)
                    .editor_icon(*ic)
                    .pressed(g.is(k))
                    .on_click(tap(cx, move |g, _, _| g.flip(k)))
            }),
    );
    let handles = div()
        .flex()
        .items_center()
        .gap(px(16.))
        .child(
            block_handle(
                900,
                Some(crate::editor_ui::icon(
                    "list-ordered",
                    12.,
                    crate::editor::overlays::kind_color(&crate::model::BlockKind::Bullet),
                )),
                42.,
                g.is(("hdl", 0)),
            )
            .on_click(tap(cx, |g, _, _| g.flip(("hdl", 0)))),
        )
        .child(
            block_handle(901, None, 28., g.is(("hdl", 1)))
                .on_click(tap(cx, |g, _, _| g.flip(("hdl", 1)))),
        );
    let live = row()
        .child(item(
            "Toolbar (selection toolbar layout; T▾ expands on click, marks toggle on click)",
            div()
                .pb(px(if open.is_some() { 96. } else { 0. }))
                .child(turn),
        ))
        .child(item("Toggle（sm）", toggles))
        .child(item("Block handle (click = menu open)", handles));
    let t = |id: &'static str| Toggle::new(id).editor_icon("bold");
    let still = row()
        .child(item(
            "Toggle sm · off / on / disabled / on and disabled",
            div()
                .flex()
                .gap(px(8.))
                .child(t("ts0"))
                .child(t("ts1").pressed(true))
                .child(t("ts2").disabled(true))
                .child(t("ts3").pressed(true).disabled(true)),
        ))
        .child(item(
            "Toggle default / lg · with text",
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(t("td0").sized(ToggleSize::Default).pressed(true))
                .child(t("tl0").sized(ToggleSize::Lg))
                .child(
                    Toggle::new("tlb")
                        .editor_icon("italic")
                        .label("Italic")
                        .sized(ToggleSize::Default),
                ),
        ))
        .child(item(
            "Toggle outline · off / on",
            div()
                .flex()
                .gap(px(8.))
                .child(t("to0").outline())
                .child(t("to1").outline().pressed(true)),
        ))
        .child(item(
            "ButtonGroup · outline / ghost split buttons",
            div()
                .flex()
                .gap(px(16.))
                .child(
                    ButtonGroup::new()
                        .child(Button::outline("bg0").sized(ButtonSize::Sm).label("Merge"))
                        .child(
                            Button::outline("bg1")
                                .sized(ButtonSize::Sm)
                                .icon("chevron-down")
                                .has_popup(),
                        ),
                )
                .child(
                    ButtonGroup::new()
                        .child(Button::ghost("bg2").sized(ButtonSize::Sm).label("Apply"))
                        .child(
                            Button::ghost("bg3")
                                .sized(ButtonSize::Sm)
                                .icon("chevron-down")
                                .has_popup()
                                .selected(true),
                        ),
                ),
        ))
        .child(item(
            "Toolbar · bold on",
            text_toolbar(
                "tbs0",
                [true, false, false, false, false, false],
                None,
                None,
                cx,
            ),
        ))
        .child(item(
            "Toolbar · T▾ open",
            text_toolbar("tbs1", [false; 6], Some(0), None, cx),
        ))
        .child(item(
            "Toolbar · A▾ open",
            text_toolbar("tbs2", [false; 6], Some(2), None, cx),
        ))
        .child(item(
            "Block handle · plain / menu open / empty line + / + menu open",
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .child(block_handle(
                    910,
                    Some(crate::editor_ui::icon(
                        "list",
                        12.,
                        crate::editor::overlays::kind_color(&crate::model::BlockKind::Bullet),
                    )),
                    42.,
                    false,
                ))
                .child(block_handle(
                    911,
                    Some(crate::editor_ui::icon(
                        "list",
                        12.,
                        crate::editor::overlays::kind_color(&crate::model::BlockKind::Bullet),
                    )),
                    42.,
                    true,
                ))
                .child(block_handle(912, None, 28., false))
                .child(block_handle(913, None, 28., true)),
        ));
    two(live, still)
}

/// Phone and tablet (src/delu_mobile/): the touch components as stills; the draggable sheet and the swipe card
/// are on the web demo (`?demo=mobile`), because they need a finger or a pan.
pub fn mobile(_g: &mut Gallery, _w: &mut Window, _cx: &mut Cx) -> Div {
    let mut r = row();
    for (title, el) in crate::delu_mobile::demo::stills() {
        r = r.child(item(title, div().w(px(358.)).child(el)));
    }
    r
}

/// delu: vendor patch 0153 — one line of title-size text painted with a scale
/// matrix, scaled by the slider (the toggles page's `("sld", 0)` tenths:
/// scale 0.4 at 0, 1.0 at 6, 1.4 at 10). The stills are the same line at scale
/// 1.0 and at a real 15 px shaping, so a screenshot can tell a matrix scale
/// from a smaller font.
pub fn glyph_transform(g: &mut Gallery, _w: &mut Window, cx: &mut Cx) -> Div {
    let scale = 0.4 + g.at(("sld", 0)) as f32 * 0.1;
    let sample = canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let text = "Title travels";
            let mut style = window.text_style();
            style.font_family = crate::theme::ui_family().into();
            style.font_size = px(38.).into();
            let run = style.to_run(text.len());
            let line = window
                .text_system()
                .shape_line(text.into(), px(38.), &[run], None);
            let origin = bounds.origin + point(px(8.), px(4.));
            let device = origin.scale(window.scale_factor());
            let matrix = TransformationMatrix::unit()
                .translate(device)
                .scale(Size {
                    width: scale,
                    height: scale,
                })
                .translate(origin.scale(-window.scale_factor()));
            let _ = line.paint_transformed(origin, px(46.), matrix, window, cx);
        },
    );
    let live = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .border_1()
                .border_color(color::border())
                .child(sample.w(px(460.)).h(px(56.))),
        )
        .child(slider(g, cx));
    let plain = canvas(
        |_, _, _| (),
        |bounds, _, window, cx| {
            let text = "Title travels";
            let mut style = window.text_style();
            style.font_family = crate::theme::ui_family().into();
            style.font_size = px(38.).into();
            let run = style.to_run(text.len());
            let line = window
                .text_system()
                .shape_line(text.into(), px(38.), &[run], None);
            let origin = bounds.origin + point(px(8.), px(4.));
            let _ = line.paint(origin, px(46.), TextAlign::Left, None, window, cx);
        },
    );
    let still = item(
        "38 px plain paint (scale 1.0 comparison)",
        div()
            .border_1()
            .border_color(color::border())
            .child(plain.w(px(460.)).h(px(56.))),
    );
    two(
        item("Glyph transform (0153) — slider 0.4×–1.4×", live),
        still,
    )
}

/// The history-scrub morph table (`editor::version_morph`): two texts and a
/// slider. Stayed words slide from their old place to their new one, cut
/// words fade out, added words fade in.
pub fn history_morph(g: &mut Gallery, _w: &mut Window, cx: &mut Cx) -> Div {
    let t = g.at(("sld", 0)) as f32 / 10.;
    let blend = crate::editor::version_morph::MorphPreview {
        old: "The river path was still in the early morning, and we walked slowly \
              past the old mill, talking about the maps we had folded into the side pocket.",
        new: "The river path was still in the early morning, and we walked slowly \
              past the old mill, talking about the letters we had folded into \
              the side pocket of the bag.",
        t,
    };
    let demo_ticks: Vec<crate::design::ScrubTick> = (0..12)
        .map(|i| crate::design::ScrubTick {
            named: i % 4 == 2,
            dim: i == 4,
            now: false,
            label: format!("5 Dec, {:02}:00", 9 + i),
        })
        .chain([crate::design::ScrubTick {
            named: false,
            dim: false,
            now: true,
            label: "Now".to_string(),
        }])
        .collect();
    let scrub_value = g.pick.get(&("scrub", 0)).map_or(1., |v| *v as f32 / 10.);
    group(
        "Live",
        row()
            .child(item(
                "History scrub: old → new (drag the slider)",
                div().w(px(560.)).child(blend),
            ))
            .child(item("Slider", slider(g, cx)))
            .child(item(
                "Scrubber (drag the handle)",
                div().w(px(320.)).child(
                    crate::design::Scrubber::new("g-scrub", demo_ticks, scrub_value)
                        .label_at(g.is(("scrub-drag", 0)).then_some(scrub_value))
                        .on_drag({
                            let l = cx.listener(|g, v: &f32, _, cx| {
                                g.pick.insert(("scrub", 0), (v * 10.).round() as usize);
                                g.on.insert(("scrub-drag", 0));
                                cx.notify();
                            });
                            move |v: f32, window, cx| l(&v, window, cx)
                        })
                        .on_release({
                            let l = cx.listener(|g, v: &f32, _, cx| {
                                g.pick.insert(("scrub", 0), (v * 10.).round() as usize);
                                g.on.remove(&("scrub-drag", 0));
                                cx.notify();
                            });
                            move |v: f32, window, cx| l(&v, window, cx)
                        }),
                ),
            )),
    )
}
