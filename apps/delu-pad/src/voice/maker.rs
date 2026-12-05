//! Who a browser's cloud speech belongs to (audit F35, design §7; owner decision 5 Dec 2026:
//! name the maker only for Chrome (Google) and Safari (Apple); every other browser keeps "this
//! browser's speech service").
//!
//! The user agent is the only source. It is read when Settings or the consent sheet draws, never at
//! rest, and it never leaves the device.

/// The cloud recipient of one browser or phone's speech, as far as the app can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "Chrome, Safari and the phone are chosen only on the platform that has them; their copy and tests name them on every build"
)]
pub(crate) enum Maker {
    /// Chrome and Chromium: Google's speech service.
    Chrome,
    /// Safari: Apple's speech service.
    Safari,
    /// Any other browser, named only as "this browser's speech service".
    OtherBrowser,
    /// Android's system speech: the phone maker's service.
    Phone,
    /// A native app with no named cloud engine.
    Device,
}

impl Maker {
    /// This build's maker.
    pub(crate) fn current() -> Self {
        #[cfg(target_family = "wasm")]
        {
            let ua = web_sys::window()
                .and_then(|w| w.navigator().user_agent().ok())
                .unwrap_or_default();
            if ua.contains("Chrome/") && !ua.contains("Edg/") && !ua.contains("OPR/") {
                Maker::Chrome
            } else if ua.contains("Safari/") && !ua.contains("Chrome/") && !ua.contains("Chromium/")
            {
                Maker::Safari
            } else {
                Maker::OtherBrowser
            }
        }
        #[cfg(all(not(target_family = "wasm"), target_os = "android"))]
        {
            Maker::Phone
        }
        #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
        {
            Maker::Device
        }
    }

    /// The Settings row's label.
    pub(crate) fn row_label(self) -> &'static str {
        match self {
            Maker::Chrome => "Chrome's speech (Google)",
            Maker::Safari => "Safari's speech (Apple)",
            Maker::OtherBrowser => "This browser's speech service",
            Maker::Phone => "This phone's speech service",
            Maker::Device => "This device's speech service",
        }
    }

    /// The Settings row's description: where the voice goes, only when needed.
    pub(crate) fn row_description(self) -> &'static str {
        match self {
            Maker::Chrome => {
                "Only when this browser cannot turn speech into text on the device. Your voice goes to Google while you speak; Google's terms apply. Delu keeps no recording."
            }
            Maker::Safari => {
                "Only when this browser cannot turn speech into text on the device. Your voice goes to Apple while you speak; Apple's terms apply. Delu keeps no recording."
            }
            Maker::OtherBrowser => {
                "Only when this browser cannot turn speech into text on the device. Your voice goes to its speech service while you speak; its terms apply. Delu keeps no recording."
            }
            Maker::Phone => {
                "Only when this phone cannot turn speech into text on the device. Your voice may go to the phone maker's service while you speak; its terms apply. Delu keeps no recording."
            }
            Maker::Device => {
                "Only when this device cannot turn speech into text on the device. Your voice may go to the device maker's service while you speak; its terms apply. Delu keeps no recording."
            }
        }
    }

    /// The consent sheet's heading.
    pub(crate) fn heading(self) -> &'static str {
        match self {
            Maker::Chrome => "Use Chrome's speech?",
            Maker::Safari => "Use Safari's speech?",
            Maker::OtherBrowser => "Use this browser's speech?",
            Maker::Phone => "Use this phone's speech service?",
            Maker::Device => "Use this device's speech service?",
        }
    }

    /// The consent sheet's body.
    pub(crate) fn body(self) -> &'static str {
        match self {
            Maker::Chrome => {
                "Chrome sends your voice to Google to turn it into text. Google's terms apply. Delu keeps no recording."
            }
            Maker::Safari => {
                "Safari sends your voice to Apple to turn it into text. Apple's terms apply. Delu keeps no recording."
            }
            Maker::OtherBrowser => {
                "This browser sends your voice to its speech service to turn it into text. Its terms apply. Delu keeps no recording."
            }
            Maker::Phone => {
                "This phone's speech service may send your voice to its maker to turn it into text. Their terms apply. Delu keeps no recording."
            }
            Maker::Device => {
                "This device's speech service may send your voice to its maker to turn it into text. Their terms apply. Delu keeps no recording."
            }
        }
    }

    /// The mono path line.
    pub(crate) fn path(self) -> &'static str {
        match self {
            Maker::Chrome => "your voice \u{2192} google \u{2192} text, in this browser",
            Maker::Safari => "your voice \u{2192} apple \u{2192} text, in this browser",
            Maker::OtherBrowser => {
                "your voice \u{2192} this browser's speech service \u{2192} text"
            }
            Maker::Phone => "your voice \u{2192} the phone maker \u{2192} text, on this phone",
            Maker::Device => "your voice \u{2192} the device maker \u{2192} text, on this device",
        }
    }

    /// The primary button's label.
    pub(crate) fn primary(self) -> &'static str {
        match self {
            Maker::Chrome => "Use Chrome's speech",
            Maker::Safari => "Use Safari's speech",
            Maker::OtherBrowser => "Use this browser's speech",
            Maker::Phone => "Use the phone's speech",
            Maker::Device => "Use this device's speech",
        }
    }

    /// The caption under the buttons.
    pub(crate) fn remembered(self) -> &'static str {
        match self {
            Maker::Phone => "Remembered on this phone \u{b7} change it in Settings, Voice",
            Maker::Device => "Remembered on this device \u{b7} change it in Settings, Voice",
            _ => "Remembered for this browser \u{b7} change it in Settings, Voice",
        }
    }

    /// The words after "to" in the voice card's header, and in the local engine's label.
    pub(crate) fn recipient(self) -> &'static str {
        match self {
            Maker::Chrome => "Google",
            Maker::Safari => "Apple",
            Maker::OtherBrowser => "this browser's speech service",
            Maker::Phone => "the phone maker's speech service",
            Maker::Device => "the device maker's speech service",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Maker;

    #[test]
    fn only_chrome_and_safari_are_named() {
        for (m, name) in [
            (Maker::Chrome, "Google"),
            (Maker::Safari, "Apple"),
            (Maker::OtherBrowser, "this browser's speech service"),
        ] {
            assert_eq!(m.recipient(), name);
        }
        assert!(!Maker::OtherBrowser.row_label().contains("Microsoft"));
        assert!(Maker::Chrome.row_label().contains("Google"));
        assert!(Maker::Safari.row_label().contains("Apple"));
    }
}
