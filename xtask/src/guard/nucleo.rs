//! `guard no-nucleo`: no asset shipped with the app names or derives from the retired
//! commercial icon set whose licence Delupad does not hold.
//!
//! Delupad's interface icons are Lucide (ISC, pinned 0.544.0 at 0.83 geometry scale —
//! see docs/architecture/ICONS.md) and project artwork (MIT). This gate scans tracked
//! files under `apps/delu-pad/assets/` and fails when a file:
//! - is *named* for the retired set, or a text asset mentions it;
//! - carries an `0 0 18 18` / `0 0 16 16` viewBox (the retired set's grids) outside the
//!   allowlist below (illustrations and size-fitted editor drawings), or
//! - matches the SHA-256 geometry hash of a retired-set file (see
//!   `nucleo-hashes.txt`, generated from the pre-swap HEAD files with the same
//!   normalization as `normalize_geometry` — hashes are not artwork).
//!
//! The design mockup that proposed the swap lives outside `assets/` and is not scanned;
//! its committed version is after-only (no retired geometry).

use crate::util::{self, Report};
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

/// Size-fitted editor drawings that legitimately keep a 16 px grid (drawn for one
/// in-place size, not interface glyphs). Illustrations under `assets/illus/` are
/// likewise exempt from the viewBox rule (not interface icons).
const VIEWBOX_ALLOWLIST: &[&str] = &[
    "apps/delu-pad/assets/editor-icons/reminder.svg",
    "apps/delu-pad/assets/editor-icons/reminder-filled.svg",
    "apps/delu-pad/assets/editor-icons/triangle-down.svg",
    "apps/delu-pad/assets/editor-icons/triangle-right.svg",
];

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard no-nucleo");
    let hashes: HashSet<&str> = include_str!("nucleo-hashes.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    let root = util::root();
    for f in util::git_files(true, &[])? {
        if !f.starts_with("apps/delu-pad/assets/") || !root.join(&f).exists() {
            continue;
        }
        let lower = f.to_ascii_lowercase();
        if lower.contains("nucleo") {
            report.bad(format!(
                "{f} names the retired icon set: rename or remove it"
            ));
            continue;
        }
        let is_text = lower.ends_with(".svg")
            || lower.ends_with(".md")
            || lower.ends_with(".txt")
            || lower.contains("license");
        if is_text && let Ok(bytes) = std::fs::read(root.join(&f)) {
            if contains_ascii_ci(&bytes, b"nucleo") {
                report.bad(format!(
                    "{f} mentions the retired icon set: assets must be Lucide (ISC) or project artwork (MIT)"
                ));
            } else if lower.ends_with(".svg") {
                let text = String::from_utf8_lossy(&bytes);
                if is_retired_viewbox(&text) && !viewbox_allowlisted(&f) {
                    report.bad(format!(
                        "{f} uses the retired set's 18/16 viewBox grid: redraw to the pinned Lucide 24 grid (see docs/architecture/ICONS.md)"
                    ));
                }
                if hashes.contains(geometry_hash(&text).as_str()) {
                    report.bad(format!(
                        "{f} geometry matches a retired-set file (see nucleo-hashes.txt): replace it with the pinned Lucide twin or a project drawing"
                    ));
                }
            }
        }
    }
    report.finish("no shipped asset names or derives from the retired icon set (Lucide pinned + project artwork only)")
}

fn viewbox_allowlisted(path: &str) -> bool {
    path.starts_with("apps/delu-pad/assets/illus/") || VIEWBOX_ALLOWLIST.contains(&path)
}

/// True when the SVG's viewBox is exactly `0 0 18 18` or `0 0 16 16` (number tokens).
fn is_retired_viewbox(text: &str) -> bool {
    let Some(vb) = find_attr(text, "viewbox").or_else(|| find_attr(text, "view-box")) else {
        return false;
    };
    let toks: Vec<&str> = vb.split_whitespace().collect();
    toks == ["0", "0", "18", "18"] || toks == ["0", "0", "16", "16"]
}

fn find_attr(text: &str, name: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let at = lower.find(name)?;
    let rest = &text[at + name.len()..];
    let rest = rest.strip_prefix('"').or_else(|| {
        let r = rest.trim_start();
        r.strip_prefix('=')
            .map(str::trim_start)
            .and_then(|r| r.strip_prefix('"'))
    })?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// SHA-256 of the normalized geometry string (see `normalize_geometry`).
fn geometry_hash(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(normalize_geometry(text).as_bytes());
    format!("{:x}", h.finalize())
}

/// Normalized geometry: viewBox tokens, then one record per shape element in document
/// order (`tag|attr=tokens|...`, geometry attributes only, `transform` kept when
/// present), numbers normalized textually. Presentation attributes, comments and
/// formatting are ignored, so a copy with its comment stripped still matches. This
/// must produce byte-identical output to the generator of `nucleo-hashes.txt`.
fn normalize_geometry(text: &str) -> String {
    let stripped = strip_comments(text);
    let vb = find_attr(&stripped, "viewbox")
        .or_else(|| find_attr(&stripped, "view-box"))
        .map(|v| tokens(&v))
        .unwrap_or_default();
    let mut out = vb;
    for (tag, attrs) in elements(&stripped) {
        let keys: &[&str] = match tag.as_str() {
            "path" => &["d"],
            "circle" => &["cx", "cy", "r"],
            "line" => &["x1", "y1", "x2", "y2"],
            "polyline" | "polygon" => &["points"],
            "rect" => &["x", "y", "width", "height", "rx", "ry"],
            _ => &[],
        };
        let mut rec = tag.clone();
        for k in keys {
            if let Some(v) = attr(&attrs, k) {
                let val = if *k == "d" || *k == "points" {
                    tokens(v)
                } else {
                    norm_num(v.trim())
                };
                rec.push_str(&format!("|{k}={val}"));
            }
        }
        if let Some(t) = attr(&attrs, "transform") {
            rec.push_str(&format!("|transform={}", tokens(t)));
        }
        out.push('\n');
        out.push_str(&rec);
    }
    out
}

fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("<!--") {
        out.push_str(&rest[..at]);
        match rest[at + 4..].find("-->") {
            Some(end) => rest = &rest[at + 4 + end + 3..],
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// Shape elements in document order: (tag, raw attribute string).
fn elements(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while end < bytes.len() && (bytes[end].is_ascii_alphanumeric()) {
            end += 1;
        }
        let tag = &text[start..end];
        if matches!(
            tag,
            "path" | "circle" | "line" | "polyline" | "polygon" | "rect"
        ) {
            match text[end..].find('>') {
                Some(gt) => {
                    out.push((tag.to_string(), text[end..end + gt].to_string()));
                    i = end + gt + 1;
                }
                None => break,
            }
        } else {
            i = end.max(start + 1);
        }
    }
    out
}

fn attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=\"");
    let at = attrs.find(&needle)?;
    let rest = &attrs[at + needle.len()..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// Number/letter tokens of a path or points string, numbers normalized.
fn tokens(s: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_alphabetic() {
            out.push(c.to_string());
            i += 1;
        } else if c.is_ascii_digit() || c == '.' || c == '-' || c == '+' {
            let start = i;
            if chars[i] == '-' || chars[i] == '+' {
                i += 1;
            }
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let mut j = i + 1;
                if j < chars.len() && (chars[j] == '-' || chars[j] == '+') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let tok: String = chars[start..i].iter().collect();
            if tok.chars().any(|c| c.is_ascii_digit()) {
                out.push(norm_num(&tok));
            }
        } else {
            i += 1;
        }
    }
    out.join(" ")
}

/// Textual number normalization: `-0` -> `0`, `.5` -> `0.5`, trailing fraction
/// zeros and leading integer zeros stripped. Exponent forms go through f64.
fn norm_num(tok: &str) -> String {
    let tok = tok.trim();
    if tok.contains(['e', 'E']) {
        return match tok.parse::<f64>() {
            Ok(v) => norm_num(&format!("{v}")),
            Err(_) => tok.to_string(),
        };
    }
    let (neg, rest) = match tok.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, tok.strip_prefix('+').unwrap_or(tok)),
    };
    let (ip, fp) = match rest.split_once('.') {
        Some((a, b)) => (a, b),
        None => (rest, ""),
    };
    let ip = ip.trim_start_matches('0');
    let ip = if ip.is_empty() { "0" } else { ip };
    let fp = fp.trim_end_matches('0');
    if ip == "0" && fp.is_empty() {
        return "0".to_string();
    }
    format!(
        "{}{}{}",
        if neg { "-" } else { "" },
        ip,
        if fp.is_empty() {
            String::new()
        } else {
            format!(".{fp}")
        }
    )
}

fn contains_ascii_ci(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Positive test: the retired set's magnifier with its comment stripped,
    /// attributes reordered and presentation noise added, must hash to the
    /// database entry for the original file.
    #[test]
    fn planted_stripped_geometry_matches() {
        let planted = r#"<svg stroke-width="9" viewBox="0 0 18 18" fill="none">
  <path fill="none" stroke="currentColor" d="M15.75 15.75L11.6386 11.6386"/>
  <path stroke-width="1.5" d="M7.75 13.25C10.7875 13.25 13.25 10.7875 13.25 7.75C13.25 4.7125 10.7875 2.25 7.75 2.25C4.7125 2.25 2.25 4.7125 2.25 7.75C2.25 10.7875 4.7125 13.25 7.75 13.25Z"/>
</svg>"#;
        assert_eq!(
            geometry_hash(planted),
            "9214dc8a30e604a73013f267099c82a24ba41419b4c89c2946168569d7923f58"
        );
        assert!(is_retired_viewbox(planted));
    }

    #[test]
    fn lucide_geometry_does_not_match() {
        let lucide = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><g transform="translate(12 12) scale(0.83) translate(-12 -12)"><path d="m21 21-4.34-4.34"/><circle cx="11" cy="11" r="8"/></g></svg>"#;
        assert!(!is_retired_viewbox(lucide));
        let hashes: HashSet<&str> = include_str!("nucleo-hashes.txt")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .collect();
        assert!(!hashes.contains(geometry_hash(lucide).as_str()));
    }
}
