//! A log file installed before anything else starts, so a failed launch still
//! leaves a trace: the Windows build has no console for `eprintln!`. Paths stay
//! `PathBuf` end to end (wide APIs on Windows), never UTF-8 or ANSI strings.
//!
//! People attach the log to bug reports, so every message goes through
//! [`delu_core::scrub_log`] here, on the way out: [`write`] for the app's own lines and
//! [`message`] for the `log` records of each platform's logger.
#![allow(
    unsafe_code,
    reason = "backtrace capture and message boxes: libc and Win32 calls with no safe wrapper"
)]

use std::fs::File;
use std::io::Write;
use std::sync::{Mutex, OnceLock};
#[cfg(not(target_family = "wasm"))]
use std::{fs::OpenOptions, path::PathBuf};

static FILE: OnceLock<Mutex<File>> = OnceLock::new();
#[cfg(not(target_family = "wasm"))]
static OPENED: OnceLock<PathBuf> = OnceLock::new();
/// Bytes written to the current log file this session (plus its size at
/// open): past the cap, `write` rotates it aside (A05-04).
#[cfg(not(target_family = "wasm"))]
static WRITTEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(not(target_family = "wasm"))]
const LOG_CAP: u64 = 1 << 20;

/// `~/Library/Logs/delu-pad` on macOS, `%LOCALAPPDATA%\delu-pad\logs` on
/// Windows; independent of where the program itself lives. Always the app's own
/// per-user directory, never a shared temp directory. `DELU_LOG_DIR` is honoured in
/// debug builds, and in release builds only when it lies inside the temp directory, the
/// repo's `target/` or the active `DELU_HOME` (see [`scratch_log_dir`]), so the perf
/// probes keep their logs in scratch space and nothing can point a release at another folder.
#[cfg(not(target_family = "wasm"))]
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("DELU_LOG_DIR") {
        #[cfg(debug_assertions)]
        return Some(PathBuf::from(d));
        #[cfg(not(debug_assertions))]
        {
            let home = std::env::var_os("DELU_HOME").map(PathBuf::from);
            let exe = std::env::current_exe().ok();
            if let Some(ok) = scratch_log_dir(
                std::path::Path::new(&d),
                &std::env::temp_dir(),
                home.as_deref(),
                exe.as_deref(),
            ) {
                return Some(ok);
            }
        }
    }
    #[cfg(target_os = "macos")]
    let base = dirs::home_dir().map(|h| h.join("Library").join("Logs").join("delu-pad"));
    #[cfg(not(target_os = "macos"))]
    let base = dirs::data_local_dir().map(|d| d.join("delu-pad").join("logs"));
    base
}

/// `requested` when it is inside one of the scratch places tooling may log to: the temp
/// directory, the `target/` folder the running binary was built into, or `home` (the active
/// `DELU_HOME`). The same rule the scripts apply to library paths. A path with `..` is
/// refused, and links are resolved on the part that exists, so a link cannot lead out.
#[cfg(not(target_family = "wasm"))]
#[cfg_attr(
    debug_assertions,
    allow(dead_code, reason = "debug builds honour DELU_LOG_DIR as is")
)]
pub fn scratch_log_dir(
    requested: &std::path::Path,
    temp: &std::path::Path,
    home: Option<&std::path::Path>,
    exe: Option<&std::path::Path>,
) -> Option<PathBuf> {
    use std::path::Component;
    if !requested.is_absolute() || requested.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    // Resolves the deepest part that exists, then appends the rest as written.
    fn resolved(p: &std::path::Path) -> PathBuf {
        let mut rest = Vec::new();
        let mut cur = p;
        loop {
            if let Ok(real) = std::fs::canonicalize(cur) {
                return rest.iter().rev().fold(real, |acc, s| acc.join(s));
            }
            match (cur.parent(), cur.file_name()) {
                (Some(parent), Some(name)) => {
                    rest.push(name.to_owned());
                    cur = parent;
                }
                _ => return p.to_path_buf(),
            }
        }
    }
    let target = exe.and_then(|e| {
        e.ancestors()
            .find(|a| a.file_name().is_some_and(|n| n == "target"))
    });
    let real = resolved(requested);
    [Some(temp), home, target]
        .into_iter()
        .flatten()
        .any(|root| real.starts_with(resolved(root)))
        .then_some(requested.to_path_buf())
}

/// The file actually written, or where it would go.
#[cfg(not(target_family = "wasm"))]
pub fn path() -> PathBuf {
    OPENED.get().cloned().unwrap_or_else(|| {
        dir().map_or_else(|| PathBuf::from("delu-pad.log"), |d| d.join("delu-pad.log"))
    })
}

/// Creates `dir` (and parents) for the owner only, and tightens it when it already exists.
#[cfg(not(target_family = "wasm"))]
fn private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        // The per-user profile folder is already private on Windows.
        std::fs::create_dir_all(dir)
    }
}

/// Opens `p` for appending, readable by the owner only (0600 on Unix, also for a file an
/// older build created with the default mode).
#[cfg(not(target_family = "wasm"))]
fn open_private(p: &std::path::Path) -> std::io::Result<File> {
    let mut o = OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let f = o.open(p)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(f)
}

/// What a panic leaves in the log and in logcat: where it happened and how long its
/// message was, never the message. A message can quote a slice of a note (a failed string
/// slice) or the `Debug` of a value (an `unwrap` on an `Err`), so its text is not safe to
/// keep. The length is enough to tell panics apart; a hash is left out because a short
/// text can be guessed back from it.
pub fn panic_summary(location: Option<(&str, u32, u32)>, payload: Option<&str>) -> String {
    let at = location.map_or_else(
        || "unknown location".to_owned(),
        |(file, line, col)| format!("{file}:{line}:{col}"),
    );
    let len = payload.map_or_else(|| "non-text".to_owned(), |p| format!("{} bytes", p.len()));
    format!("panicked at {at}: message redacted ({len})")
}

/// [`panic_summary`] for a live panic.
pub fn redacted_panic(info: &std::panic::PanicHookInfo<'_>) -> String {
    let p = info.payload();
    let text = p
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| p.downcast_ref::<String>().map(String::as_str));
    panic_summary(
        info.location().map(|l| (l.file(), l.line(), l.column())),
        text,
    )
}

/// A record's message as it may be written: without a writer's names and words.
pub fn message(r: &log::Record) -> String {
    delu_core::scrub_log(&r.args().to_string())
}

/// A record's whole line. Only the message is scrubbed: the level and target are the code's own.
pub fn record_line(r: &log::Record) -> String {
    format!("{} {}: {}", r.level(), r.target(), message(r))
}

#[cfg(not(target_family = "wasm"))]
struct Logger;

#[cfg(not(target_family = "wasm"))]
impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn || m.target().starts_with("delu_pad")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            write_scrubbed(&record_line(r));
        }
    }
    fn flush(&self) {}
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(s: &str);
    #[wasm_bindgen::prelude::wasm_bindgen(js_namespace = console, js_name = warn)]
    fn console_warn(s: &str);
    #[wasm_bindgen::prelude::wasm_bindgen(js_namespace = console, js_name = log)]
    fn console_log(s: &str);
}

/// The browser's logger: the console, in place of GPUI's, which writes messages as they are.
#[cfg(target_family = "wasm")]
struct Console;

#[cfg(target_family = "wasm")]
impl log::Log for Console {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        let line = record_line(r);
        match r.level() {
            log::Level::Error => console_error(&line),
            log::Level::Warn => console_warn(&line),
            _ => console_log(&line),
        }
    }
    fn flush(&self) {}
}

/// Takes the `log` records. Call before `gpui_platform::web_init`, which sets the level and whose
/// own logger is then refused.
#[cfg(target_family = "wasm")]
pub fn init_web() {
    let _ = log::set_logger(&Console);
}

/// Panics in the console without their message, which can quote a note. Call after
/// `gpui_platform::web_init`, whose hook prints the message; a debug build keeps that one.
#[cfg(target_family = "wasm")]
pub fn redact_web_panics() {
    if !cfg!(debug_assertions) {
        std::panic::set_hook(Box::new(|info| console_error(&redacted_panic(info))));
    }
}

/// Opens the log (trimmed when large), captures `log` records (GPUI's
/// included) and panics. Panic messages are redacted (see [`panic_summary`]). When the
/// log directory cannot be created, nothing is written to a file; never fails the launch.
#[cfg(not(target_family = "wasm"))]
pub fn init() {
    let open = |dir: PathBuf| -> std::io::Result<File> {
        private_dir(&dir)?;
        let p = dir.join("delu-pad.log");
        let big = std::fs::metadata(&p).is_ok_and(|m| m.len() > LOG_CAP);
        if big {
            let _ = std::fs::rename(&p, dir.join("delu-pad.old.log"));
        }
        let f = open_private(&p)?;
        WRITTEN.store(
            std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0),
            std::sync::atomic::Ordering::Relaxed,
        );
        let _ = OPENED.set(p);
        Ok(f)
    };
    if let Some(Ok(f)) = dir().map(open) {
        let _ = FILE.set(Mutex::new(f));
    }
    let _ = log::set_logger(&Logger).map(|()| log::set_max_level(log::LevelFilter::Info));
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Redacted already, and a backtrace's source paths are the developer's.
        write_scrubbed(&format!(
            "PANIC {}\n{}\n{}",
            redacted_panic(info),
            std::backtrace::Backtrace::force_capture(),
            frames()
        ));
        // The default hook would print the message to stderr; keep it out of there too in
        // release builds (a debug run is the developer's own terminal).
        #[cfg(debug_assertions)]
        default(info);
        #[cfg(not(debug_assertions))]
        let _ = &default;
    }));
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    // As it is: which install ran is no part of the library.
    write_scrubbed(&format!(
        "start Delupad {} ({exe})",
        crate::buildinfo::display()
    ));
}

/// The panicking stack as raw return addresses and the binary's load address:
/// release builds carry no symbols, so the backtrace above reads as unknown
/// frames. Resolve with the debug info scripts/release.sh keeps, e.g.
/// `atos -o delu-pad.dSYM -l <base> <addresses>` on macOS.
#[cfg(not(target_family = "wasm"))]
fn frames() -> String {
    use std::ffi::c_void;
    let mut ips = [std::ptr::null_mut::<c_void>(); 64];
    #[cfg(unix)]
    let (n, base) = {
        #[repr(C)]
        struct DlInfo {
            fname: *const i8,
            fbase: *mut c_void,
            sname: *const i8,
            saddr: *mut c_void,
        }
        unsafe extern "C" {
            fn backtrace(buf: *mut *mut c_void, size: i32) -> i32;
            fn dladdr(addr: *const c_void, info: *mut DlInfo) -> i32;
        }
        let mut info = DlInfo {
            fname: std::ptr::null(),
            fbase: std::ptr::null_mut(),
            sname: std::ptr::null(),
            saddr: std::ptr::null_mut(),
        };
        unsafe { dladdr(frames as *const c_void, &mut info) };
        (
            unsafe { backtrace(ips.as_mut_ptr(), 64) }.max(0) as usize,
            info.fbase,
        )
    };
    #[cfg(windows)]
    let (n, base) = {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn RtlCaptureStackBackTrace(
                skip: u32,
                n: u32,
                buf: *mut *mut c_void,
                hash: *mut u32,
            ) -> u16;
            fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        }
        (
            unsafe { RtlCaptureStackBackTrace(0, 64, ips.as_mut_ptr(), std::ptr::null_mut()) }
                as usize,
            unsafe { GetModuleHandleW(std::ptr::null()) },
        )
    };
    let ips: Vec<String> = ips[..n].iter().map(|p| format!("{p:?}")).collect();
    format!(
        "base {base:?} {} frames: {}",
        std::env::consts::ARCH,
        ips.join(" ")
    )
}

/// One message to the log file and stderr, without names and words from the library.
pub fn write(line: &str) {
    #[cfg(test)]
    crate::leak_check::logged(line);
    write_scrubbed(&delu_core::scrub_log(line));
}

/// Writes a line as it stands: only for one that holds nothing of the writer's.
fn write_scrubbed(line: &str) {
    #[cfg(test)]
    crate::leak_check::wrote(line);
    eprintln!("{line}");
    let Some(f) = FILE.get() else { return };
    let Ok(mut f) = f.lock() else { return };
    let secs = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = writeln!(f, "[{secs}] {line}");
    let _ = f.flush();
    // Rotate mid-session too (A05-04): past the cap, the file moves aside
    // to .old.log and a fresh one takes its place.
    #[cfg(not(target_family = "wasm"))]
    {
        use std::sync::atomic::Ordering;
        let n = WRITTEN.fetch_add(line.len() as u64 + 24, Ordering::Relaxed) + line.len() as u64;
        if n > LOG_CAP
            && let Some(p) = OPENED.get()
        {
            let old = p.with_file_name("delu-pad.old.log");
            let _ = std::fs::rename(p, &old);
            if let Ok(fresh) = open_private(p) {
                *f = fresh;
            }
            WRITTEN.store(0, Ordering::Relaxed);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    #[test]
    fn log_dir_override_is_limited_to_scratch_places() {
        let temp = delu_doc::test_dir::test_dir("delu-log-scratch");
        let home = temp.join("delu-home-x");
        let exe = Path::new("/repo/target/release/delu-pad");
        let ok = |p: &Path| scratch_log_dir(p, &temp, Some(&home), Some(exe)).is_some();
        assert!(ok(&temp.join("run/logs")));
        assert!(ok(&home.join("logs")));
        assert!(ok(Path::new("/repo/target/perf/logs")));
        assert!(!ok(Path::new("/Users/someone/Library/Logs/delu-pad")));
        assert!(!ok(Path::new("/repo/src/logs")));
        assert!(!ok(&temp.join("a/../../etc")), "no .. escapes");
        assert!(!ok(Path::new("relative/logs")));
        assert!(scratch_log_dir(&temp.join("x"), &temp, None, None).is_some());
        assert!(scratch_log_dir(Path::new("/elsewhere"), &temp, None, None).is_none());
    }

    /// A05-02: the app's own info records are written (module targets are
    /// `delu_pad::…`, with an underscore, not `delu-pad`).
    #[test]
    fn own_crate_info_records_are_enabled() {
        use log::Log as _;
        let enabled = |target: &str, level: log::Level| {
            Logger.enabled(&log::Metadata::builder().target(target).level(level).build())
        };
        assert!(enabled("delu_pad::app", log::Level::Info));
        assert!(enabled("gpui::platform", log::Level::Warn));
        assert!(!enabled("gpui::platform", log::Level::Info));
        assert!(!enabled("delu-pad", log::Level::Info));
    }

    #[test]
    fn a_record_is_scrubbed_but_keeps_its_level_and_target() {
        let line = record_line(
            &log::Record::builder()
                .args(format_args!(
                    "reading /Users/someone/Notes/Made up.md: denied"
                ))
                .level(log::Level::Warn)
                .target("delu_doc::store")
                .build(),
        );
        assert_eq!(line, "WARN delu_doc::store: reading <name>.md: denied");
    }

    #[test]
    fn a_link_in_scratch_cannot_lead_out() {
        let base = delu_doc::test_dir::test_dir("delu-log-link");
        let scratch = base.join("scratch");
        std::fs::create_dir_all(&scratch).expect("mkdir");
        // The "outside" place is a different root than the scratch root being tested.
        let outside = base.join("outside");
        std::fs::create_dir_all(&outside).expect("mkdir");
        std::os::unix::fs::symlink(&outside, scratch.join("out")).expect("link");
        assert!(scratch_log_dir(&scratch.join("out/logs"), &scratch, None, None).is_none());
        assert!(scratch_log_dir(&scratch.join("in/logs"), &scratch, None, None).is_some());
    }

    #[test]
    fn a_panic_message_with_note_text_is_redacted() {
        let secret = "dear diary, my password is hunter2";
        let s = panic_summary(Some(("src/editor.rs", 10, 4)), Some(secret));
        assert!(!s.contains("diary") && !s.contains("hunter2"), "{s}");
        assert!(s.contains("src/editor.rs:10:4") && s.contains("34 bytes"));
        assert!(panic_summary(None, None).contains("unknown location"));
    }

    #[test]
    fn a_live_panic_is_redacted() {
        let out = std::sync::Arc::new(Mutex::new(String::new()));
        let sink = out.clone();
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if let Ok(mut s) = sink.lock() {
                *s = redacted_panic(info);
            }
        }));
        let note = String::from("secret note text");
        let _ = std::panic::catch_unwind(|| {
            let _ = &note[0..100]; // str slice panic quotes the text
        });
        let owned =
            std::panic::catch_unwind(|| std::panic::panic_any(String::from("private words")));
        std::panic::set_hook(prev);
        assert!(owned.is_err());
        let got = out.lock().map(|s| s.clone()).unwrap_or_default();
        assert!(!got.contains("private") && !got.contains("secret"), "{got}");
    }

    #[test]
    fn the_log_file_and_directory_are_owner_only() {
        let base = delu_doc::test_dir::test_dir("delu-log-test");
        let dir = base.join("logs");
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let p = dir.join("delu-pad.log");
        std::fs::write(&p, "old").expect("old file, default mode");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        private_dir(&dir).expect("private dir");
        drop(open_private(&p).expect("open"));
        let mode =
            |q: &std::path::Path| std::fs::metadata(q).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&p), 0o600);
        let fresh = dir.join("new.log");
        drop(open_private(&fresh).expect("open"));
        assert_eq!(mode(&fresh), 0o600);
    }
}

/// A launch that cannot continue: logged, shown (Windows has no console),
/// exit code 1.
#[cfg(not(target_family = "wasm"))]
pub fn fatal(what: &str, err: &anyhow::Error) -> ! {
    write_scrubbed(&format!(
        "ERROR {what}: {} (log: {})",
        delu_core::scrub_log(&format!("{err:#}")),
        path().display()
    ));
    #[cfg(target_os = "windows")]
    {
        let text = format!("{what}\n\n{err:#}\n\nLog: {}", path().display());
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(
                hwnd: *mut std::ffi::c_void,
                text: *const u16,
                caption: *const u16,
                kind: u32,
            ) -> i32;
        }
        // MB_OK | MB_ICONERROR
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                wide(&text).as_ptr(),
                wide("Delupad").as_ptr(),
                0x10,
            );
        }
    }
    std::process::exit(1)
}
