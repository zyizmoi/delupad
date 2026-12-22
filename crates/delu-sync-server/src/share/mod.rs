//! Read-only share links: their own module and their own `shares/` folder in the data folder, so
//! Delu Sync libraries are not touched.
//!
//! A sharer locks a note on their device and sends sealed bytes; this server never holds a key
//! that opens them. It keeps them ([`ShareStore`]), answers readers and the sharer
//! ([`Sharing`]), and serves the one reader page that unlocks them in the browser.
//!
//! | Request | Who | What |
//! |---|---|---|
//! | `GET /s/<link>` | anyone | the reader page, the same for every link |
//! | `GET /v1/shares/<link>` and `…/pieces/<id>` | anyone | sealed bytes of a live link |
//! | `PUT /v1/shares/<link>/pieces/<id>` | the link's sharing key | one sealed piece |
//! | `PUT /v1/shares/<link>` | the link's sharing key | make a link, or swap it to a new version |
//! | `DELETE /v1/shares/<link>` | sharing key or publish password | stop it for good |
//! | `GET /v1/shares` | sharing key or publish password | every link |
//! | `PUT /v1/share-keys` | publish password | let a sharing key in |

mod http;
mod store;

pub(crate) use http::router;
pub use http::{ReaderFiles, Sharing};
pub use store::{Listed, ShareError, ShareLimits, ShareStore};
