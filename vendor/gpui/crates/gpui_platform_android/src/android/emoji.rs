//! Emoji, drawn by Android (delu 0190).
//!
//! Since Android 13 the system emoji face is COLR version 1, which swash draws as nothing, and
//! the flags' own face is sbix bitmaps, which swash puts on the baseline without the glyph box,
//! half a letter too high. cosmic-text still shapes both (skin tones, joined families, keycaps,
//! flags), so only the drawing is handed over: `ImeActivity.drawEmoji` paints the shaped glyph id from the same file with
//! `Canvas.drawGlyphs`. The bitmap goes to the glyph atlas like any other; nothing is kept here.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use gpui::GlyphId;
use gpui_renderer_wgpu::{ColorGlyphImage, ColorGlyphPainter};
use jni::{
    jni_sig, jni_str,
    objects::{JIntArray, JValue},
};

use super::{app::android_app, fonts, jni_glue::with_activity};

/// The painter the text system hands to cosmic-text.
pub(super) fn painter() -> ColorGlyphPainter {
    Arc::new(|face, glyph, size| {
        draw(face, glyph, size).unwrap_or_else(|error| {
            log::warn!("android emoji: cannot draw glyph {}: {error:#}", glyph.0);
            None
        })
    })
}

fn draw(face: &str, glyph: GlyphId, size: f32) -> Result<Option<ColorGlyphImage>> {
    let (Some(path), Some(app)) = (fonts::emoji_font_path(face), android_app()) else {
        return Ok(None);
    };
    let path = path.to_str().context("font path is not text")?;
    let glyph = i32::try_from(glyph.0).context("glyph id")?;
    let drawn = with_activity(&app, |env, activity| {
        let path = env.new_string(path).context("alloc font path")?;
        let result = env
            .call_method(
                activity,
                jni_str!("drawEmoji"),
                jni_sig!((path: "java.lang.String", glyph: jint, size: jfloat) -> [jint]),
                &[
                    JValue::Object(&path),
                    JValue::Int(glyph),
                    JValue::Float(size),
                ],
            )
            .and_then(|value| value.l());
        let array = match result {
            Ok(array) => array,
            Err(error) => {
                // A Java exception left pending would abort the next JNI call.
                env.exception_clear();
                return Err(anyhow::anyhow!("Activity.drawEmoji: {error}"));
            }
        };
        let array = env
            .cast_local::<JIntArray>(array)
            .context("drawEmoji returned no int[]")?;
        let mut values = vec![0i32; array.len(env).context("int[].length")?];
        array
            .get_region(env, 0, &mut values)
            .context("int[] copy out")?;
        Ok(values)
    })?;
    Ok(decode(&drawn))
}

/// `{left, top, width, height, ARGB pixels}`, as `EmojiPainter.draw` returns it.
fn decode(drawn: &[i32]) -> Option<ColorGlyphImage> {
    let [left, top, width, height, pixels @ ..] = drawn else {
        return None;
    };
    let (width, height) = (u32::try_from(*width).ok()?, u32::try_from(*height).ok()?);
    if pixels.is_empty() || pixels.len() != width as usize * height as usize {
        return None;
    }
    let rgba = pixels
        .iter()
        .flat_map(|argb| {
            let [a, r, g, b] = argb.to_be_bytes();
            [r, g, b, a]
        })
        .collect();
    Some(ColorGlyphImage {
        left: *left,
        top: *top,
        width,
        height,
        rgba,
    })
}
