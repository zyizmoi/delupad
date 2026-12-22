//! The Android text system: [`gpui_renderer_wgpu::CosmicTextSystem`] with the system's CJK and
//! colour-emoji fallback faces loaded on demand.
//!
//! The platform loads the small system faces at startup (`fonts.rs`). The CJK collections are 26
//! to 33 MB each and the colour emoji face is over 20 MB, so they are registered the first time a
//! line contains a character that needs them (Han, kana, Hangul, CJK punctuation; pictographs
//! and emoji-presentable symbols), before that line is shaped. A Latin-only library never reads
//! them; a note in Chinese, Japanese or Korean pays once, as does the first emoji. This is the
//! Android counterpart of the Apple backend's lazy CoreText fallback (patch 0080) and keeps
//! `SYSTEM_FONT_ALLOWLIST` from making every launch pay for a script nobody is reading.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, GlyphOutlineCmd, Hsla,
    LineLayout, MissingGlyphSink, Pixels, PlatformTextSystem, RenderGlyphParams, Size,
    TextRenderingMode,
};

use super::fonts;

pub(crate) struct AndroidTextSystem {
    inner: gpui_renderer_wgpu::CosmicTextSystem,
    /// Set before the CJK faces are read, so concurrent line layouts do not read them twice.
    cjk_checked: AtomicBool,
    /// Set before the colour emoji face is read (patch 0148), for the same reason.
    emoji_checked: AtomicBool,
    /// And the flag face's.
    flags_checked: AtomicBool,
}

impl AndroidTextSystem {
    /// Allocate the cosmic-text system with the startup faces; cheap enough for `AndroidPlatform::new`.
    pub(crate) fn new() -> Self {
        let inner = gpui_renderer_wgpu::CosmicTextSystem::new_without_system_fonts("Roboto");
        fonts::load_system_fonts(&inner);
        inner.set_color_glyph_painter(super::emoji::painter());
        Self {
            inner,
            cjk_checked: AtomicBool::new(false),
            emoji_checked: AtomicBool::new(false),
            flags_checked: AtomicBool::new(false),
        }
    }

    /// Load the system CJK faces once, when a line first needs them.
    fn load_cjk_if_needed(&self, text: &str) {
        if self.cjk_checked.load(Ordering::Relaxed) || !fonts::is_cjk_text(text) {
            return;
        }
        if self.cjk_checked.swap(true, Ordering::Relaxed) {
            return;
        }
        let loaded = fonts::load_cjk_fonts(&self.inner);
        if loaded == 0 {
            // Nothing to add: keep the check set, so a library without CJK faces does not scan
            // the font directories on every line.
            log::info!("CJK text has no Android system fallback face");
        }
    }

    /// Load the colour emoji face once, when a line first needs it (patch 0148), and the flag
    /// face once, when a line first has a flag.
    fn load_emoji_if_needed(&self, text: &str) {
        if !self.emoji_checked.load(Ordering::Relaxed)
            && fonts::is_emoji_text(text)
            && !self.emoji_checked.swap(true, Ordering::Relaxed)
        {
            fonts::load_emoji_fonts(&self.inner);
        }
        if !self.flags_checked.load(Ordering::Relaxed)
            && fonts::is_flag_text(text)
            && !self.flags_checked.swap(true, Ordering::Relaxed)
        {
            fonts::load_flag_fonts(&self.inner);
        }
    }
}

impl PlatformTextSystem for AndroidTextSystem {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> anyhow::Result<()> {
        self.inner.add_fonts(fonts)
    }

    fn set_missing_glyph_sink(&self, sink: Option<Arc<dyn MissingGlyphSink>>) {
        self.inner.set_missing_glyph_sink(sink)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.inner.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> anyhow::Result<FontId> {
        self.inner.font_id(descriptor)
    }

    fn prewarm_fonts(&self, font_ids: &[FontId]) {
        self.inner.prewarm_fonts(font_ids)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.inner.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> anyhow::Result<Bounds<f32>> {
        self.inner.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> anyhow::Result<Size<f32>> {
        self.inner.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.inner.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> anyhow::Result<Bounds<DevicePixels>> {
        self.inner.glyph_raster_bounds(params)
    }

    fn glyph_outline(&self, font_id: FontId, glyph_id: GlyphId) -> Option<Vec<GlyphOutlineCmd>> {
        self.inner.glyph_outline(font_id, glyph_id)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.inner.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.load_cjk_if_needed(text);
        self.load_emoji_if_needed(text);
        self.inner.layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.inner.recommended_rendering_mode(font_id, font_size)
    }

    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.inner.glyph_dilation_for_color(color)
    }
}
