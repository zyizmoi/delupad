//! Unpacking a library bundle (`.qmdb`, written by web/bundle.py): a run of
//! `[u32 LE path length][path][u32 LE data length][data]`, paths relative to the library
//! folder; `QMZ1` and a zlib stream of that run when it is packed. The Android build seeds
//! its demo library from one, like the web build (src/web.rs has its own copy that writes
//! into the in-memory file system; the two can share this at the next merge).

/// Calls `put(relative path, data)` for every file in the bundle; returns how many.
/// A path that climbs out of the library (`..`) is skipped.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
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
        if path.split('/').any(|c| c == "..") {
            continue;
        }
        put(&path, data);
        count += 1;
    }
    Ok(count)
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

    #[test]
    fn unpacks_files_and_skips_escapes() {
        let b = bundle(&[("a.md", b"one"), ("../evil.md", b"x"), ("d/b.md", b"two")]);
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
}
