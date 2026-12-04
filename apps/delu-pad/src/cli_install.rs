//! "Command-line tool" in Settings (macOS): the `delu` tool is shipped inside the app bundle,
//! signed without the App Sandbox so it runs from Terminal (docs/architecture/SANDBOX.md). The
//! sandboxed app cannot link it into `/usr/local/bin` itself, so it copies the one command that
//! does, for the user to paste. Zed does the same job with its `cli` binary in the bundle and an
//! "Install CLI" action that links it to `/usr/local/bin/zed` (upstream zed-industries/zed:
//! `crates/cli` and `crates/install_cli`; neither is in the vendored tree). Zed is not
//! sandboxed, so it makes the link itself; here the sandbox forbids that, hence the copied command.

use std::path::{Path, PathBuf};

/// The `delu` tool next to the running executable (`Delu Pad.app/Contents/MacOS/delu`), if this
/// run is from a package that has one.
pub(crate) fn bundled_cli() -> Option<PathBuf> {
    // Only the macOS package ships one (the browser has no executable to ask for).
    if !cfg!(target_os = "macos") {
        return None;
    }
    let cli = std::env::current_exe().ok()?.parent()?.join("delu");
    cli.is_file().then_some(cli)
}

/// The shell command that links `cli` as `delu` in `/usr/local/bin` (made if missing, which
/// needs the user's password, so it starts with `sudo`).
pub(crate) fn install_command(cli: &Path) -> String {
    let quoted = format!("'{}'", cli.to_string_lossy().replace('\'', "'\\''"));
    format!("sudo mkdir -p /usr/local/bin && sudo ln -sf {quoted} /usr/local/bin/delu")
}

impl crate::app::Workspace {
    /// The "Command-line tool" group of Settings: only in a package that carries the tool.
    pub(crate) fn cli_group(&self, cx: &mut gpui::Context<Self>) -> Option<gpui::AnyElement> {
        use gpui::{
            IntoElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _, div,
        };
        let cli = bundled_cli()?;
        let item = crate::design::Item::new("Command-line tool")
            .description(Some(
                "Use `delu` from Terminal to read, search and script your notes. This copies one command to paste there; it links the tool inside this app as /usr/local/bin/delu and asks for your password. The tool runs outside the sandbox, so it can read the folders you listed, as you."
                    ,
            ))
            .child(crate::settings::button("cli-install", "Copy install command").on_click(
                cx.listener(move |w, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(install_command(&cli)));
                    w.show_toast("Command copied: paste it in Terminal", cx);
                }),
            ));
        Some(
            crate::settings::group(
                "group-cli",
                Some("Command line"),
                vec![div().w_full().child(item).into_any_element()],
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_quotes_the_path_for_the_shell() {
        let c = install_command(Path::new("/Applications/Delu Pad.app/Contents/MacOS/delu"));
        assert_eq!(
            c,
            "sudo mkdir -p /usr/local/bin && sudo ln -sf '/Applications/Delu Pad.app/Contents/MacOS/delu' /usr/local/bin/delu"
        );
        assert!(install_command(Path::new("/a/it's/delu")).contains("'/a/it'\\''s/delu'"));
    }
}
