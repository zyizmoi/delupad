//! Pure helpers for the SAF directory picker's starting location (delu): the URI
//! `ACTION_OPEN_DOCUMENT_TREE` opens on. No Android or GPUI types, so the tests
//! here build and run on the host, like `ime_edit.rs`:
//! `rustc --edition 2024 --test picker_initial.rs -o target/ime-host/picker_initial && target/ime-host/picker_initial`.
//! `pickers.rs` drives them from `launch_open_document_tree`.

/// `DocumentsContract.EXTRA_INITIAL_URI`: the picker's starting location.
pub(crate) const EXTRA_INITIAL_URI: &str = "android.intent.extra.INITIAL_URI";

/// `DocumentsContract.EXTRA_SHOW_ADVANCED`: show every root in the drawer,
/// not only the picker's usual short list.
pub(crate) const EXTRA_SHOW_ADVANCED: &str = "android.intent.extra.SHOW_ADVANCED";

/// The tree-document URI of the primary volume's Documents directory, on
/// the external storage provider: authority
/// `com.android.externalstorage.documents`, tree and document id
/// `primary:Documents` (percent-encoded as `primary%3ADocuments`).
///
/// EXPERIMENT (delu patch 0171, Pixel verification): the volume-root
/// document URI, the volume root URI and the plain Documents document
/// URI all landed on the device root, so this tries the 4-segment
/// tree-document form `DocumentsContract.buildTreeDocumentUri` builds.
pub(crate) const PRIMARY_VOLUME_DOCUMENTS_TREE_URI: &str =
    "content://com.android.externalstorage.documents/tree/primary%3ADocuments/document/primary%3ADocuments";

/// Where the directory picker starts. Without an initial URI the picker
/// falls back to the device root, which on Android 16 lists no folders and
/// refuses the root itself ("Can't use this folder"), so no folder can be
/// picked at all. Other volumes stay reachable from the picker's root menu.
pub(crate) fn tree_picker_initial_uri() -> &'static str {
    PRIMARY_VOLUME_DOCUMENTS_TREE_URI
}

#[cfg(test)]
mod tests {
    use super::{
        EXTRA_INITIAL_URI, EXTRA_SHOW_ADVANCED, PRIMARY_VOLUME_DOCUMENTS_TREE_URI,
        tree_picker_initial_uri,
    };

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

    /// `(authority, tree id, document id)` of a tree-document URI:
    /// `content://<authority>/tree/<treeId>/document/<docId>`.
    fn tree_parts(uri: &str) -> (&str, String, String) {
        let rest = uri.strip_prefix("content://").expect("content scheme");
        let (authority, path) = rest.split_once('/').expect("authority and path");
        let mut segments = path.split('/');
        assert_eq!(segments.next(), Some("tree"), "tree-form URI: {uri}");
        let tree_id = segments.next().expect("tree id");
        assert_eq!(segments.next(), Some("document"), "tree-form URI: {uri}");
        let doc_id = segments.next().expect("document id");
        assert_eq!(segments.next(), None, "exactly four segments: {uri}");
        (authority, percent_decode(tree_id), percent_decode(doc_id))
    }

    #[test]
    fn the_initial_uri_is_the_primary_documents_tree_uri() {
        let uri = tree_picker_initial_uri();
        assert_eq!(uri, PRIMARY_VOLUME_DOCUMENTS_TREE_URI);
        let (authority, tree_id, doc_id) = tree_parts(uri);
        assert_eq!(authority, "com.android.externalstorage.documents");
        // The 4-segment form DocumentsContract.buildTreeDocumentUri builds,
        // for the primary volume's Documents directory.
        assert_eq!(tree_id, "primary:Documents", "tree id: {uri}");
        assert_eq!(doc_id, "primary:Documents", "document id: {uri}");
    }

    #[test]
    fn the_initial_uri_is_not_a_restricted_location() {
        // DocumentsUI refuses an initial URI inside /Android/data,
        // /Android/obb or /Android/sandbox and falls back to the device
        // root. The Documents directory is never one of those paths.
        let uri = tree_picker_initial_uri();
        for restricted in ["Android/data", "Android/obb", "Android/sandbox"] {
            assert!(
                !uri.contains(restricted),
                "initial URI {uri:?} names a restricted location"
            );
        }
    }

    #[test]
    fn the_extra_names_are_documents_contracts() {
        assert_eq!(EXTRA_INITIAL_URI, "android.intent.extra.INITIAL_URI");
        assert_eq!(EXTRA_SHOW_ADVANCED, "android.intent.extra.SHOW_ADVANCED");
    }
}
