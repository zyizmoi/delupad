//! What the fit check lets pass, all in one place, each with its reason: the sizes the design
//! allows under 44, and faults known and not yet fixed. A line of `KNOWN` that no longer
//! matches a fault fails the check, so that list only gets shorter.

/// Touch targets DESIGN.md draws smaller than 44: the selector they start with, the least
/// width and height, and where the design says so.
pub(super) const SMALLER: &[(&str, f32, f32, &str)] = &[
    (
        "block-handle",
        32.,
        44.,
        "DESIGN.md 10: the block handle is 44 high and the gutter wide, 32 on a phone",
    ),
    ("gx-chip", 36., 36., "design-notes 12.6: Graph chips are 36"),
    (
        "emoji-picker",
        36.,
        36.,
        "a dense grid to pick from: its cells are 36, as keyboards draw theirs",
    ),
];

/// Boxes that scroll up and down by their own means, so what runs past them is one scroll away.
pub(super) const SCROLLS: &[(&str, &str)] = &[(
    "page",
    "the note's page scrolls its own list of rows (editor/page.rs)",
)];

pub(super) struct Known {
    /// The test that finds it.
    pub test: &'static str,
    /// Words of the scene's name; empty for any scene of the test.
    pub scene: &'static str,
    /// Words of the control, as the failing line names it.
    pub control: &'static str,
    /// Words of what is wrong with it.
    pub what: &'static str,
    /// Why it is let pass.
    pub why: &'static str,
}

pub(super) const KNOWN: &[Known] = &[];
