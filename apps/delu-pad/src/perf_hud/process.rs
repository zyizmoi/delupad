//! The Perf HUD's process numbers: CPU, resident memory and wake-ups.
//!
//! macOS reads `rusage_info_v4` (`proc_pid_rusage`): user and system time, the physical footprint
//! (the same figure the idle probe judges, compressed pages included) and the package-idle and
//! interrupt wake-ups charged to the process. Linux and Android read `/proc/self/stat` for the CPU
//! ticks and resident pages, and `/proc/self/status` for the context switches, which are the
//! kernel's wake-ups on that platform. The browser has no process to read: [`SAMPLES`] is false
//! there and the HUD leaves its line out rather than showing three dashes.
//!
//! Nothing here runs while the HUD is hidden, and at most once a second while it is shown.
#![allow(
    unsafe_code,
    reason = "proc_pid_rusage, mach_timebase_info and sysconf for the Perf HUD's process sample"
)]

use std::time::Duration;
use web_time::Instant;

/// Whether this platform can read the process's own cost. The browser (and Windows) cannot, and
/// the HUD then has one line fewer.
pub const SAMPLES: bool = cfg!(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
));

/// A process sample. A figure this platform cannot read is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// Percent of one core, as `ps` and the idle probe count it (a threaded process can pass 100).
    pub cpu_pct: Option<f32>,
    /// Resident memory in MiB; on macOS the physical footprint.
    pub rss_mib: Option<f32>,
    /// Wake-ups per second over the last sample interval.
    pub wakeups_per_s: Option<f32>,
}

/// One reading of the process counters.
#[derive(Clone, Copy, Debug)]
struct Raw {
    /// User plus system CPU time, in seconds.
    cpu_s: f64,
    rss_mib: f64,
    /// A monotonic wake-up counter: only its difference matters.
    wakeups: u64,
}

/// Samples the process at most once a second and keeps the last answer for the HUD's 3 Hz refresh.
#[derive(Default)]
pub struct Sampler {
    last: Option<(Instant, Raw)>,
    sampled_at: Option<Instant>,
    usage: Usage,
}

impl Sampler {
    /// The last sample, refreshing it when a second has passed since the previous one.
    pub fn sample(&mut self) -> Usage {
        let now = Instant::now();
        if self
            .sampled_at
            .is_some_and(|at| now.duration_since(at) < Duration::from_secs(1))
        {
            return self.usage;
        }
        self.sampled_at = Some(now);
        let Some(raw) = raw() else {
            return self.usage;
        };
        let mut usage = self.usage;
        // The footprint is a level, so it is known at once; CPU and wake-ups need a difference.
        usage.rss_mib = Some(raw.rss_mib as f32);
        if let Some((then, before)) = self.last {
            let wall = now.duration_since(then).as_secs_f64();
            if wall > 0. {
                usage.cpu_pct = Some((100. * (raw.cpu_s - before.cpu_s) / wall) as f32);
                usage.wakeups_per_s =
                    Some((raw.wakeups.saturating_sub(before.wakeups) as f64 / wall) as f32);
            }
        }
        self.last = Some((now, raw));
        self.usage = usage;
        usage
    }
}

#[cfg(target_os = "macos")]
fn raw() -> Option<Raw> {
    // SAFETY: `proc_pid_rusage` writes a `rusage_info_v4` (flavor 4) into the pointer, which
    // points at one; the call returning 0 is the promise that every field is initialized.
    let info = unsafe {
        let mut info = std::mem::MaybeUninit::<libc::rusage_info_v4>::uninit();
        let written = libc::proc_pid_rusage(
            std::process::id() as libc::c_int,
            4,
            info.as_mut_ptr().cast::<libc::rusage_info_t>(),
        );
        if written != 0 {
            return None;
        }
        info.assume_init()
    };
    let seconds_per_tick = seconds_per_mach_tick();
    Some(Raw {
        cpu_s: (info.ri_user_time.saturating_add(info.ri_system_time)) as f64 * seconds_per_tick,
        rss_mib: info.ri_phys_footprint as f64 / (1024. * 1024.),
        wakeups: info
            .ri_pkg_idle_wkups
            .saturating_add(info.ri_interrupt_wkups),
    })
}

/// Seconds per mach absolute-time tick (the unit `rusage_info` reports CPU time in).
#[cfg(target_os = "macos")]
#[allow(
    deprecated,
    reason = "libc deprecates mach_timebase_info in favour of the mach2 crate; one pure query does not need that dependency"
)]
fn seconds_per_mach_tick() -> f64 {
    static SCALE: std::sync::LazyLock<f64> = std::sync::LazyLock::new(|| {
        let mut info = libc::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: a pure query that writes one `mach_timebase_info`.
        let _ = unsafe { libc::mach_timebase_info(&mut info) };
        if info.denom == 0 {
            // 1 ns per tick, as every current Mac reports.
            1e-9
        } else {
            f64::from(info.numer) / f64::from(info.denom) / 1e9
        }
    });
    *SCALE
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn raw() -> Option<Raw> {
    // `stat`: fields after the command (which may hold spaces) start at the state, field 3.
    // User and system time are fields 14 and 15, in clock ticks; resident pages are field 24.
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let rest = &stat[stat.rfind(')')? + 1..];
    let (mut utime, mut stime, mut rss_pages) = (0u64, 0u64, 0u64);
    for (i, field) in rest.split_whitespace().enumerate() {
        match i {
            11 => utime = field.parse().ok()?,
            12 => stime = field.parse().ok()?,
            21 => rss_pages = field.parse().ok()?,
            _ => {}
        }
    }
    // SAFETY: `sysconf` only reads system constants.
    let (ticks, page) = unsafe {
        (
            libc::sysconf(libc::_SC_CLK_TCK),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    if ticks <= 0 || page <= 0 {
        return None;
    }
    // `status`: each context switch into this process is a wake-up; none can happen while the
    // process runs, so the two counters together are the kernel's wake-up count.
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let mut wakeups = 0u64;
    for line in status.lines() {
        if let Some(value) = line
            .strip_prefix("voluntary_ctxt_switches:")
            .or_else(|| line.strip_prefix("nonvoluntary_ctxt_switches:"))
            && let Ok(value) = value.trim().parse::<u64>()
        {
            wakeups = wakeups.saturating_add(value);
        }
    }
    Some(Raw {
        cpu_s: cpu_seconds(utime, stime, ticks),
        rss_mib: rss_pages as f64 * page as f64 / (1024. * 1024.),
        wakeups,
    })
}

/// User plus system CPU time, from clock ticks.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn cpu_seconds(utime: u64, stime: u64, ticks: libc::c_long) -> f64 {
    (utime.saturating_add(stime)) as f64 / ticks as f64
}

/// The browser (and Windows, where the overlay is not built in personal dev builds) has no process
/// counters to read.
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "android")))]
fn raw() -> Option<Raw> {
    None
}
