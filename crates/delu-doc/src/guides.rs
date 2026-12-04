//! The 开始指南 built into the binaries (shared-mock/library, built by
//! shared-mock/guides/build.py; crates/delu-doc/build.rs embeds it): the app seeds
//! a new library with them (its `guides.rs`), and 导入最新的开始指南 in the
//! app and `delu guide import` put them into a folder of their own
//! (`Store::import_guides`).

include!(concat!(env!("OUT_DIR"), "/guides.rs"));

/// Where the guides keep their pictures and attachments, from the library's top.
pub const ASSETS: &str = ".assets/guides/";

/// The guides. The `chinese` flag is kept for callers and ignored: the app is English-only.
pub fn files(_chinese: bool) -> Vec<(&'static str, &'static [u8])> {
    FILES.to_vec()
}

/// The folder an import makes, by the guides' language (the app's other
/// languages name it through their own tables).
pub fn folder_name(_chinese: bool) -> &'static str {
    "Delu Guide"
}
