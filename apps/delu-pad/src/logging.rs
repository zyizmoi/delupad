//! A log file installed before anything else starts, so a failed launch still
//! leaves a trace: the Windows build has no console for `eprintln!`. Paths stay
//! `PathBuf` end to end (wide APIs on Windows), never UTF-8 or ANSI strings.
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

/// `~/Library/Logs/delu-pad` on macOS, `%LOCALAPPDATA%\delu-pad\logs` on
/// Windows; independent of where the program itself lives. Always the app's own
/// per-user directory, never a shared temp directory. `DELU_LOG_DIR` is honoured
/// in debug builds only, so a release build cannot be pointed at a shared folder.
#[cfg(not(target_family = "wasm"))]
pub fn dir() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os("DELU_LOG_DIR") {
        return Some(PathBuf::from(d));
    }
    #[cfg(target_os = "macos")]
    let base = dirs::home_dir().map(|h| h.join("Library").join("Logs").join("delu-pad"));
    #[cfg(not(target_os = "macos"))]
    let base = dirs::data_local_dir().map(|d| d.join("delu-pad").join("logs"));
    base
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

#[cfg(not(target_family = "wasm"))]
struct Logger;

#[cfg(not(target_family = "wasm"))]
impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn || m.target().starts_with("delu-pad")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            write(&format!("{} {}: {}", r.level(), r.target(), r.args()));
        }
    }
    fn flush(&self) {}
}

/// Opens the log (trimmed when large), captures `log` records (GPUI's
/// included) and panics. Panic messages are redacted (see [`panic_summary`]). When the
/// log directory cannot be created, nothing is written to a file; never fails the launch.
#[cfg(not(target_family = "wasm"))]
pub fn init() {
    let open = |dir: PathBuf| -> std::io::Result<File> {
        private_dir(&dir)?;
        let p = dir.join("delu-pad.log");
        let big = std::fs::metadata(&p).is_ok_and(|m| m.len() > 1 << 20);
        if big {
            let _ = std::fs::rename(&p, dir.join("delu-pad.old.log"));
        }
        let f = open_private(&p)?;
        let _ = OPENED.set(p);
        Ok(f)
    };
    if let Some(Ok(f)) = dir().map(open) {
        let _ = FILE.set(Mutex::new(f));
    }
    let _ = log::set_logger(&Logger).map(|()| log::set_max_level(log::LevelFilter::Info));
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!(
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
    write(&format!(
        "start Delu Pad {} ({exe})",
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

/// One line to the log file and stderr.
pub fn write(line: &str) {
    eprintln!("{line}");
    let Some(f) = FILE.get() else { return };
    let Ok(mut f) = f.lock() else { return };
    let secs = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = writeln!(f, "[{secs}] {line}");
    let _ = f.flush();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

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
        let base = std::env::temp_dir().join(format!("delu-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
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
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// A launch that cannot continue: logged, shown (Windows has no console),
/// exit code 1.
#[cfg(not(target_family = "wasm"))]
pub fn fatal(what: &str, err: &anyhow::Error) -> ! {
    write(&format!(
        "ERROR {what}: {err:#} (log: {})",
        path().display()
    ));
    #[cfg(target_os = "windows")]
    {
        let text = format!("{what}\n\n{err:#}\n\n日志 / Log: {}", path().display());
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
                wide("Delu Pad").as_ptr(),
                0x10,
            );
        }
    }
    std::process::exit(1)
}
