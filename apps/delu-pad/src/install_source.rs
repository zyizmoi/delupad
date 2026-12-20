//! Which way this copy of Delupad was installed, and so how to update it.
//!
//! The beta promises no update check, so nothing here asks the network: the answer comes from
//! the environment and the path of the running program, which About reads once. One function,
//! [`detect`], owns the decision. Its input is a plain [`Probe`] (what the environment and the
//! path said), so every case is a unit test, and the web build, which has no environment or
//! path to read, gets `Platform::Other` and so no line at all.
//!
//! What is told apart, and why it is reliable:
//! - A Flatpak sets `FLATPAK_ID` and mounts `/.flatpak-info` (the Flatpak documentation names
//!   both); its updates come from the Flatpak remote.
//! - An AppImage's runtime sets `APPIMAGE` to the file's path.
//! - The Linux installer (`platforms/beta-host/install.sh`) always unpacks into a folder named
//!   `delupad.app` and runs the program as `delupad.app/bin/delu-pad`; no other way of getting
//!   Delupad on Linux uses that folder name, so the path is the mark and nothing needs writing.
//! - On macOS the installer and the disk image both leave `Delupad.app` in Applications, and the
//!   bundle cannot carry a marker without breaking its signature, so the two cannot be told
//!   apart: a Mac app shows both ways.
//! - A development build (`target/debug`, `cargo run`) matches nothing, and nothing is shown.

use std::path::Path;

/// The command the beta installer page gives; the Linux and macOS installer are the same script.
/// The host is the one named place, `platforms/beta-host/INSTALL_HOST` (a placeholder until the
/// owner's domain goes in); it serves only `install.sh` and the update feed. The release files
/// the script fetches come from the GitHub Releases page.
pub(crate) const INSTALL_COMMAND: &str = concat!(
    "curl -fsSL https://",
    include_str!("../../../platforms/beta-host/INSTALL_HOST"),
    "/install.sh | sh"
);

/// The system the running program was built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Platform {
    Linux,
    Macos,
    /// Windows, Android, the web and every other target: no update line.
    Other,
}

/// What the environment and the program's path said, as plain values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Probe<'a> {
    pub platform: Platform,
    /// `FLATPAK_ID` is set.
    pub flatpak_id: bool,
    /// `/.flatpak-info` exists.
    pub flatpak_info: bool,
    /// `APPIMAGE` is set and not empty.
    pub appimage: bool,
    /// The running program's resolved path.
    pub exe: Option<&'a Path>,
}

/// How this copy got here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstallSource {
    Flatpak,
    AppImage,
    /// The Linux installer: `~/.local/delupad.app`.
    LinuxInstaller,
    /// `Delupad.app` on a Mac, from the installer or the disk image (the two look the same).
    MacApp,
    Unknown,
}

/// The one decision: which way this copy was installed.
pub(crate) fn detect(probe: &Probe) -> InstallSource {
    match probe.platform {
        Platform::Linux => {
            if probe.flatpak_id || probe.flatpak_info {
                InstallSource::Flatpak
            } else if probe.appimage {
                InstallSource::AppImage
            } else if probe.exe.is_some_and(is_linux_installer_path) {
                InstallSource::LinuxInstaller
            } else {
                InstallSource::Unknown
            }
        }
        Platform::Macos => {
            if probe.exe.is_some_and(is_mac_bundle_path) {
                InstallSource::MacApp
            } else {
                InstallSource::Unknown
            }
        }
        Platform::Other => InstallSource::Unknown,
    }
}

/// `<anything>/delupad.app/bin/delu-pad`: where `install.sh` puts the program.
fn is_linux_installer_path(exe: &Path) -> bool {
    let bin = exe.parent();
    let app = bin.and_then(Path::parent);
    bin.and_then(Path::file_name) == Some("bin".as_ref())
        && app.and_then(Path::file_name) == Some("delupad.app".as_ref())
}

/// `<anything>.app/Contents/MacOS/<program>`: a program running from a Mac app bundle.
fn is_mac_bundle_path(exe: &Path) -> bool {
    let macos = exe.parent();
    let contents = macos.and_then(Path::parent);
    let app = contents.and_then(Path::parent);
    macos.and_then(Path::file_name) == Some("MacOS".as_ref())
        && contents.and_then(Path::file_name) == Some("Contents".as_ref())
        && app.and_then(Path::extension) == Some("app".as_ref())
}

/// The update step for this copy, in the words About shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UpdateStep {
    /// One plain sentence.
    pub line: &'static str,
    /// The command to copy, when the step is one.
    pub command: Option<&'static str>,
}

/// What About tells a person who runs this copy; `None` when the source is unknown.
pub(crate) fn update_step(source: InstallSource) -> Option<UpdateStep> {
    use crate::settings::tr;
    let step = |line, command| Some(UpdateStep { line, command });
    match source {
        InstallSource::Flatpak => step(
            tr("Update with flatpak update", "Update with flatpak update"),
            Some("flatpak update"),
        ),
        InstallSource::AppImage => step(
            tr(
                "Update by downloading the new AppImage from the download page.",
                "Update by downloading the new AppImage from the download page.",
            ),
            None,
        ),
        InstallSource::LinuxInstaller => step(
            tr(
                "Quit Delupad, then run the install command again to update.",
                "Quit Delupad, then run the install command again to update.",
            ),
            Some(INSTALL_COMMAND),
        ),
        InstallSource::MacApp => step(
            tr(
                "Quit Delupad, then run the install command again, or download the new .dmg.",
                "Quit Delupad, then run the install command again, or download the new .dmg.",
            ),
            Some(INSTALL_COMMAND),
        ),
        InstallSource::Unknown => None,
    }
}

/// Which way this running copy was installed: read once, since neither the environment nor the
/// program's path changes while it runs. The web build has no environment or path to read, so its
/// probe says nothing and [`detect`] answers `Unknown`: no line there. One path on every target.
pub(crate) fn here() -> InstallSource {
    #[cfg(all(test, not(target_family = "wasm")))]
    if let Some(forced) = TEST_SOURCE.with(std::cell::Cell::get) {
        return forced;
    }
    static HERE: std::sync::OnceLock<InstallSource> = std::sync::OnceLock::new();
    *HERE.get_or_init(read_here)
}

fn read_here() -> InstallSource {
    let env = read_environment();
    detect(&Probe {
        platform: if cfg!(target_os = "linux") {
            Platform::Linux
        } else if cfg!(target_os = "macos") {
            Platform::Macos
        } else {
            Platform::Other
        },
        flatpak_id: env.flatpak_id,
        flatpak_info: env.flatpak_info,
        appimage: env.appimage,
        exe: env.exe.as_deref(),
    })
}

/// What the environment and the file system said, owned.
#[derive(Default)]
struct Environment {
    flatpak_id: bool,
    flatpak_info: bool,
    appimage: bool,
    exe: Option<std::path::PathBuf>,
}

#[cfg(not(target_family = "wasm"))]
fn read_environment() -> Environment {
    Environment {
        flatpak_id: std::env::var_os("FLATPAK_ID").is_some(),
        flatpak_info: Path::new("/.flatpak-info").exists(),
        appimage: std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty()),
        exe: std::env::current_exe().ok(),
    }
}

#[cfg(target_family = "wasm")]
fn read_environment() -> Environment {
    Environment::default()
}

#[cfg(all(test, not(target_family = "wasm")))]
thread_local! {
    static TEST_SOURCE: std::cell::Cell<Option<InstallSource>> = const { std::cell::Cell::new(None) };
}

/// Tests and pictures: pretend this copy came the given way (`None` reads the real one).
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) fn set_for_test(source: Option<InstallSource>) {
    TEST_SOURCE.with(|s| s.set(source));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn probe(platform: Platform) -> Probe<'static> {
        Probe {
            platform,
            flatpak_id: false,
            flatpak_info: false,
            appimage: false,
            exe: None,
        }
    }

    fn at<'a>(platform: Platform, exe: &'a Path) -> Probe<'a> {
        Probe {
            exe: Some(exe),
            ..probe(platform)
        }
    }

    #[test]
    fn a_flatpak_is_known_by_its_id_or_its_info_file() {
        let id = Probe {
            flatpak_id: true,
            ..probe(Platform::Linux)
        };
        let info = Probe {
            flatpak_info: true,
            ..probe(Platform::Linux)
        };
        assert_eq!(detect(&id), InstallSource::Flatpak);
        assert_eq!(detect(&info), InstallSource::Flatpak);
        let step = update_step(InstallSource::Flatpak).expect("a step");
        assert_eq!(step.line, "Update with flatpak update");
        assert_eq!(step.command, Some("flatpak update"));
    }

    #[test]
    fn an_appimage_is_known_by_its_variable_and_gets_no_command() {
        let p = Probe {
            appimage: true,
            ..probe(Platform::Linux)
        };
        assert_eq!(detect(&p), InstallSource::AppImage);
        let step = update_step(InstallSource::AppImage).expect("a step");
        assert!(step.line.contains("AppImage") && step.line.contains("download page"));
        assert_eq!(step.command, None, "a download is not a command");
    }

    #[test]
    fn the_linux_installer_is_known_by_its_folder() {
        for exe in [
            "/home/ada/.local/delupad.app/bin/delu-pad",
            "/opt/test dest/delupad.app/bin/delu-pad",
        ] {
            let exe = PathBuf::from(exe);
            assert_eq!(
                detect(&at(Platform::Linux, &exe)),
                InstallSource::LinuxInstaller,
                "{exe:?}"
            );
        }
        let step = update_step(InstallSource::LinuxInstaller).expect("a step");
        assert_eq!(step.command, Some(INSTALL_COMMAND));
        assert!(
            INSTALL_COMMAND.starts_with("curl -fsSL https://") && !INSTALL_COMMAND.contains('\n'),
            "the host file holds one bare host name: {INSTALL_COMMAND:?}"
        );
        assert!(
            INSTALL_COMMAND.ends_with("/install.sh | sh"),
            "the same line install.sh's header gives"
        );
    }

    #[test]
    fn the_flatpak_and_appimage_marks_beat_the_path() {
        let exe = PathBuf::from("/home/ada/.local/delupad.app/bin/delu-pad");
        let flatpak = Probe {
            flatpak_id: true,
            ..at(Platform::Linux, &exe)
        };
        let appimage = Probe {
            appimage: true,
            ..at(Platform::Linux, &exe)
        };
        assert_eq!(detect(&flatpak), InstallSource::Flatpak);
        assert_eq!(detect(&appimage), InstallSource::AppImage);
    }

    #[test]
    fn a_mac_app_bundle_shows_the_command_and_the_dmg() {
        let exe = PathBuf::from("/Applications/Delupad.app/Contents/MacOS/delu-pad");
        assert_eq!(detect(&at(Platform::Macos, &exe)), InstallSource::MacApp);
        let step = update_step(InstallSource::MacApp).expect("a step");
        assert_eq!(step.command, Some(INSTALL_COMMAND));
        assert!(
            step.line.contains("install command") && step.line.contains(".dmg"),
            "both ways are named: {}",
            step.line
        );
    }

    #[test]
    fn a_build_that_matches_nothing_shows_nothing() {
        let dev = PathBuf::from("/home/ada/delu-pad/target/debug/delu-pad");
        let tarball = PathBuf::from("/home/ada/Downloads/delupad-0.3.0-linux/bin/delu-pad");
        let folder_only = PathBuf::from("/home/ada/delupad.app/delu-pad");
        assert_eq!(detect(&at(Platform::Linux, &dev)), InstallSource::Unknown);
        assert_eq!(
            detect(&at(Platform::Linux, &tarball)),
            InstallSource::Unknown
        );
        assert_eq!(
            detect(&at(Platform::Linux, &folder_only)),
            InstallSource::Unknown
        );
        assert_eq!(detect(&at(Platform::Macos, &dev)), InstallSource::Unknown);
        assert_eq!(detect(&probe(Platform::Linux)), InstallSource::Unknown);
        assert_eq!(detect(&probe(Platform::Macos)), InstallSource::Unknown);
        assert_eq!(update_step(InstallSource::Unknown), None);
    }

    #[test]
    fn other_systems_and_the_web_show_nothing_whatever_the_environment_says() {
        let exe = PathBuf::from("/Applications/Delupad.app/Contents/MacOS/delu-pad");
        let p = Probe {
            flatpak_id: true,
            appimage: true,
            ..at(Platform::Other, &exe)
        };
        assert_eq!(detect(&p), InstallSource::Unknown);
        // A Linux path does not make a Mac a Linux install, and the reverse.
        let linux = PathBuf::from("/home/ada/.local/delupad.app/bin/delu-pad");
        assert_eq!(detect(&at(Platform::Macos, &linux)), InstallSource::Unknown);
        assert_eq!(detect(&at(Platform::Linux, &exe)), InstallSource::Unknown);
        let mac_env = Probe {
            flatpak_id: true,
            appimage: true,
            ..probe(Platform::Macos)
        };
        assert_eq!(detect(&mac_env), InstallSource::Unknown);
    }

    #[test]
    fn every_line_is_plain_text() {
        for source in [
            InstallSource::Flatpak,
            InstallSource::AppImage,
            InstallSource::LinuxInstaller,
            InstallSource::MacApp,
        ] {
            let step = update_step(source).expect("a step");
            assert!(step.line.starts_with(|c: char| c.is_uppercase()));
            assert!(!step.line.contains('\u{2014}'), "no em dash");
        }
    }
}
