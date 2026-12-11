//! Paper mode (docs/plans/paper-mode.md): one setting (Off, Auto or On) and the device's power
//! signals come to one answer, [`Paper`]. Off: nothing changes. Still (Auto while the device
//! saves power or runs hot): motion is Off and the caret holds still, nothing a writer can feel
//! in their hands changes. Full (On): still, plus paged scrolling and the paper/black ink.
//!
//! The decision is the pure [`resolve`]; the state is two packed atomics read the way
//! `motion::level` reads its own (thread-local in tests, so a test's answer is its own).
//! There is no timer: the signals are refreshed on events (startup, a window coming forward,
//! a thermal change, the first key after 20 s), never on the UI thread, at most once a 20 s
//! (`settings::paper_refresh`).

#[cfg(test)]
use std::cell::Cell;
#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

/// The Paper mode setting (Settings › Appearance › Paper mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaperPref {
    /// Nothing changes.
    Off,
    /// Still while the device saves power or runs hot; off otherwise. The default.
    #[default]
    Auto,
    /// Still, paged scrolling and paper/black ink, always.
    On,
}

const OFF_CODE: u8 = 0;
const AUTO_CODE: u8 = 1;
const ON_CODE: u8 = 2;

impl PaperPref {
    /// The setting's stored word: "off" and "on"; empty (the default) is Auto.
    pub fn from_setting(setting: &str) -> Self {
        match setting {
            "off" => PaperPref::Off,
            "on" => PaperPref::On,
            _ => PaperPref::Auto,
        }
    }

    /// The word the setting stores for this preference.
    pub fn to_setting(self) -> &'static str {
        match self {
            PaperPref::Off => "off",
            PaperPref::Auto => "",
            PaperPref::On => "on",
        }
    }

    fn code(self) -> u8 {
        match self {
            PaperPref::Off => OFF_CODE,
            PaperPref::Auto => AUTO_CODE,
            PaperPref::On => ON_CODE,
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            OFF_CODE => PaperPref::Off,
            ON_CODE => PaperPref::On,
            _ => PaperPref::Auto,
        }
    }
}

/// What the device reports. Each is `None` where the platform cannot say (the web build
/// cannot see the battery saver; most platforms report no thermal state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PowerSignals {
    /// The system's battery saver / low-power mode is on.
    pub low_power: Option<bool>,
    /// The device reports a serious or critical thermal state.
    pub hot: Option<bool>,
}

impl PowerSignals {
    /// Neither signal known: the state every platform starts in.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the tests reset to it; the app starts from the packed zero"
        )
    )]
    pub const NONE: PowerSignals = PowerSignals {
        low_power: None,
        hot: None,
    };

    /// Whether the device asks the app to save power: saving, or hot.
    pub fn saving(self) -> bool {
        self.low_power == Some(true) || self.hot == Some(true)
    }

    fn pack(self) -> u8 {
        let bit = |known: Option<bool>| match known {
            None => 0b00,
            Some(false) => 0b01,
            Some(true) => 0b11,
        };
        bit(self.low_power) | bit(self.hot) << 2
    }

    fn unpack(code: u8) -> Self {
        let get = |code: u8| match code & 0b11 {
            0b01 => Some(false),
            0b11 => Some(true),
            _ => None,
        };
        PowerSignals {
            low_power: get(code),
            hot: get(code >> 2),
        }
    }
}

/// What Paper mode does right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paper {
    /// Off: motion, caret and scrolling as the other settings say.
    Off,
    /// Auto, active: motion Off and the caret still; scrolling and colours untouched.
    Still,
    /// On: still, paged scrolling and paper/black ink.
    Full,
}

impl Paper {
    /// Motion Off and the still caret (Still or Full).
    pub fn still(self) -> bool {
        self != Paper::Off
    }

    /// Paged scrolling (Full only).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "slice 2 (paged scrolling) uses this")
    )]
    pub fn paged(self) -> bool {
        self == Paper::Full
    }

    /// The paper or black token set (Full only).
    #[cfg_attr(not(test), expect(dead_code, reason = "slice 3 (paper ink) uses this"))]
    pub fn ink(self) -> bool {
        self == Paper::Full
    }
}

/// The whole decision, pure: On is always Full; Auto is Still while the device saves power
/// or runs hot and Off otherwise (unknown signals never activate it); Off is Off.
pub fn resolve(pref: PaperPref, signals: PowerSignals) -> Paper {
    match pref {
        PaperPref::Off => Paper::Off,
        PaperPref::On => Paper::Full,
        PaperPref::Auto => {
            if signals.saving() {
                Paper::Still
            } else {
                Paper::Off
            }
        }
    }
}

#[cfg(not(test))]
static PREF: AtomicU8 = AtomicU8::new(AUTO_CODE);
#[cfg(not(test))]
static SIGNALS: AtomicU8 = AtomicU8::new(0);

#[cfg(test)]
thread_local! {
    static TEST_PREF: Cell<u8> = const { Cell::new(AUTO_CODE) };
    static TEST_SIGNALS: Cell<u8> = const { Cell::new(0) };
}

fn pref_code() -> u8 {
    #[cfg(test)]
    {
        TEST_PREF.with(Cell::get)
    }
    #[cfg(not(test))]
    {
        PREF.load(Ordering::Relaxed)
    }
}

fn signals_code() -> u8 {
    #[cfg(test)]
    {
        TEST_SIGNALS.with(Cell::get)
    }
    #[cfg(not(test))]
    {
        SIGNALS.load(Ordering::Relaxed)
    }
}

fn store_pref(code: u8) {
    #[cfg(test)]
    TEST_PREF.with(|c| c.set(code));
    #[cfg(not(test))]
    PREF.store(code, Ordering::Relaxed);
}

fn store_signals(code: u8) {
    #[cfg(test)]
    TEST_SIGNALS.with(|c| c.set(code));
    #[cfg(not(test))]
    SIGNALS.store(code, Ordering::Relaxed);
}

/// The Paper mode setting now.
pub fn pref() -> PaperPref {
    PaperPref::from_code(pref_code())
}

/// The last signals the device reported (`PowerSignals::NONE` until the first read).
pub fn signals() -> PowerSignals {
    PowerSignals::unpack(signals_code())
}

/// What Paper mode does now: the setting resolved against the last signals.
pub fn current() -> Paper {
    resolve(pref(), signals())
}

/// Motion Off and the caret still, whatever the Motion setting says.
pub fn still() -> bool {
    current().still()
}

/// Paged scrolling of the note (Paper On).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "slice 2 (paged scrolling) uses this")
)]
pub fn paged() -> bool {
    current().paged()
}

/// The paper (light look) or black (dark look) token set (Paper On).
#[cfg_attr(not(test), expect(dead_code, reason = "slice 3 (paper ink) uses this"))]
pub fn ink() -> bool {
    current().ink()
}
/// Records the setting and the signals; true when the answer changed, so the caller can
/// redraw (the change applies on the next frame).
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the app records preference and signals separately; tests set both"
    )
)]
pub fn set(pref: PaperPref, signals: PowerSignals) -> bool {
    let was = current();
    store_pref(pref.code());
    store_signals(signals.pack());
    current() != was
}

/// Records the setting, keeping the last signals (`settings::apply`).
pub fn set_pref(pref: PaperPref) -> bool {
    let was = current();
    store_pref(pref.code());
    current() != was
}

/// Records the signals, keeping the setting (a power or thermal refresh).
pub fn set_signals(signals: PowerSignals) -> bool {
    let was = current();
    store_signals(signals.pack());
    current() != was
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_every_pref_against_every_signal_pair() {
        let each = [None, Some(false), Some(true)];
        for low_power in each {
            for hot in each {
                let signals = PowerSignals { low_power, hot };
                assert_eq!(resolve(PaperPref::Off, signals), Paper::Off, "{signals:?}");
                assert_eq!(resolve(PaperPref::On, signals), Paper::Full, "{signals:?}");
                let want = if signals.saving() {
                    Paper::Still
                } else {
                    Paper::Off
                };
                assert_eq!(resolve(PaperPref::Auto, signals), want, "{signals:?}");
            }
        }
        // Auto with nothing known waits forever; On is Full whatever the signals say.
        assert_eq!(resolve(PaperPref::Auto, PowerSignals::NONE), Paper::Off);
        assert_eq!(
            resolve(
                PaperPref::On,
                PowerSignals {
                    low_power: Some(false),
                    hot: Some(false)
                }
            ),
            Paper::Full
        );
    }

    #[test]
    fn the_setting_words_round_trip_and_empty_is_auto() {
        for pref in [PaperPref::Off, PaperPref::Auto, PaperPref::On] {
            assert_eq!(PaperPref::from_setting(pref.to_setting()), pref, "{pref:?}");
        }
        assert_eq!(PaperPref::from_setting(""), PaperPref::Auto);
        assert_eq!(PaperPref::from_setting("auto"), PaperPref::Auto);
    }

    #[test]
    fn set_reports_only_a_change() {
        assert!(set(PaperPref::On, PowerSignals::NONE));
        assert!(!set(PaperPref::On, PowerSignals::NONE));
        assert_eq!(current(), Paper::Full);
        assert!(paged() && ink() && still());
        // Signals cannot change the answer while On.
        assert!(!set_signals(PowerSignals {
            low_power: Some(true),
            hot: Some(true)
        }));
        assert!(set(PaperPref::Auto, PowerSignals::NONE));
        assert_eq!(current(), Paper::Off);
        assert!(!still() && !paged() && !ink());
        assert!(set_signals(PowerSignals {
            low_power: Some(true),
            hot: None
        }));
        assert_eq!(current(), Paper::Still);
        assert!(still() && !paged() && !ink());
        assert!(set_pref(PaperPref::Off));
        assert_eq!(current(), Paper::Off);
        // Leave the thread as found: Auto, nothing known.
        set(PaperPref::Auto, PowerSignals::NONE);
    }

    #[test]
    fn signals_pack_round_trip() {
        let each = [None, Some(false), Some(true)];
        for low_power in each {
            for hot in each {
                let signals = PowerSignals { low_power, hot };
                assert_eq!(PowerSignals::unpack(signals.pack()), signals);
            }
        }
    }
}
