//! What a picture becomes when it leaves the library inside a page (PDF, print, a shared link): the
//! crop is cut into the pixels, and location and camera data are taken out. A picture that was not
//! cropped is never re-encoded; its metadata is cut out of the file around the pixel data.
//!
//! It fails closed: bytes that cannot be cleaned do not go, and the page shows its placeholder.

use crate::editor::image::{orientation_of, valid_crop};
use image::{ImageDecoder as _, ImageFormat, metadata::Orientation};
use std::io::Cursor;

/// JPEG quality of a cropped photo. Only a cropped picture is encoded again.
const CROPPED_JPEG_QUALITY: u8 = 92;

/// A picture as it may go into a page: its media type and bytes. `crop` is the block's
/// `[left, top, right, bottom]` in fractions of the picture as shown. `None`: it does not go.
pub(crate) fn for_page(bytes: &[u8], crop: Option<[f32; 4]>) -> Option<(&'static str, Vec<u8>)> {
    let crop = valid_crop(crop);
    let Ok(format) = image::guess_format(bytes) else {
        // An SVG cannot be cut here (the editor does not draw one, so it has no crop of its own).
        return (crop.is_none() && svg_is_plain(bytes)).then(|| ("image/svg+xml", bytes.to_vec()));
    };
    if crop.is_none() {
        let cleaned = match format {
            ImageFormat::Jpeg => jpeg(bytes).map(|b| ("image/jpeg", b)),
            ImageFormat::Png => png(bytes).map(|b| ("image/png", b)),
            ImageFormat::WebP => webp(bytes).map(|b| ("image/webp", b)),
            ImageFormat::Gif => gif(bytes).map(|b| ("image/gif", b)),
            ImageFormat::Bmp => Some(("image/bmp", bytes.to_vec())),
            _ => None,
        };
        if cleaned.is_some() {
            return cleaned;
        }
    }
    // Cropped, a format no browser draws (TIFF), or a file the walk above could not follow.
    reencoded(bytes, format, crop)
}

/// The picture decoded, turned as its EXIF says (as the editor shows it), cut and encoded from the
/// pixels alone, so nothing else of the file comes along. An animation keeps its first frame, which
/// is what the editor shows of a cropped one.
fn reencoded(
    bytes: &[u8],
    format: ImageFormat,
    crop: Option<[f32; 4]>,
) -> Option<(&'static str, Vec<u8>)> {
    let mut decoder = image::ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .ok()?;
    // The same ceiling as `ImageReader::decode`: a small file can declare a huge picture.
    if decoder.total_bytes() > 512 * 1024 * 1024 {
        return None;
    }
    let icc = decoder.icc_profile().ok().flatten();
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(orientation_of(bytes));
    if let Some([left, top, right, bottom]) = crop {
        let (w, h) = (picture.width(), picture.height());
        // Cut inwards, so no pixel outside the box survives by rounding.
        let at = |fraction: f32, size: u32| (f64::from(fraction) * f64::from(size)).round() as u32;
        let x = at(left, w).min(w.saturating_sub(1));
        let y = at(top, h).min(h.saturating_sub(1));
        picture = picture.crop_imm(
            x,
            y,
            at(right, w).saturating_sub(x).max(1),
            at(bottom, h).saturating_sub(y).max(1),
        );
    }
    // A colour profile only fits pixels of its own kind: a CMYK file decodes to RGB.
    let gray = !picture.color().has_color();
    let space = if gray { b"GRAY" } else { b"RGB " };
    let icc = icc.filter(|p| p.get(16..20).is_some_and(|s| s == space));
    let mut out = Vec::new();
    if format == ImageFormat::Jpeg {
        let mut encoder =
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, CROPPED_JPEG_QUALITY);
        if let Some(icc) = icc {
            // Only an unsupported encoder refuses, and this one takes profiles.
            let _ = image::ImageEncoder::set_icc_profile(&mut encoder, icc);
        }
        picture.write_with_encoder(encoder).ok()?;
        Some(("image/jpeg", out))
    } else {
        let mut encoder = image::codecs::png::PngEncoder::new(&mut out);
        if let Some(icc) = icc {
            let _ = image::ImageEncoder::set_icc_profile(&mut encoder, icc);
        }
        picture.write_with_encoder(encoder).ok()?;
        Some(("image/png", out))
    }
}

/// A JPEG without its metadata segments and without anything after its end marker (depth maps,
/// previews and motion-photo videos are appended there). Kept: the pixel data, the JFIF header
/// (without its thumbnail), the colour profile, Adobe's colour transform and, for a turned photo,
/// an EXIF block that says the turn and nothing else.
fn jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(bytes.get(..2).filter(|soi| *soi == [0xFF, 0xD8])?);
    let turn = orientation_of(bytes);
    let mut turn = (turn != Orientation::NoTransforms).then(|| exif_of_turn(turn));
    let mut i = 2;
    loop {
        // Any number of 0xFF fill bytes may come before a marker.
        if *bytes.get(i)? != 0xFF {
            return None;
        }
        while *bytes.get(i)? == 0xFF {
            i += 1;
        }
        let marker = *bytes.get(i)?;
        i += 1;
        // The turn goes right after the JFIF header, or first.
        if marker != 0xE0
            && let Some(exif) = turn.take()
        {
            out.extend_from_slice(&exif);
        }
        match marker {
            0xD9 => {
                out.extend_from_slice(&[0xFF, 0xD9]);
                return Some(out);
            }
            0x01 | 0xD0..=0xD7 => out.extend_from_slice(&[0xFF, marker]),
            0x00 | 0xD8 => return None,
            _ => {
                let len = usize::from(u16::from_be_bytes([*bytes.get(i)?, *bytes.get(i + 1)?]));
                let body = bytes.get(i + 2..i + len)?;
                i += len;
                match marker {
                    0xE0 if body.starts_with(b"JFIF\0") => {
                        // Version and density; then no thumbnail.
                        let head = body.get(..12)?;
                        out.extend_from_slice(&[0xFF, 0xE0, 0, 16]);
                        out.extend_from_slice(head);
                        out.extend_from_slice(&[0, 0]);
                        continue;
                    }
                    0xE2 if body.starts_with(b"ICC_PROFILE\0") => {}
                    0xEE if body.starts_with(b"Adobe") => {}
                    0xE0..=0xEF | 0xFE => continue,
                    _ => {}
                }
                out.extend_from_slice(&[0xFF, marker]);
                out.extend_from_slice(bytes.get(i - len..i)?);
                if marker == 0xDA {
                    // The scan's data runs to the next marker: 0xFF then neither 0 (a stuffed
                    // byte), a restart marker nor another fill byte.
                    let end = bytes
                        .get(i..)?
                        .windows(2)
                        .position(|w| w[0] == 0xFF && !matches!(w[1], 0x00 | 0xD0..=0xD7 | 0xFF))?;
                    out.extend_from_slice(bytes.get(i..i + end)?);
                    i += end;
                }
            }
        }
    }
}

/// An APP1 EXIF segment holding only the orientation tag.
fn exif_of_turn(turn: Orientation) -> Vec<u8> {
    let mut out = vec![0xFF, 0xE1, 0, 34];
    out.extend_from_slice(b"Exif\0\0");
    // A big-endian TIFF header, one entry (tag 0x0112, a SHORT), no next directory.
    out.extend_from_slice(b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0");
    out.push(turn.to_exif());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    out
}

/// A PNG with only the chunks that draw it: text, time, EXIF and private chunks go, as does
/// anything after its end chunk.
fn png(bytes: &[u8]) -> Option<Vec<u8>> {
    const DRAWN: [&[u8; 4]; 20] = [
        b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"cHRM", b"gAMA", b"iCCP", b"sBIT", b"sRGB",
        b"cICP", b"mDCV", b"cLLI", b"bKGD", b"hIST", b"pHYs", b"sPLT", b"acTL", b"fcTL", b"fdAT",
    ];
    let mut out = bytes.get(..8)?.to_vec();
    let mut i = 8;
    loop {
        let head = bytes.get(i..i + 8)?;
        let len = u32::from_be_bytes(head.get(..4)?.try_into().ok()?) as usize;
        let chunk = bytes.get(i..i.checked_add(len)?.checked_add(12)?)?;
        let kind = head.get(4..)?;
        if DRAWN.iter().any(|d| d.as_slice() == kind) {
            out.extend_from_slice(chunk);
        } else if kind.first()?.is_ascii_uppercase() {
            // A critical chunk this walk does not know.
            return None;
        }
        i += chunk.len();
        if kind == b"IEND" {
            return Some(out);
        }
    }
}

/// A WebP without its EXIF, XMP and unknown chunks.
fn webp(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let size = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    let body = bytes.get(12..size.checked_add(8)?)?;
    let mut out = bytes.get(..12)?.to_vec();
    let mut i = 0;
    while i < body.len() {
        let head = body.get(i..i + 8)?;
        let len = u32::from_le_bytes(head.get(4..)?.try_into().ok()?) as usize;
        let padded = len.checked_add(len & 1)?.checked_add(8)?;
        let chunk = body.get(i..i.checked_add(padded)?)?;
        match head.get(..4)? {
            b"VP8 " | b"VP8L" | b"ALPH" | b"ANIM" | b"ANMF" | b"ICCP" => {
                out.extend_from_slice(chunk);
            }
            b"VP8X" => {
                let start = out.len();
                out.extend_from_slice(chunk);
                // The flags that announce EXIF (0x08) and XMP (0x04).
                *out.get_mut(start + 8)? &= !0x0C;
            }
            _ => {}
        }
        i += padded;
    }
    let size = u32::try_from(out.len() - 8).ok()?;
    out.get_mut(4..8)?.copy_from_slice(&size.to_le_bytes());
    Some(out)
}

/// A GIF without comments, XMP and other application blocks (the loop count stays), and without
/// anything after its trailer.
fn gif(bytes: &[u8]) -> Option<Vec<u8>> {
    /// The end of a run of length-prefixed sub-blocks starting at `i`.
    fn past_blocks(bytes: &[u8], mut i: usize) -> Option<usize> {
        loop {
            let len = usize::from(*bytes.get(i)?);
            i += 1 + len;
            if len == 0 {
                return Some(i);
            }
        }
    }
    /// The bytes of the colour table that a packed flags byte announces.
    fn table(flags: u8) -> usize {
        if flags & 0x80 == 0 {
            0
        } else {
            3 << ((flags & 7) + 1)
        }
    }
    let start = 13 + table(*bytes.get(10)?);
    let mut out = bytes.get(..start)?.to_vec();
    let mut i = start;
    loop {
        match *bytes.get(i)? {
            0x3B => {
                out.push(0x3B);
                return Some(out);
            }
            0x2C => {
                let flags = *bytes.get(i + 9)?;
                // Descriptor, local colour table, LZW code size, data.
                let end = past_blocks(bytes, i + 10 + table(flags) + 1)?;
                out.extend_from_slice(bytes.get(i..end)?);
                i = end;
            }
            0x21 => {
                let label = *bytes.get(i + 1)?;
                let end = past_blocks(bytes, i + 2)?;
                let block = bytes.get(i..end)?;
                let loops = label == 0xFF
                    && block
                        .get(3..14)
                        .is_some_and(|id| id == b"NETSCAPE2.0" || id == b"ANIMEXTS1.0");
                // 0xF9: each frame's delay and transparency.
                if label == 0xF9 || loops {
                    out.extend_from_slice(block);
                }
                i = end;
            }
            _ => return None,
        }
    }
}

/// An SVG that holds no place for camera data or this device's file paths: no metadata, comment,
/// embedded picture, drawing program's file name or `file:` address. One that does is left out,
/// which also costs little: the editor does not draw SVG files.
fn svg_is_plain(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let text = text.to_ascii_lowercase();
    (text.starts_with("<svg") || text.starts_with("<?xml"))
        && text.contains("<svg")
        && ![
            "<!--",
            "<!doctype",
            "metadata",
            "rdf:",
            "<image",
            ":image",
            "base64",
            "sodipodi:docname",
            "sodipodi:absref",
            "export-filename",
            "file:",
        ]
        .iter()
        .any(|hidden| text.contains(hidden))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// 32×16, the left half red and the right half blue.
    fn picture(format: ImageFormat) -> Vec<u8> {
        let im = image::RgbImage::from_fn(32, 16, |x, _| {
            image::Rgb(if x < 16 { [255, 0, 0] } else { [0, 0, 255] })
        });
        let im = image::DynamicImage::ImageRgb8(im);
        let mut out = Cursor::new(Vec::new());
        match format {
            // The GIF and BMP encoders take these pixels as they are.
            ImageFormat::Gif => image::DynamicImage::ImageRgba8(im.to_rgba8())
                .write_to(&mut out, format)
                .unwrap(),
            _ => im.write_to(&mut out, format).unwrap(),
        }
        out.into_inner()
    }

    fn with_at(bytes: &[u8], at: usize, extra: &[u8]) -> Vec<u8> {
        [&bytes[..at], extra, &bytes[at..]].concat()
    }

    fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![0xFF, marker];
        out.extend_from_slice(&(body.len() as u16 + 2).to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    fn holds(bytes: &[u8], word: &[u8]) -> bool {
        bytes.windows(word.len()).any(|w| w == word)
    }

    #[test]
    fn a_picture_with_nothing_to_hide_keeps_its_bytes() {
        for (mime, format) in [
            ("image/png", ImageFormat::Png),
            ("image/jpeg", ImageFormat::Jpeg),
            ("image/gif", ImageFormat::Gif),
            ("image/webp", ImageFormat::WebP),
            ("image/bmp", ImageFormat::Bmp),
        ] {
            let bytes = picture(format);
            assert_eq!(
                for_page(&bytes, None),
                Some((mime, bytes.clone())),
                "{mime}"
            );
            // A crop of the whole picture is no crop.
            assert_eq!(
                for_page(&bytes, Some([0., 0., 1., 1.])),
                Some((mime, bytes)),
                "{mime}"
            );
        }
    }

    #[test]
    fn a_jpeg_loses_every_segment_that_can_name_a_place_or_a_camera() {
        let clean = picture(ImageFormat::Jpeg);
        let extra = [
            segment(0xE1, b"Exif\0\0MM\0*\0\0\0\x08\0\0DECOY"),
            segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0DECOY"),
            segment(0xE2, b"MPF\0DECOY"),
            segment(0xED, b"Photoshop 3.0\0DECOY"),
            segment(0xE0, b"JFXX\0DECOY"),
            segment(0xFE, b"DECOY"),
        ]
        .concat();
        // After the start marker, and more after the end marker (a motion photo's video).
        let mut tagged = with_at(&clean, 2, &extra);
        tagged.extend_from_slice(b"ftypDECOY");
        assert_eq!(for_page(&tagged, None), Some(("image/jpeg", clean)));
    }

    #[test]
    fn a_jfif_thumbnail_goes() {
        // It can be an older, uncut version of the picture.
        let clean = picture(ImageFormat::Jpeg);
        assert_eq!(&clean[2..4], [0xFF, 0xE0]);
        let end = 4 + usize::from(u16::from_be_bytes([clean[4], clean[5]]));
        let mut jfif = clean[6..end].to_vec();
        jfif[12..14].copy_from_slice(&[1, 1]);
        jfif.extend_from_slice(b"THM");
        let tagged = [&clean[..2], &segment(0xE0, &jfif), &clean[end..]].concat();
        let (_, out) = for_page(&tagged, None).unwrap();
        assert!(!holds(&out, b"THM"));
        assert_eq!(out, clean);
    }

    /// A portrait shot as a phone stores it: landscape, with a tag that says turn it clockwise.
    fn turned() -> Vec<u8> {
        let exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0DECOY";
        with_at(&picture(ImageFormat::Jpeg), 2, &segment(0xE1, exif))
    }

    #[test]
    fn a_turned_photo_stays_turned_without_the_rest_of_its_exif() {
        let (mime, out) = for_page(&turned(), None).unwrap();
        assert_eq!(mime, "image/jpeg");
        assert!(!holds(&out, b"DECOY"));
        assert_eq!(orientation_of(&out), Orientation::Rotate90);
        // Cleaning it again changes nothing.
        assert_eq!(for_page(&out, None), Some((mime, out.clone())));
    }

    #[test]
    fn a_crop_is_cut_from_the_picture_as_shown() {
        // Turned clockwise, the red left half is on top.
        let (_, out) = for_page(&turned(), Some([0., 0., 1., 0.5])).unwrap();
        assert!(!holds(&out, b"Exif"));
        let shown = image::load_from_memory(&out).unwrap().into_rgb8();
        assert_eq!(shown.dimensions(), (16, 16));
        assert!(shown.pixels().all(|p| p[0] > 200 && p[2] < 60));
    }

    #[test]
    fn a_cropped_picture_of_any_kind_is_encoded_from_the_cut_pixels() {
        for format in [
            ImageFormat::Png,
            ImageFormat::Gif,
            ImageFormat::WebP,
            ImageFormat::Bmp,
            ImageFormat::Tiff,
        ] {
            let (mime, out) = for_page(&picture(format), Some([0.5, 0., 1., 1.])).unwrap();
            assert_eq!(mime, "image/png", "{format:?}");
            let shown = image::load_from_memory(&out).unwrap().into_rgb8();
            assert_eq!(shown.dimensions(), (16, 16), "{format:?}");
            assert!(shown.pixels().all(|p| p.0 == [0, 0, 255]), "{format:?}");
        }
    }

    #[test]
    fn a_png_loses_its_text_and_exif_chunks() {
        let clean = picture(ImageFormat::Png);
        let chunk = |kind: &[u8; 4]| {
            let mut out = 5u32.to_be_bytes().to_vec();
            out.extend_from_slice(kind);
            out.extend_from_slice(b"DECOY\0\0\0\0");
            out
        };
        let extra = [
            chunk(b"tEXt"),
            chunk(b"iTXt"),
            chunk(b"eXIf"),
            chunk(b"tIME"),
        ]
        .concat();
        // After the signature and the 25 bytes of IHDR; more after IEND.
        let mut tagged = with_at(&clean, 33, &extra);
        tagged.extend_from_slice(b"DECOY");
        assert_eq!(for_page(&tagged, None), Some(("image/png", clean)));
    }

    #[test]
    fn a_webp_loses_its_exif_and_xmp() {
        let simple = picture(ImageFormat::WebP);
        let chunk = |kind: &[u8; 4], body: &[u8]| {
            let mut out = kind.to_vec();
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(body);
            out.resize(out.len() + body.len() % 2, 0);
            out
        };
        // The extended form: flags (EXIF and XMP), then the canvas size less one.
        let extended = |flags: u8, tail: &[u8]| {
            let header = chunk(b"VP8X", &[flags, 0, 0, 0, 31, 0, 0, 15, 0, 0]);
            let body = [b"WEBP".as_slice(), &header, &simple[12..], tail].concat();
            chunk(b"RIFF", &body)
        };
        let tail = [chunk(b"EXIF", b"DECOY"), chunk(b"XMP ", b"DECOY")].concat();
        let (_, out) = for_page(&extended(0x0C, &tail), None).unwrap();
        assert_eq!(out, extended(0, &[]));
        assert!(image::load_from_memory(&out).is_ok());
    }

    #[test]
    fn a_gif_loses_its_comments() {
        let clean = picture(ImageFormat::Gif);
        let table = if clean[10] & 0x80 == 0 {
            0
        } else {
            3 << ((clean[10] & 7) + 1)
        };
        let mut tagged = with_at(&clean, 13 + table, b"\x21\xFE\x05DECOY\x00");
        tagged.extend_from_slice(b"DECOY");
        assert_eq!(for_page(&tagged, None), Some(("image/gif", clean)));
    }

    #[test]
    fn what_cannot_be_cleaned_does_not_go() {
        let jpeg = picture(ImageFormat::Jpeg);
        for bytes in [
            b"hello".as_slice(),
            &[],
            &jpeg[..20],
            b"\x89PNG\r\n\x1a\nDECOY",
        ] {
            assert_eq!(for_page(bytes, None), None, "{bytes:?}");
        }
        let plain = b"<svg xmlns='http://www.w3.org/2000/svg'><rect width='1' height='1'/></svg>";
        assert_eq!(
            for_page(plain, None),
            Some(("image/svg+xml", plain.to_vec()))
        );
        assert_eq!(for_page(plain, Some([0., 0., 0.5, 1.])), None);
        let tagged = b"<svg><metadata>51.5007,-0.1246</metadata></svg>";
        assert_eq!(for_page(tagged, None), None);
    }

    #[test]
    fn a_drawing_that_names_files_on_this_device_does_not_go() {
        for named in [
            "sodipodi:docname='plan.svg'",
            "sodipodi:absref='/Users/DECOY/a.png'",
            "inkscape:export-filename='/Users/DECOY/a.png'",
            "data-from='file:///Users/DECOY/a.png'",
        ] {
            let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' {named}></svg>");
            assert_eq!(for_page(svg.as_bytes(), None), None, "{svg}");
        }
    }

    proptest! {
        /// Damaged and made-up files neither panic nor yield something that is cleaned twice
        /// differently.
        #[test]
        fn any_bytes_are_handled(
            kind in 0usize..4,
            cut in 0usize..400,
            noise in proptest::collection::vec(any::<u8>(), 0..64),
            at in 0usize..400,
        ) {
            let format = [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::Gif, ImageFormat::WebP][kind];
            let mut bytes = picture(format);
            bytes.truncate(cut.max(12).min(bytes.len()));
            let at = at.min(bytes.len());
            let damaged = with_at(&bytes, at, &noise);
            if let Some((_, out)) = for_page(&damaged, None)
                && let Some((_, again)) = for_page(&out, None)
            {
                prop_assert_eq!(&again, &out);
            }
        }
    }
}
