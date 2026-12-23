//! Share a note by a read-only link.
//!
//! A sharer turns a note into a [`Page`], locks it with a new random [`ReadingKey`] and sends
//! the pieces to their own server. The link carries the key after a `#`, which browsers never
//! send, so the server cannot read what it keeps. The reader's browser opens it with [`Opening`].
//!
//! The server keeps one locked **manifest** per link, which holds the page and lists the locked
//! **pieces** of its pictures. A new version swaps the manifest in one step ([`Publish`]).
//! Everything here is pure: randomness and time come from the caller.
//!
//! ```
//! use delu_share::{LinkId, Opening, Page, Picture, ReadingKey, picture_ref, seal_page};
//! use delu_ports::SequenceRandomSource;
//!
//! let mut rng = SequenceRandomSource::repeated(7);
//! let (link, key) = (LinkId::random(&mut rng)?, ReadingKey::random(&mut rng)?);
//! let page = Page {
//!     html: format!("<p>Hello</p><img src=\"{}\">", picture_ref(0)),
//!     pictures: vec![Picture { mime: "image/png".into(), bytes: vec![1, 2, 3] }],
//! };
//! let sealed = seal_page(&mut rng, &key, link, &page)?;
//!
//! let mut opening = Opening::new(&key, link, &sealed.manifest)?;
//! for (id, bytes) in &sealed.pieces {
//!     opening.add(*id, bytes)?;
//! }
//! assert_eq!(opening.page()?, "<p>Hello</p><img src=\"data:image/png;base64,AQID\">");
//! # Ok::<(), delu_share::Error>(())
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod address;
mod book;
mod client;
mod error;
mod link;
mod page;
mod record;
mod send;
mod wire;

pub use address::{BadAddress, ServerAddress};
pub use book::{Book, Extras, GAP_MS, Kept, PAUSE_MS, Wait, holds_back, send_at};
pub use client::{Auth, Client, Listed, Refusal};
pub use error::Error;
pub use link::{LinkId, ReadingKey, link_url};
pub use page::{Opening, PIECE_PLAINTEXT, Page, Picture, Sealed, picture_ref, seal_page};
pub use record::{Fingerprint, Record, SharingKey};
pub use send::{Draft, Sent, Shared, send};
pub use wire::{LINK_BYTES, MANIFEST_BYTES, PIECE_BYTES, Publish, RECORD_BYTES, signed_headers};
