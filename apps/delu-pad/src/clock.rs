//! The one clock the app's logic reads: debounces, holds, toasts, fades, retry windows, undo
//! windows and every other "how long ago" question that decides what the user sees.
//!
//! In a build it is the system clock (`web_time`: std natively, `performance.now` in a browser).
//! In a test it is GPUI's own test clock, the one `TestAppContext::executor().advance_clock`
//! moves and the one `executor.timer` waits on, so a timer and a stamp the app took always agree
//! and time stands still until the test moves it. Zed does the same: its code reads
//! `BackgroundExecutor::now` ("calling this instead of `std::time::Instant::now` allows the use
//! of fake timers in tests", `vendor/gpui/crates/gpui/src/executor.rs`) and a test advances
//! `TestClock` (`vendor/gpui/crates/gpui_scheduler/src/clock.rs`).
//!
//! What stays on the system clock, on purpose: measuring how long real work took (frame times,
//! benches, the perf probes, the devtools driver) and waits on the OS (a print job, a file lock,
//! a thumbnail's decode budget). A test cannot and should not move those.
//!
//! `crate::design::motion` builds the animation clock on this one (`since`, `now`, `freeze`).

use std::time::Duration;
pub use web_time::Instant;

/// Now: the instant a stamp, a deadline or a start is taken from.
#[inline]
pub(crate) fn now() -> Instant {
    #[cfg(test)]
    {
        test::now()
    }
    #[cfg(not(test))]
    {
        Instant::now()
    }
}

/// How long ago `then` was (zero if it is still to come).
#[inline]
pub(crate) fn since(then: impl std::borrow::Borrow<Instant>) -> Duration {
    now().saturating_duration_since(*then.borrow())
}

/// Unix milliseconds now (0 if the clock is before 1970): for stamps that are stored or compared
/// with a stored time. It moves with [`now`], so a test that advances one advances the other.
pub(crate) fn unix_ms() -> u64 {
    #[cfg(test)]
    {
        test::unix_ms()
    }
    #[cfg(not(test))]
    {
        wall_ms()
    }
}

fn wall_ms() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
pub(crate) use test::{advance, bind, set_unix_ms};

#[cfg(test)]
mod test {
    use super::{Duration, Instant};
    use gpui::BackgroundExecutor;
    use std::cell::RefCell;

    /// What this test thread reads time from.
    #[derive(Clone)]
    struct Source {
        /// The executor whose clock the test advances; none for a test with no GPUI context.
        executor: Option<BackgroundExecutor>,
        /// Where the clock started, and how far a test with no executor has moved it.
        origin: Instant,
        moved: Duration,
        /// The unix time at `origin`.
        unix_at_origin: u64,
    }

    thread_local! {
        static SOURCE: RefCell<Option<Source>> = const { RefCell::new(None) };
    }

    /// This thread's source, made on first use. A copy, so no borrow is held while the executor
    /// runs timers that read the clock in turn.
    fn source() -> Source {
        SOURCE.with(|s| {
            s.borrow_mut()
                .get_or_insert_with(|| Source {
                    executor: None,
                    origin: Instant::now(),
                    moved: Duration::ZERO,
                    unix_at_origin: super::wall_ms(),
                })
                .clone()
        })
    }

    pub(super) fn now() -> Instant {
        let s = source();
        match &s.executor {
            Some(ex) => ex.now(),
            None => s.origin + s.moved,
        }
    }

    /// How far the clock has moved since this thread's test began, in milliseconds.
    fn moved_ms(s: &Source) -> u64 {
        let at = match &s.executor {
            Some(ex) => ex.now().saturating_duration_since(s.origin),
            None => s.moved,
        };
        u64::try_from(at.as_millis()).unwrap_or(u64::MAX)
    }

    pub(super) fn unix_ms() -> u64 {
        let s = source();
        s.unix_at_origin + moved_ms(&s)
    }

    /// A GPUI test starts here: from now on the app reads the executor's clock, which starts
    /// where the test platform put it and moves only when the test advances it.
    pub(crate) fn bind(executor: &BackgroundExecutor) {
        SOURCE.with(|s| {
            *s.borrow_mut() = Some(Source {
                executor: Some(executor.clone()),
                origin: executor.now(),
                moved: Duration::ZERO,
                unix_at_origin: super::wall_ms(),
            });
        });
    }

    /// Moves the clock on by `by`: the executor's (so its timers fire) when the test has one.
    pub(crate) fn advance(by: Duration) {
        let s = source();
        match &s.executor {
            Some(ex) => ex.advance_clock(by),
            None => SOURCE.with(|s| {
                if let Some(s) = s.borrow_mut().as_mut() {
                    s.moved += by;
                }
            }),
        }
    }

    /// Sets the unix clock to `at` (it moves on from there with the rest of the clock): for a test
    /// that stamps data at a known moment and then stands at another.
    pub(crate) fn set_unix_ms(at: u64) {
        let moved = moved_ms(&source());
        SOURCE.with(|s| {
            if let Some(s) = s.borrow_mut().as_mut() {
                s.unix_at_origin = at.saturating_sub(moved);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn time_stands_still_until_the_test_moves_it() {
        let a = now();
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(now(), a);
        assert_eq!(since(a), Duration::ZERO);
        advance(Duration::from_secs(3));
        assert_eq!(since(a), Duration::from_secs(3));
    }

    #[test]
    fn the_unix_clock_moves_with_the_clock() {
        let a = unix_ms();
        advance(Duration::from_secs(90));
        assert_eq!(unix_ms() - a, 90_000);
    }

    #[gpui::test]
    fn a_gpui_test_reads_the_executor_clock(cx: &mut gpui::TestAppContext) {
        bind(&cx.executor());
        let a = now();
        assert_eq!(a, cx.executor().now());
        cx.executor().advance_clock(Duration::from_millis(250));
        assert_eq!(since(a), Duration::from_millis(250));
        advance(Duration::from_millis(50));
        assert_eq!(since(a), Duration::from_millis(300));
    }

    /// The class this module closes: logic that reads the system clock cannot be moved by a test,
    /// so it waits in real time and is slow and flaky. A direct read of the system clock belongs
    /// in code that measures real work or waits on the OS, listed here with why.
    #[test]
    fn logic_reads_the_app_clock_not_the_system_clock() {
        const REAL: &[(&str, &str)] = &[
            ("clock.rs", "this module"),
            ("devtools", "the dev driver times real frames"),
            ("selftest.rs", "the self-test times real runs"),
            ("perf_hud", "the HUD measures real frames and CPU"),
            ("android", "the Android probes time real devices"),
            ("mermaid.rs", "benches of real work"),
            ("logging.rs", "a log line's calendar time"),
            ("fs_watch.rs", "a temp file's name"),
            ("printing.rs", "waits on the OS print and web-view calls"),
            ("autosave.rs", "times what a save cost"),
            ("loading.rs", "logs what the listing cost"),
            ("app/frame_probe.rs", "times real frames"),
            (
                "app/render_tests/a11y.rs",
                "what a screen reader costs, run by hand",
            ),
            ("app/drag_bench.rs", "times real frames, run by hand"),
            (
                "app/offscreen_capture.rs",
                "screenshots wait on the real GPU",
            ),
            (
                "app/render_tests.rs",
                "measures a test's own CPU and wall time",
            ),
            (
                "app/render_tests/navigation.rs",
                "a real deadline on background tasks",
            ),
            ("editor/file.rs", "a thumbnail's decode budget is real work"),
            (
                "editor/image.rs",
                "the decoders' frame stamps run on threads; a file's mtime",
            ),
            (
                "editor/reflow_anim.rs",
                "perf counters of the glide's own cost",
            ),
            ("editor/render.rs", "the render's own cost counter"),
            ("editor/version_morph.rs", "bench"),
            ("delu_graph/core.rs", "bench"),
            ("delu_graph/model.rs", "logs what a layout cost"),
            ("delu_graph/ui/canvas.rs", "times a real frame"),
            ("delu_graph/ui/card_spike.rs", "bench"),
            ("delu_graph/ui/perf_tests.rs", "benches"),
            ("delu_graph/ui/scene.rs", "benches in tests"),
            (
                "delu_reader/chatgpt.rs",
                "a sign-in's token expiry and a lock wait are real",
            ),
            ("delu_reader/debug.rs", "times a real call"),
        ];
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("src is readable").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        walk(&src, &mut files);
        let mut found = Vec::new();
        for path in files {
            let rel = path
                .strip_prefix(&src)
                .expect("under src")
                .to_string_lossy()
                .into_owned();
            if REAL.iter().any(|(p, _)| rel.starts_with(p)) {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("a source file");
            for (i, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or_default();
                let reads = code.contains("Instant::now")
                    || code.contains("SystemTime::now")
                    || (code.contains(".elapsed()")
                        && !code.contains("self.elapsed()")
                        && !code.contains("voice.elapsed()")
                        && !code.contains("clocks.elapsed()"));
                if reads {
                    found.push(format!("{rel}:{}: {}", i + 1, line.trim()));
                }
            }
        }
        assert!(
            found.is_empty(),
            "read time through crate::clock (or list the file in REAL with its reason):\n{}",
            found.join("\n")
        );
    }
}
