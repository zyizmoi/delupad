#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Markdown blocks with byte ranges, splice-only edits, wikilinks, tags, frontmatter.
//!
//! The note text is never rewritten: every edit replaces, inserts or removes whole byte
//! ranges and leaves every other byte exactly as it was (line endings included).
//!
//! ```
//! let src = "# Title\n\nHello [[world]] #greeting\n";
//! let doc = delu_md::parse(src);
//! assert_eq!(doc.blocks().len(), 2);
//! let edited = doc.replace_block(src, 1, "Hello there")?;
//! assert_eq!(edited, "# Title\n\nHello there\n");
//! # Ok::<(), delu_md::MdError>(())
//! ```

mod blocks;
pub mod changelog;
mod error;
mod frontmatter;
mod links;
mod text;

pub use blocks::{Block, BlockId, BlockKind, Document, ListItem, parse, parse_with_layout};
pub use error::MdError;
pub use frontmatter::{
    BodyStart, ByteOffset, Eol, FrontMatter, FrontMatterEnd, FrontMatterRange, Frontmatter,
    FrontmatterEdit, KeyValue, NoteLayout, NoteSpan, RelationKey, Splice, add_relation,
    frontmatter_broken, frontmatter_get, frontmatter_get_list, frontmatter_key,
    frontmatter_key_count, frontmatter_link_add, frontmatter_link_remove, frontmatter_link_spans,
    frontmatter_links, frontmatter_properties, frontmatter_remove, frontmatter_set,
    identity_note_id, is_our_log_id, is_safe_note_id, is_ulid_shape, legacy_note_id, locate,
    own_line_id, remove_relation,
};
pub use links::{Address, AddressForm, LinkKind, Tag, WikiLink, addresses, links, tags};
pub use text::{escape_line_start, title, word_count};
