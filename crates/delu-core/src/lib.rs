//! The UI-free Delupad app model, built over the [`delu_ports`] traits.
//!
//! A [`Workspace`] scans a vault of Markdown notes, keeps an in-memory index (titles, tags,
//! links, backlinks, search) and owns every write: block edits are splices through
//! `delu-md`, annotations are appended to per-note JSONL logs through `delu-annot`, and annotation
//! anchors follow the text when it changes. Nothing here writes a note's text on behalf of the
//! AI: the only text APIs take text from the caller.
//!
//! Time and IDs come from the injected [`Clock`] and [`IdGen`].
//!
//! ```
//! use delu_core::{Workspace, VaultPath};
//! use delu_ports::{FixedClock, MemoryVault, SeqIdGen};
//! use futures::executor::block_on;
//!
//! let vault = MemoryVault::new();
//! vault.put("Home.md", "# Home\n\nSee [[Ideas]].\n")?;
//! vault.put("Ideas.md", "# Ideas\n")?;
//! let ws = block_on(Workspace::open(vault, FixedClock::new(0), SeqIdGen::new("id")))?;
//! let ideas = VaultPath::new("Ideas.md")?;
//! assert_eq!(ws.backlinks(&ideas).len(), 1);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod annotations;
mod error;
mod format;
mod hash;
mod index;
mod links;
mod repair;
mod scrub;
mod search;
mod workspace;

pub use annotations::NewAnnotation;
pub use delu_annot::{
    Access, Annotation, AnnotationId, Author, BlockId, Channel, Confidence, Epoch, Event, Kind,
    NoteId, ParseError, ReplyId, Severity, SourceQuote, State, Support,
};
pub use delu_md::WikiLink;
pub use delu_ports::{Clock, IdGen, Vault, VaultPath};
pub use error::Error;
pub use format::{stamp_vault, vault_access};
pub use hash::fnv1a64;
pub use index::NoteMeta;
pub use links::LinkIndex;
pub use repair::{LogSnapshot, NoteSnapshot, RepairAction, RepairPlan, plan_repairs};
pub use scrub::scrub_log;
pub use search::SearchHit;
pub use workspace::{Backlink, Workspace};
