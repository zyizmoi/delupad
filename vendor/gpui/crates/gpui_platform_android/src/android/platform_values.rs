//! Plain values the Android platform asks the system for, as functions with no Android or GPUI
//! types, so plain `rustc --test` builds their tests on the host (scripts/test-android-picker.sh).

/// The MIME type the save screen (`ACTION_CREATE_DOCUMENT`) is asked for, from the file name's
/// extension. A type the provider does not know for the extension would add its own extension to
/// the name, so the ones the app writes are named here and anything else is
/// `application/octet-stream`, which providers keep as typed.
pub(crate) fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
    match ext.as_str() {
        "md" | "markdown" => "text/markdown",
        "txt" => "text/plain",
        "html" | "htm" => "text/html",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        "xml" => "application/xml",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

/// Whether `extensions` (the file types a prompt lets the person pick) are all pictures: the
/// picker is then asked for `image/*` (delu 0183).
pub(crate) fn only_pictures<S: AsRef<str>>(extensions: Option<&[S]>) -> bool {
    extensions.is_some_and(|all| {
        !all.is_empty()
            && all
                .iter()
                .all(|e| mime_for(&format!("x.{}", e.as_ref())).starts_with("image/"))
    })
}

/// Smallest and largest font scale honoured. Settings offers 0.85 to 2.0 ("Font size" up to
/// 200 %); a value outside it (set from a shell) is held to this range so the layouts stay usable.
pub(crate) const FONT_SCALE_RANGE: (f32, f32) = (0.5, 2.0);

/// `Configuration.fontScale` held to [`FONT_SCALE_RANGE`]; 1.0 for a value that is not a number.
pub(crate) fn clamp_font_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(FONT_SCALE_RANGE.0, FONT_SCALE_RANGE.1)
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_save_screen_is_asked_for_the_type_of_the_name() {
        assert_eq!(mime_for("Spring plan.md"), "text/markdown");
        assert_eq!(mime_for("a.b.ZIP"), "application/zip");
        assert_eq!(mime_for("photo.JPEG"), "image/jpeg");
        assert_eq!(mime_for("notes.txt"), "text/plain");
        assert_eq!(mime_for("README"), "application/octet-stream");
        assert_eq!(mime_for("clip.heic"), "application/octet-stream");
    }

    #[test]
    fn a_list_of_pictures_asks_the_picker_for_pictures_and_nothing_else_does() {
        assert!(only_pictures(Some(&["png", "jpg", "jpeg", "gif", "webp", "bmp"])));
        assert!(!only_pictures(Some(&["md", "markdown"])));
        assert!(!only_pictures(Some(&["png", "md"])));
        assert!(!only_pictures(Some(&[] as &[&str])));
        assert!(!only_pictures::<&str>(None));
    }

    #[test]
    fn the_font_scale_stays_in_the_range_settings_offers() {
        assert_eq!(clamp_font_scale(1.0), 1.0);
        assert_eq!(clamp_font_scale(0.85), 0.85);
        assert_eq!(clamp_font_scale(2.0), 2.0);
        assert_eq!(clamp_font_scale(3.5), 2.0);
        assert_eq!(clamp_font_scale(0.1), 0.5);
        assert_eq!(clamp_font_scale(f32::NAN), 1.0);
        assert_eq!(clamp_font_scale(f32::INFINITY), 1.0);
    }
}
