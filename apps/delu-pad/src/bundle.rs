//! Unpacking a library bundle (`.qmdb`, written by web/bundle.py): a run of
//! `[u32 LE path length][path][u32 LE data length][data]`, paths relative to the library
//! folder; `QMZ1` and a zlib stream of that run when it is packed. The Android build seeds
//! its demo library from one, so does a native first launch (src/welcome.rs), and the web
//! build unpacks its own into memory (src/web.rs; the two can share more at the next merge).
#![cfg_attr(
    target_family = "wasm",
    allow(dead_code, reason = "the web build unpacks its bundle in src/web.rs")
)]

/// The library a web page opens with no `?lib=`: the show-off Demo, the same seed the
/// desktop and Android first launches unpack. `?lib=delu` opens the mockup parity library in FAST (dev) builds only; shipped builds pack no parity library.
pub(crate) const DEFAULT_WEB_LIBRARY: &str = "delu-demo";

fn is_library_name(n: &str) -> bool {
    !n.is_empty()
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The web page's library: `?lib=<name>` first, then `window.DELU_LIBRARY` (the page can set
/// one, e.g. `scripts/web-demo.sh`), then [`DEFAULT_WEB_LIBRARY`]. A name that is not one path
/// segment is ignored, so the two sources get the same filter.
#[cfg_attr(
    not(target_family = "wasm"),
    allow(
        dead_code,
        reason = "web-only: the native builds seed their demo library from a bundle"
    )
)]
pub(crate) fn library_name(from_query: Option<&str>, from_global: Option<&str>) -> String {
    from_query
        .filter(|n| is_library_name(n))
        .or(from_global.filter(|n| is_library_name(n)))
        .unwrap_or(DEFAULT_WEB_LIBRARY)
        .to_owned()
}

/// Calls `put(relative path, data)` for every file in the bundle; returns how many.
/// A path that is not a valid vault-relative path ([`delu_ports::VaultPath`]:
/// absolute, empty, `.`/`..` segments, backslashes) is skipped (X03-01/X03-12).
pub(crate) fn unpack(bytes: &[u8], mut put: impl FnMut(&str, Vec<u8>)) -> Result<usize, String> {
    let inflated;
    let bytes = match bytes.strip_prefix(b"QMZ1") {
        Some(z) => {
            inflated = miniz_oxide::inflate::decompress_to_vec_zlib(z)
                .map_err(|e| format!("bundle: {e:?}"))?;
            &inflated[..]
        }
        None => bytes,
    };
    let mut at = 0usize;
    let mut count = 0usize;
    let mut take = |len: usize| -> Result<&[u8], String> {
        let end = at
            .checked_add(len)
            .filter(|e| *e <= bytes.len())
            .ok_or("truncated bundle")?;
        let slice = &bytes[at..end];
        at = end;
        Ok(slice)
    };
    while let Ok(len) = take(4) {
        let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
        let path = std::str::from_utf8(take(len)?)
            .map_err(|_| "bad path")?
            .to_string();
        let len = take(4)?;
        let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
        let data = take(len)?.to_vec();
        if delu_ports::VaultPath::new(&path).is_err() {
            continue;
        }
        put(&path, data);
        count += 1;
    }
    Ok(count)
}

/// A demo sidecar writes a time as `@NOW-<ms>@` ("2 minutes ago"); each becomes that long
/// before `now` (Unix ms), so a demo library reads the same however old the bundle is. Text
/// with no marker comes back as it is.
pub(crate) fn relative_times(data: Vec<u8>, now: u64) -> Vec<u8> {
    let text = match String::from_utf8(data) {
        Ok(text) => text,
        Err(e) => return e.into_bytes(),
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(i) = rest.find("@NOW-") {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 5..];
        match tail
            .find('@')
            .and_then(|j| Some((j, tail[..j].parse::<u64>().ok()?)))
        {
            Some((j, ms)) => {
                out.push_str(&now.saturating_sub(ms).to_string());
                rest = &tail[j + 1..];
            }
            None => {
                out.push_str("@NOW-");
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (path, data) in files {
            out.extend((path.len() as u32).to_le_bytes());
            out.extend(path.as_bytes());
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(*data);
        }
        out
    }

    proptest::proptest! {
        /// Every file comes out as it went in; a cut or junk bundle is an answer, not a panic.
        #[test]
        fn any_bundle_unpacks_to_its_files(
            files in proptest::collection::vec(
                ("[a-z中]{1,8}\\.md", proptest::collection::vec(proptest::prelude::any::<u8>(), 0..40)),
                0..5,
            ),
            junk in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..40),
            cut in proptest::prelude::any::<proptest::sample::Index>(),
        ) {
            let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, d)| (p.as_str(), d.as_slice())).collect();
            let mut b = bundle(&refs);
            let mut got = Vec::new();
            unpack(&b, |p, d| got.push((p.to_string(), d))).expect("unpacks");
            proptest::prop_assert_eq!(&got, &files);
            b.truncate(cut.index(b.len() + 1));
            b.extend(&junk);
            let _ = unpack(&b, |_, _| {});
            let _ = unpack(&[b"QMZ1".as_slice(), &junk].concat(), |_, _| {});
        }

        #[test]
        fn bytes_without_a_time_marker_are_kept(
            data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..64),
        ) {
            proptest::prop_assume!(!data.windows(5).any(|w| w == b"@NOW-"));
            proptest::prop_assert_eq!(super::relative_times(data.clone(), 1), data);
        }
    }

    #[test]
    fn default_web_library_is_the_demo() {
        assert_eq!(super::library_name(None, None), "delu-demo");
        // The old default and any other bundled library stay reachable by name.
        assert_eq!(super::library_name(Some("delu"), None), "delu");
        assert_eq!(
            super::library_name(Some("delu-graph"), Some("delu")),
            "delu-graph"
        );
        // The global is a fallback, and a name that is not one path segment is ignored by both.
        assert_eq!(super::library_name(None, Some("delu")), "delu");
        assert_eq!(
            super::library_name(Some("../x"), Some("delu-demo")),
            "delu-demo"
        );
        assert_eq!(super::library_name(Some(""), Some("")), "delu-demo");
    }

    #[test]
    fn unpacks_files_and_skips_escapes() {
        let b = bundle(&[
            ("a.md", b"one"),
            ("../evil.md", b"x"),
            ("/abs.md", b"x"),
            ("a//b.md", b"x"),
            ("a/./b.md", b"x"),
            ("a\\b.md", b"x"),
            ("", b"x"),
            ("d/b.md", b"two"),
        ]);
        let mut got = Vec::new();
        let n = unpack(&b, |p, d| got.push((p.to_string(), d))).unwrap();
        assert_eq!(n, 2);
        assert_eq!(
            got,
            vec![
                ("a.md".to_string(), b"one".to_vec()),
                ("d/b.md".to_string(), b"two".to_vec())
            ]
        );
    }

    #[test]
    fn packed_bundles_inflate() {
        let raw = bundle(&[("a.md", b"hello")]);
        let mut packed = b"QMZ1".to_vec();
        packed.extend(miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6));
        let mut got = Vec::new();
        assert_eq!(
            unpack(&packed, |p, d| got.push((p.to_string(), d))).unwrap(),
            1
        );
        assert_eq!(got[0].0, "a.md");
    }

    #[test]
    fn truncated_bundle_is_an_error() {
        let mut b = bundle(&[("a.md", b"hello")]);
        b.truncate(b.len() - 2);
        assert!(unpack(&b, |_, _| {}).is_err());
    }

    #[test]
    fn relative_times_become_a_time_before_now() {
        let data = br#"{"at":"@NOW-180000@","later":"@NOW-60000@"}"#.to_vec();
        assert_eq!(
            String::from_utf8(super::relative_times(data, 1_800_000_000_000)).unwrap(),
            r#"{"at":"1799999820000","later":"1799999940000"}"#
        );
    }

    #[test]
    fn text_without_markers_is_unchanged() {
        let data = br#"{"at":1764806400000}"#.to_vec();
        assert_eq!(super::relative_times(data, 1), br#"{"at":1764806400000}"#);
    }

    /// A marker with no number is left alone rather than swallowing the rest of the file.
    #[test]
    fn a_broken_marker_is_kept() {
        let data = b"@NOW-x@ and @NOW-".to_vec();
        assert_eq!(super::relative_times(data, 5), b"@NOW-x@ and @NOW-");
    }
}
