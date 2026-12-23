//! Faults the fit check knows about and lets pass, in one place, each with its reason. A line
//! here that no longer matches a fault fails the check, so the list only gets shorter.

pub(super) struct Known {
    /// The test that finds it.
    pub test: &'static str,
    /// Words of the control, as the failing line names it.
    pub control: &'static str,
    /// Words of what is wrong with it.
    pub what: &'static str,
    /// Why it is let pass.
    pub why: &'static str,
}

pub(super) const KNOWN: &[Known] = &[];
