//! Delupad's document engine, free of any UI: the block model, DocxXML
//! reading and writing, the editing core with undo, the library on disk,
//! and Markdown / HTML import plus Markdown export.

// std calls that panic in a browser (clippy.toml); natively web_time is std, so only here.
#![cfg_attr(target_family = "wasm", deny(clippy::disallowed_methods))]

pub mod app_dirs;
pub mod app_url;
pub mod block_ref;
pub mod changes;
pub mod clash;
pub mod clip_html;
pub mod data_images;
pub mod diff;
pub mod doc_stats;
pub mod docxml;
pub mod drop_later;
pub mod editor;
pub mod emoji;
pub mod file_ids;
pub mod find;
#[cfg(feature = "test-no-flush")]
pub mod flush;
pub mod folder_access;
#[cfg(test)]
mod format_fuzz_tests;
pub mod fractional_index;
pub mod lang;
pub mod leaving;
mod list_lines;
pub mod markdown;
pub mod model;
pub mod natural;
pub mod not_utf8;
pub mod palette;
pub mod paste;
pub mod paths;
pub mod pins;
pub mod share_extras;
pub mod shared_mirror;
pub mod shown;
pub mod spacing;
pub mod spoken;
pub mod store;
pub mod sync_removed;
mod table_lines;
#[cfg(feature = "test-dir")]
pub mod test_dir;
pub mod time;
pub mod top_folders;
pub mod versions;
pub mod vfs;
pub mod vfs_journal;
pub mod welcome;
