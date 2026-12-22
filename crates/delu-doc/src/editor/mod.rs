//! The editing core: every structural change to a document goes through
//! [`core::Core`].

// Library code never panics on a broken invariant: a command that cannot
// find what it expects does nothing (C07-10, X01-01). Tests may unwrap.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod core;
#[cfg(test)]
mod drag_walk_tests;
#[cfg(test)]
pub(crate) mod fuzz_tests;
pub mod table_ops;
pub mod vim;
pub mod words;
