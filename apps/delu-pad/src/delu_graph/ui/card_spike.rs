//! THROWAWAY spike for the graph-zoom gate (slice 2, `docs/plans/graph-zoom-into-note.md`
//! section 4): one note's first screen painted in the Graph at a zoom-tied scale, through
//! the four raster steps, using patch 0153's transformed glyph paint (plus 0156's
//! wrapped-line form). Behind `dev-seed`
//! (and in tests); deleted or kept out of release once the gate is decided. No landing,
//! no editor: the card is inert text on the canvas.
//!
//! The raster steps are body size x [0.35, 0.5, 0.71, 1]: at any display scale the text
//! is drawn scaled down from the next step up, never scaled up, so the atlas holds at
//! most those four rasterisations of the same glyphs.

use gpui::{
    App, Bounds, ContentMask, FontWeight, Pixels, Point, TextAlign, TextRun, TransformationMatrix,
    Window, WrappedLine, point, px, size,
};

/// The four raster steps (fractions of body size).
pub(crate) const STEPS: [f32; 4] = [0.35, 0.5, 0.71, 1.0];
/// Body size the card is laid out at, px.
pub(crate) const BODY_PX: f32 = 17.;
/// Line height at body size, px.
pub(crate) const LINE_PX: f32 = 25.;
/// Page width the card text is laid out at (body px, before any step scaling).
pub(crate) const PAGE_W: f32 = 640.;

/// Latin first screen: varied ASCII prose, questions and digits (about 40 lines at
/// page width). Distinct glyphs are the point: the atlas measure counts them.
pub(crate) const LATIN: &str = "\
The harbour keeps four sorts of boats: ferries that cross at six, \
fishing smacks that leave before light, barges with timber, and the \
old pilot cutter that has not moved since the winter storms. \
\n\n\
When the tide is low the mud shows its ribs, and children run out \
with buckets to the pools. Gulls argue over the fish guts. The \
ferryman, Mr. Aldous Bex, writes the crossings in a ledger kept \
since 1962: 07:10, 09:40, 13:05, 16:55, and home by dark. \
\n\n\
What does a town owe its harbour? Rent for the boats, yes, and \
dredging, and a lamp that actually works. But also patience: \
every winter the council debates the fees, and every spring the \
smacks go out anyway, because the alternative is selling the \
nets and taking the bus to the cannery in Fairport. \
\n\n\
Count the costs plainly. Diesel at 1.42 a litre, ice at 9 a \
crate, mending a torn trawl at 3 days of work, and the licence \
renewal that rose from 85 to 120 pounds. Against that: mackerel \
at 6.50 a kilo, crab pots at 28 each, and the tourists who pay \
4 pounds merely to stand on the deck while the engine idles. \
\n\n\
The quick brown fox jumps over the lazy dog; the five boxing \
wizards jump quickly, and Jack amazed a few girls by dropping \
the antique snake vase. Sphinx of black quartz, judge my vow: \
every letter of the alphabet appears in those sentences, twice \
over before the caff opens, if you count the notice board. \
\n\n\
Here is the notice board transcribed: FOG IN CHANNEL, FERRY \
DELAYED; LOST: one red glove, lane to the pier; MEETING of the \
harbour trust, Thursday 19:30, room 3B; BOIL WATER notice for \
the south terrace until further notice from the district. \
\n\n\
In the margin of the ledger someone has pencilled: paid J. \
for rope (14.75), paid the chandler, owed the sailmaker since \
March, and a small drawing of a boat that is plainly not the \
pilot cutter. Under it, in firmer hand: it will float again. \
";

/// CJK first screen: varied common characters (about 40 lines at page width).
pub(crate) const CJK: &str = "\
清晨的港湾还没有完全醒来，渔船的灯光在水面上晃动。老人推着 \
自行车沿着堤岸慢慢走过，海风带着咸味和柴油味，远处传来汽笛 \
声。码头边的仓库顶上落满了海鸥，它们时而争吵，时而静静地 \
望着涨潮。 \
\n\n\
潮水退去以后，泥滩露出了深色的纹路。孩子们提着小桶跑向水 \
洼，弯腰去捉躲在石头下面的小蟹。卖鱼的摊位已经支起遮阳 \
棚，老板娘一边称重一边和熟客聊天，笑声里夹着算盘的声响。 \
\n\n\
渡船的时刻写在木牌上：六点十分、九点四十、下午一点零五 \
分、傍晚四点五十五分。天黑之前最后一班船靠岸，船员把缆绳 \
盘成整齐的圆圈，检查引擎的油量，把明天的捕捞计划写在小 \
本子上。码头的灯塔每隔八秒闪一次，提醒外海归来的船只注 \
意礁石的位置。 \
\n\n\
镇上的人对港湾的感情很深。有人说港湾是他们的饭碗，也有人 \
说港湾是他们看世界的一扇窗。冬天码头维修的时候，大家自 \
发地捐出木料和工具；春天第一批渔获上岸，整条街都飘着 \
煎鱼的香气。 \
\n\n\
夜里，月亮升到海面之上，银色的光带一直铺到天边。停泊的 \
船只轻轻摇晃，缆绳发出细小的吱呀声。守夜人提着手电沿堤 \
走了一圈，把散落的浮标拖回棚屋，在值班室的日志里写下今 \
天的天气、潮高和风向，然后合上灯，听着海浪慢慢入睡。 \
";

/// One script's first screen shaped at the four raster steps.
pub(crate) struct SpikeText {
    /// Wrapped lines per step, in `STEPS` order.
    pub steps: Vec<Vec<WrappedLine>>,
}

fn shape_at(window: &mut Window, text: &str, step: f32) -> Vec<WrappedLine> {
    let mut font = gpui::font(crate::theme::UI_FONT);
    font.weight = FontWeight(400.);
    let run = TextRun {
        len: text.len(),
        font,
        color: crate::theme::Theme::text(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let width = px(PAGE_W * step);
    window
        .text_system()
        .shape_text(text.into(), px(BODY_PX * step), &[run], Some(width), None)
        .map(|lines| lines.into_iter().collect())
        .unwrap_or_default()
}
/// Shapes both scripts at every step (once; the canvas caches it while the spike runs).
pub(crate) fn prepare(window: &mut Window) -> (SpikeText, SpikeText) {
    let make = |text: &str, window: &mut Window| SpikeText {
        steps: STEPS.iter().map(|&s| shape_at(window, text, s)).collect(),
    };
    (make(LATIN, window), make(CJK, window))
}

/// The raster step drawn at display `scale`: the smallest step at or above it.
pub(crate) fn step_at(scale: f32) -> usize {
    STEPS
        .iter()
        .position(|&s| scale <= s)
        .unwrap_or(STEPS.len() - 1)
}

/// The device-pixel matrix for the card: scale `draw` about the card's top-left
/// (device px). At `draw == 1` this is the unit matrix, which is the hand-off row's
/// whole proof: scale-1 card glyphs are the editor's own sprites at the same places.
pub(crate) fn card_matrix(
    anchor: Point<Pixels>,
    scale_factor: f32,
    draw: f32,
) -> TransformationMatrix {
    let a = anchor.scale(scale_factor);
    TransformationMatrix::unit()
        .translate(a)
        .scale(size(draw, draw))
        .translate(point(-a.x, -a.y))
}

/// The card's display scale from the Graph zoom (spike mapping of the spec's stages:
/// appears at PAGE_ZOOM 4, lands at LAND_ZOOM 12).
/// (Kept for the slices 3 to 5 decision; nothing calls it while the spike is
/// flag-gated, so the zoom mapping itself shows nothing.)
#[expect(
    dead_code,
    reason = "spike zoom mapping retained for the slices 3-5 decision; the zoom path is flag-gated off"
)]
pub(crate) fn scale_from_zoom(zoom: f32) -> f32 {
    let t = ((zoom - 4.) / 8.).clamp(0., 1.);
    0.35 + 0.65 * t
}

/// THROWAWAY: a frozen scale for screenshots, from `?spike=0.71` (web dev builds).
#[cfg(all(feature = "dev-seed", target_family = "wasm"))]
pub(crate) fn static_query_scale() -> Option<f32> {
    let window = web_sys::window()?;
    let search = window.location().search().ok()?;
    let params = web_sys::UrlSearchParams::new_with_str(&search).ok()?;
    params.get("spike")?.parse().ok()
}

/// Paints one script's card: the 40 lines at `scale` from the next step up, clipped to
/// `bounds` (window logical px). Returns emoji glyphs skipped.
pub(crate) fn paint_card(
    text: &SpikeText,
    origin: Point<Pixels>,
    scale: f32,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> usize {
    let step = step_at(scale);
    let raster = STEPS[step];
    let draw = (scale / raster).clamp(0., 1.);
    let matrix = card_matrix(origin, window.scale_factor(), draw);
    let mut skipped = 0;
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let mut y = origin.y;
        for line in text.steps[step].iter() {
            let rows = line.wrap_boundaries().len() + 1;
            let at = point(origin.x, y);
            if let Ok(n) = line.paint_transformed(
                at,
                px(LINE_PX * raster),
                TextAlign::Left,
                Some(Bounds::new(
                    at,
                    size(px(PAGE_W * raster), px(LINE_PX * raster)),
                )),
                matrix,
                window,
                cx,
            ) {
                skipped += n;
            }
            y += px(LINE_PX * raster * rows as f32);
        }
    });
    skipped
}

/// A single shaped line for the hand-off test (scale 1 == plain paint).
#[cfg(test)]
pub(crate) fn probe_line(window: &mut Window, text: &str) -> gpui::ShapedLine {
    let mut font = gpui::font(crate::theme::UI_FONT);
    font.weight = FontWeight(400.);
    let run = TextRun {
        len: text.len(),
        font,
        color: crate::theme::Theme::text(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.into(), px(BODY_PX), &[run], None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_cover_the_sweep_without_scaling_up() {
        assert_eq!(step_at(0.1), 0);
        assert_eq!(step_at(0.35), 0);
        assert_eq!(step_at(0.36), 1);
        assert_eq!(step_at(0.71), 2);
        assert_eq!(step_at(0.99), 3);
        assert_eq!(step_at(1.5), 3);
        for s in [0.35, 0.5, 0.71, 0.9, 1.0] {
            let draw = (s / STEPS[step_at(s)]).clamp(0., 1.);
            assert!(draw <= 1., "never scaled up at {s}");
            assert!(draw > 0.6, "drawn from near its size at {s}: {draw}");
        }
    }

    #[test]
    fn the_matrix_at_scale_one_is_unit() {
        let m = card_matrix(point(px(40.), px(24.)), 2., 1.);
        assert_eq!(m, TransformationMatrix::unit());
        let half = card_matrix(point(px(40.), px(24.)), 2., 0.5);
        assert_eq!(half.rotation_scale, [[0.5, 0.], [0., 0.5]]);
        assert_eq!(half.translation, [40., 24.]);
    }

    use gpui::{
        Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext,
        VisualTestContext, Window, canvas, div, px, size,
    };
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Instant;

    /// 0 card, 1 hand-off plain, 2 hand-off transformed.
    struct Shared {
        scale: Cell<f32>,
        cjk: Cell<bool>,
        mode: Cell<u8>,
        prepared: RefCell<Option<(SpikeText, SpikeText)>>,
    }

    struct SpikeView(Rc<Shared>);

    impl Render for SpikeView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let shared = self.0.clone();
            div().size_full().child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        let mut prepared = shared.prepared.borrow_mut();
                        if prepared.is_none() {
                            *prepared = Some(prepare(window));
                        }
                        let (latin, cjk) = prepared.as_ref().expect("prepared");
                        let origin = point(bounds.origin.x + px(24.), bounds.origin.y + px(24.));
                        match shared.mode.get() {
                            1 => {
                                let line = probe_line(window, "HandOff glyphs stay put 0123");
                                let _ = line.paint(
                                    origin,
                                    px(LINE_PX),
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            }
                            2 => {
                                let line = probe_line(window, "HandOff glyphs stay put 0123");
                                let m = card_matrix(origin, window.scale_factor(), 1.);
                                let _ = line.paint_transformed(origin, px(LINE_PX), m, window, cx);
                            }
                            _ => {
                                let shown = if shared.cjk.get() { cjk } else { latin };
                                paint_card(shown, origin, shared.scale.get(), bounds, window, cx);
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
        }
    }

    fn draw_timed(vcx: &mut VisualTestContext, view: &Entity<SpikeView>) -> std::time::Duration {
        view.update(vcx, |_, cx| cx.notify());
        let t = Instant::now();
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        vcx.run_until_parked();
        t.elapsed()
    }

    /// Gate rows 1 and 2 (native): frame p95 while sweeping the card scale, and atlas
    /// payload growth over the four steps (bounded from the texts; the test text
    /// system rasterizes nothing).
    #[gpui::test]
    fn spike_frame_p95_and_atlas_growth(cx: &mut TestAppContext) {
        cx.update(|_cx| {
            crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        });
        let shared = Rc::new(Shared {
            scale: Cell::new(0.35),
            cjk: Cell::new(false),
            mode: Cell::new(0),
            prepared: RefCell::new(None),
        });
        let view_shared = shared.clone();
        let (view, vcx) = cx.add_window_view(move |_, _| SpikeView(view_shared));
        vcx.simulate_resize(size(px(1200.), px(900.)));
        gpui::start_glyph_probe();
        let _ = draw_timed(vcx, &view);
        let mut times: Vec<f64> = Vec::new();
        for i in 0..40 {
            shared.scale.set(0.35 + 0.65 * i as f32 / 39.);
            gpui::start_glyph_probe();
            times.push(draw_timed(vcx, &view).as_secs_f64() * 1e3);
        }
        shared.cjk.set(true);
        for i in 0..40 {
            shared.scale.set(0.35 + 0.65 * i as f32 / 39.);
            gpui::start_glyph_probe();
            let _ = draw_timed(vcx, &view);
        }
        times.sort_by(|a, b| a.total_cmp(b));
        let p95 = times[(times.len() as f32 * 0.95) as usize];
        let median = times[times.len() / 2];
        // Atlas payload, computed from the texts themselves: the test text system
        // assigns fake glyph ids and rasterizes nothing, so probe tiles cannot count
        // real glyphs. Upper bound per distinct character: one tile per step per
        // subpixel variant (4) in up to 2 fallback fonts, each tile at most the em
        // square at that step's size. Space gets no tile in a real rasterizer.
        let distinct = |text: &str| {
            text.chars()
                .filter(|c| !c.is_whitespace())
                .collect::<std::collections::HashSet<_>>()
                .len()
        };
        let step_area: f32 = STEPS.iter().map(|s| (BODY_PX * s).powi(2)).sum();
        let body_area = BODY_PX * BODY_PX;
        let payload = |chars: usize, area: f32, bpp: f32| chars as f32 * area * 4. * 2. * bpp;
        let mib = |b: f32| f64::from(b) / 1048576.;
        let latin_chars = distinct(LATIN);
        let cjk_chars = distinct(CJK);
        let latin_growth_worst =
            payload(latin_chars, step_area, 4.) - payload(latin_chars, body_area, 4.);
        let cjk_growth_worst =
            payload(cjk_chars, step_area, 4.) - payload(cjk_chars, body_area, 4.);
        let latin_growth_mono =
            payload(latin_chars, step_area, 1.) - payload(latin_chars, body_area, 1.);
        let cjk_growth_mono = payload(cjk_chars, step_area, 1.) - payload(cjk_chars, body_area, 1.);
        println!(
            "SPIKE native headless: frame ms median {median:.2} p95 {p95:.2} (scene only, no rasterize/present); distinct chars latin {latin_chars}, cjk {cjk_chars}; growth over one step, worst subpixel latin {:.3} MiB mono {:.3} MiB, cjk {:.3} / {:.3} MiB (scale factor 1; x4 area at Retina 2x; incl. 2 fonts x 4 variants x em-square tiles)",
            mib(latin_growth_worst),
            mib(latin_growth_mono),
            mib(cjk_growth_worst),
            mib(cjk_growth_mono),
        );
        assert!(
            latin_growth_worst * 4. < 8. * 1048576.,
            "Latin growth over one step, Retina-scaled worst case, must stay under 8 MiB"
        );
        assert!(
            cjk_growth_worst * 4. < 16. * 1048576.,
            "CJK growth, Retina-scaled worst case, must stay under 16 MiB"
        );
    }

    /// Gate row 5: at scale 1 the transformed paint lands every glyph where plain
    /// paint puts it (probe origins within 0.5 px).
    #[gpui::test]
    fn spike_handoff_glyphs_match_plain_paint_at_scale_one(cx: &mut TestAppContext) {
        cx.update(|_cx| {
            crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        });
        let shared = Rc::new(Shared {
            scale: Cell::new(1.),
            cjk: Cell::new(false),
            mode: Cell::new(1),
            prepared: RefCell::new(None),
        });
        let view_shared = shared.clone();
        let (view, vcx) = cx.add_window_view(move |_, _| SpikeView(view_shared));
        vcx.simulate_resize(size(px(1200.), px(900.)));
        let _ = draw_timed(vcx, &view);
        gpui::start_glyph_probe();
        let _ = draw_timed(vcx, &view);
        let plain: std::collections::HashMap<usize, (Point<Pixels>, TransformationMatrix)> =
            gpui::take_glyph_probe()
                .into_iter()
                .map(|(_, _, _, _, index, origin, _, _, matrix)| (index, (origin, matrix)))
                .collect();
        shared.mode.set(2);
        gpui::start_glyph_probe();
        let _ = draw_timed(vcx, &view);
        let moved: std::collections::HashMap<usize, (Point<Pixels>, TransformationMatrix)> =
            gpui::take_glyph_probe()
                .into_iter()
                .map(|(_, _, _, _, index, origin, _, _, matrix)| (index, (origin, matrix)))
                .collect();
        assert!(!plain.is_empty(), "probe saw the plain line");
        assert_eq!(plain.len(), moved.len(), "same glyphs through the matrix");
        assert!(
            plain
                .values()
                .chain(moved.values())
                .all(|(_, m)| *m == TransformationMatrix::unit()),
            "at scale 1 both paints carry the unit matrix (0153 probe)"
        );
        let mut worst = 0f32;
        for (index, (origin, _)) in &plain {
            let (other, _) = moved[index];
            let d = (f32::from(origin.x - other.x))
                .abs()
                .max(f32::from(origin.y - other.y).abs());
            worst = worst.max(d);
        }
        println!(
            "SPIKE handoff: worst glyph offset {worst:.3} px over {} glyphs",
            plain.len()
        );
        assert!(worst <= 0.5, "hand-off glyphs within 0.5 px: {worst}");
    }
}
