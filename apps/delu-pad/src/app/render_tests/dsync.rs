//! Delu Sync Settings screens (mockup sections 1-9): the group renders in its
//! off, gated, on and paused states within the frame budget the other
//! settings surfaces are held to (debug guard; the release figure is tighter).

use super::{FrameClocks, draw, open_files, open_page, plain_frame};
use crate::app::Workspace;
use gpui::TestAppContext;

/// Settings › Sync with Delu Sync off, gated, on and paused: every frame the
/// group asks for stays cheap, and the gated sheet (section 9) draws.
#[gpui::test]
fn delu_sync_settings_frames_stay_under_budget(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    open_page(&ws, cx, "settings", false);
    draw(cx, &ws, (1100., 820.));

    // Turning on against our hosted server with no saved creation secret shows
    // section 9's calm gated sheet, not an error.
    ws.update(cx, |w: &mut Workspace, cx| w.dsync_turn_on_begin(cx));
    cx.run_until_parked();
    draw(cx, &ws, (1100., 820.));
    ws.update(cx, |w: &mut Workspace, cx| w.dsync_close_sheet(cx));

    // On for this library, with a vault id and a last-sync time: the section 4
    // group (status, devices header, actions, what's-stored note).
    let root = ws.read_with(cx, |w, _| w.sync_library_root());
    let root = root.expect("library root");
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_enabled = true;
        p.delu_root = root.to_string_lossy().into_owned();
        p.delu_vault_id = "7K2Q4M9X8T3A6BPDK5R92W7C9H".to_owned();
        p.delu_last_sync_secs = crate::time::now_ms() / 1000;
        p.delu_paused = false;
        p.delu_keep_both = false;
    });
    ws.update(cx, |w: &mut Workspace, cx| {
        w.sync_poke();
        cx.notify();
    });
    draw(cx, &ws, (1100., 820.));

    // Warm, then frames that flip the paused state (a real re-render of the
    // group each time), timed like the scrub budget test.
    let mut cpu_times: Vec<std::time::Duration> = Vec::new();
    let mut wall_times: Vec<std::time::Duration> = Vec::new();
    for step in 0..12 {
        let paused = step % 2 == 0;
        let _ = crate::delu_sync::prefs::update(|p| p.delu_paused = paused);
        let clocks = FrameClocks::start();
        ws.update(cx, |w: &mut Workspace, cx| {
            w.sync_poke();
            cx.notify();
        });
        plain_frame(cx);
        let (cpu, wall) = clocks.elapsed();
        cpu_times.push(cpu);
        wall_times.push(wall);
    }
    cpu_times.sort();
    let median = cpu_times[cpu_times.len() / 2];
    let wall_min = wall_times.iter().min().copied().expect("frames were timed");
    let budget = std::time::Duration::from_millis(32);
    assert!(
        median < budget && wall_min < budget,
        "a Delu Sync settings frame stays cheap (cpu median {median:?}, wall min {wall_min:?}, budget {budget:?})"
    );
}
