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

/// The root URI of the primary emulated volume, on the external storage
/// provider: authority `com.android.externalstorage.documents`, root id
/// `primary_emulated` (`DocumentsContract.EXTERNAL_STORAGE_PRIMARY_EMULATED_ROOT_ID`).
///
/// This is the form `StorageVolume.createOpenDocumentTreeIntent()` builds,
/// extra for extra. DocumentsUI's `launchToInitialUri` sends a root URI
/// through `loadRoot`, which opens the volume at its root directory with
/// the top-level folders listed. The document form for the bare volume
/// root (`.../document/primary%3A`) was tried first (delu patch 0171,
/// first revision): on a Pixel 7 it fell back to the device root, the
/// same empty "Can't use this folder" screen as no initial URI at all.
pub(crate) const PRIMARY_VOLUME_ROOT_URI: &str =
    "content://com.android.externalstorage.documents/root/primary_emulated";

/// Where the directory picker starts: the primary volume, so its listing
/// shows the top-level folders. Without an initial URI the picker falls
/// back to the device root, which on Android 16 lists no folders and
/// refuses the root itself ("Can't use this folder"), so no folder can be
/// picked at all. Other volumes stay reachable from the picker's root menu.
pub(crate) fn tree_picker_initial_uri() -> &'static str {
    PRIMARY_VOLUME_ROOT_URI
}

#[cfg(test)]
mod tests {
    use super::{
        EXTRA_INITIAL_URI, EXTRA_SHOW_ADVANCED, PRIMARY_VOLUME_ROOT_URI, tree_picker_initial_uri,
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

    /// `(authority, kind segment, document id)` of a DocumentsProvider URI.
    fn parts(uri: &str) -> (&str, &str, String) {
        let rest = uri.strip_prefix("content://").expect("content scheme");
        let (authority, path) = rest.split_once('/').expect("authority and path");
        let (kind, doc) = path.split_once('/').expect("kind and document id");
        (authority, kind, percent_decode(doc))
    }

    #[test]
    fn the_initial_uri_is_the_primary_emulated_root_uri() {
        let uri = tree_picker_initial_uri();
        assert_eq!(uri, PRIMARY_VOLUME_ROOT_URI);
        let (authority, kind, root_id) = parts(uri);
        assert_eq!(authority, "com.android.externalstorage.documents");
        // Root form: the shape StorageVolume.createOpenDocumentTreeIntent
        // builds. DocumentsUI sends a root URI through loadRoot; the bare
        // volume-root document URI fell back to the device root on device.
        assert_eq!(kind, "root", "initial URI must be root-form: {uri}");
        assert_eq!(
            root_id, "primary_emulated",
            "EXTERNAL_STORAGE_PRIMARY_EMULATED_ROOT_ID: {uri}"
        );
    }

    #[test]
    fn the_initial_uri_is_not_a_restricted_location() {
        // DocumentsUI refuses an initial URI inside /Android/data,
        // /Android/obb or /Android/sandbox and falls back to the device
        // root. A root URI names a volume, never one of those paths.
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
