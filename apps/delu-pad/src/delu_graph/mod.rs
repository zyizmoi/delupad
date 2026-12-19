//! The idea graph at run time: one model that owns the graph engine, keeps it current, schedules its
//! heavy work, persists it and answers the UI. No UI here; the Graph and Connections views are built
//! against the API of [`model::GraphModel`] (docs/spec/specs/idea-visualisation.md 8, 11, 12).
//!
//! * `prefs`, `library`, `vault`, `build`, `core`, `checks`, `usage`: GPUI-free and unit-tested.
//! * `model`: the GPUI entity, with the scheduling (CONSTITUTION articles 1, 2 and 4).

pub(crate) mod build;
pub(crate) mod checks;
pub(crate) mod core;
#[cfg(test)]
mod follow_tests;
pub(crate) mod glue;
pub(crate) mod library;
#[cfg(test)]
mod live_tests;
pub(crate) mod model;
pub(crate) mod prefs;
pub(crate) mod rules;
pub(crate) mod ui;
pub(crate) mod usage;
pub(crate) mod vault;

pub(crate) use model::{GraphModel, LlmHandle};
