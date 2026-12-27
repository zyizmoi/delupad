//! `cargo xtask shot <name> [cargo test args]`: the picture tools that used to be tests.
//!
//! Six pictures and a diagram dump were `#[test]` functions that returned at once unless an
//! environment variable named a folder, so every `cargo test` run listed them as passed without
//! checking anything. They are `#[ignore]`d now (a plain test run lists them as ignored, with the
//! reason) and this command runs one on purpose: it refuses to start without the variable that
//! says where the picture goes, then runs the ignored test with its output shown.
//!
//! The variables each tool reads are in its doc comment (`apps/delu-pad/src/app/offscreen_capture.rs`,
//! `state_word_shots.rs`, `render_tests/ai.rs`, `mermaid.rs`).

use crate::util::{self, cargo};
use anyhow::{Result, bail};

/// One picture tool: its name here, the test it runs and the variable that must be set.
struct Shot {
    name: &'static str,
    /// A substring of the test's path: unique in the crate.
    test: &'static str,
    /// The variable that names where the picture goes.
    needs: &'static str,
}

const SHOTS: &[Shot] = &[
    Shot {
        name: "note-page",
        test: "note_page_offscreen",
        needs: "NPE_SHOT",
    },
    Shot {
        name: "dsync",
        test: "dsync_offscreen",
        needs: "DSYNC_SHOT",
    },
    Shot {
        name: "ai-settings",
        test: "ai_settings_offscreen",
        needs: "AI_SHOT",
    },
    Shot {
        name: "tone-sheet",
        test: "tone_sheet_offscreen",
        needs: "TONE_SHOT_DIR",
    },
    Shot {
        name: "state-word",
        test: "state_word_offscreen",
        needs: "DELU_STATE_SHOTS",
    },
    Shot {
        name: "narrow-reading",
        test: "narrow_reading_shots",
        needs: "DELU_NARROW_SHOTS",
    },
    Shot {
        name: "clash",
        test: "clash_offscreen",
        needs: "CLASH_SHOT_DIR",
    },
    Shot {
        name: "narrow-window",
        test: "narrow_window_offscreen",
        needs: "DELU_NARROW_WINDOW_SHOTS",
    },
    Shot {
        name: "two-folders",
        test: "two_folders_offscreen",
        needs: "DELU_TWO_FOLDER_SHOTS",
    },
    Shot {
        name: "sync-setup",
        test: "sync_setup_offscreen",
        needs: "DELU_SYNC_SETUP_SHOTS",
    },
    Shot {
        name: "mermaid-dump",
        test: "mermaid::tests::dump",
        needs: "FDL_MERMAID_DUMP",
    },
];

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    let names: Vec<&str> = SHOTS.iter().map(|s| s.name).collect();
    let Some(shot) = args
        .first()
        .and_then(|n| SHOTS.iter().find(|s| s.name == n))
    else {
        bail!(
            "usage: cargo xtask shot <{}> [cargo test args]",
            names.join("|")
        );
    };
    if std::env::var_os(shot.needs).is_none() {
        bail!(
            "shot {}: set {} to where the picture goes (the other variables are in the test's doc comment)",
            shot.name,
            shot.needs
        );
    }
    let mut cmd = cargo();
    cmd.args(["test", "-p", "delu-pad", "--bin", "delu-pad"]);
    // extra cargo arguments (a feature, a profile) go before the test filter
    cmd.args(&args[1..]);
    cmd.args(["--", shot.test, "--ignored", "--nocapture"]);
    util::run(&mut cmd)
}
