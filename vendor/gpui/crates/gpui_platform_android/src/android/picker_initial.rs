//! Pure helpers for the SAF directory picker's starting location (delu): the URI
//! `ACTION_OPEN_DOCUMENT_TREE` opens on. No Android or GPUI types, so the tests
//! here build and run on the host, like `ime_edit.rs`:
//! `rustc --edition 2024 --test picker_initial.rs -o target/ime-host/picker_initial && target/ime-host/picker_initial`.
//! `pickers.rs` drives them from `launch_open_document_tree`.

/// `DocumentsContract.EXTRA_INITIAL_URI`: the picker's starting location.
pub(crate) const EXTRA_INITIAL_URI: &str = "android.intent.extra.INITIAL_URI";

/// The document URI of the primary volume's root directory, on the external
/// storage provider: authority `com.android.externalstorage.documents`,
/// document id `primary:` (percent-encoded as `primary%3A` in the URI).
///
/// Document form, not tree form: DocumentsUI's `launchToInitialUri` accepts a
/// document URI and opens straight at it, while a tree URI for an already
/// granted folder is recognised as an authorised node, the last-accessed
/// stack overrides the requested location and the pick button can stay
/// hidden. A document URI for the volume root has no grant history, so the
/// picker opens there and lists its folders.
pub(crate) const PRIMARY_VOLUME_DOCUMENT_URI: &str =
    "content://com.android.externalstorage.documents/document/primary%3A";

/// Where the directory picker starts: the primary volume's root directory, so
/// its listing shows the top-level folders. Without an initial URI the picker
/// falls back to the device root, which on Android 16 lists no folders and
/// refuses the root itself ("Can't use this folder"), so no folder can be
/// picked at all. Other volumes stay reachable from the picker's root menu.
pub(crate) fn tree_picker_initial_uri() -> &'static str {
    PRIMARY_VOLUME_DOCUMENT_URI
}

#[cfg(test)]
mod tests {
    use super::{EXTRA_INITIAL_URI, PRIMARY_VOLUME_DOCUMENT_URI, tree_picker_initial_uri};

    /// Minimal percent-decoding for the one encoded character these URIs carry.
    fn percent_decode(s: &str) -> String {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or_default();
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// `(authority, kind segment, document id)` of a DocumentsProvider URI.
    fn parts(uri: &str) -> (&str, &str, String) {
        let rest = uri.strip_prefix("content://").expect("content scheme");
        let (authority, path) = rest.split_once('/').expect("authority and path");
        let (kind, doc) = path.split_once('/').expect("kind and document id");
        (authority, kind, percent_decode(doc))
    }

    #[test]
    fn the_initial_uri_names_the_primary_volume_root_as_a_document() {
        let uri = tree_picker_initial_uri();
        assert_eq!(uri, PRIMARY_VOLUME_DOCUMENT_URI);
        let (authority, kind, doc_id) = parts(uri);
        assert_eq!(authority, "com.android.externalstorage.documents");
        // Document form: DocumentsUI opens straight at a document URI. Tree
        // form would be hijacked by the last-accessed stack (see the const).
        assert_eq!(kind, "document", "initial URI must be document-form: {uri}");
        assert_eq!(doc_id, "primary:", "the root of the primary volume: {uri}");
    }

    #[test]
    fn the_initial_uri_is_not_a_restricted_location() {
        // DocumentsUI pre-emptively refuses an initial URI inside
        // /Android/data, /Android/obb or /Android/sandbox on the external
        // storage provider and falls back to the device root.
        let (_, _, doc_id) = parts(tree_picker_initial_uri());
        let path = doc_id.strip_prefix("primary:").unwrap_or(&doc_id);
        for restricted in ["Android/data", "Android/obb", "Android/sandbox"] {
            assert!(
                !path.starts_with(restricted),
                "initial URI path {path:?} is restricted"
            );
        }
    }

    #[test]
    fn the_extra_name_is_documents_contracts() {
        assert_eq!(EXTRA_INITIAL_URI, "android.intent.extra.INITIAL_URI");
    }
}
