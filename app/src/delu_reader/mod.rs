//! The second reader in the app: margin notes drawn beside the editor.
//!
//! GPUI-free parts (`bridge`, `vault`, `clock`, `anchor`, `layout`) are unit-tested on their own.

#![allow(dead_code)]

pub(crate) mod anchor;
pub(crate) mod bridge;
pub(crate) mod clock;
pub(crate) mod layout;
pub(crate) mod vault;
