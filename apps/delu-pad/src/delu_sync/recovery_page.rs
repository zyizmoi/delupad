//! The recovery page: the server's address, the Library ID and the recovery
//! key, which together open the synced copy (docs/spec/sync-settings.md,
//! slice 4). The saved file and the printed page are written from one
//! [`Page`]; [`read`] takes them back from a paste.

use delu_crypt::{RecoveryKey, VaultId};

use super::setup_ui::in_fours;

const SERVER: &str = "Server address:";
const LIBRARY: &str = "Library ID:";
const KEY: &str = "Recovery key:";

/// Said under the three lines of the file and the print. It holds none of the
/// three labels, so [`read`] never takes a value from it.
const WARNING: &str = "Anyone who has all three can read your notes, sign out your devices and delete the synced copy. Keep this page away from your devices. If a device is stolen, open Settings \u{203a} Sync and choose Remove, or Use key if you have no other device. If you lose every device and this page, the synced copy can't be opened again. The notes on your devices stay as they are. Delupad keeps no copy of the key.";

/// A paste that holds none of the three.
pub(super) const NOT_A_PAGE: &str =
    "That is not a recovery page. Paste the whole text of your recovery file.";
pub(super) const WRONG_SERVER: &str =
    "The server address doesn\u{2019}t read right. It starts with https://.";
pub(super) const WRONG_LIBRARY: &str =
    "The Library ID doesn\u{2019}t read right. Check it against your page.";
pub(super) const MISTYPED_KEY: &str = "That key has a typing mistake. Check it against your page.";

/// What goes on the page. No `Debug`: it holds the key.
pub(super) struct Page<'a> {
    pub(super) server: &'a str,
    pub(super) library: &'a str,
    pub(super) key: &'a str,
}

impl Page<'_> {
    fn lines(&self) -> [(&'static str, String); 3] {
        [
            (SERVER, self.server.to_owned()),
            (LIBRARY, in_fours(self.library)),
            (KEY, self.key.to_owned()),
        ]
    }

    /// The text of the saved file.
    pub(super) fn file(&self) -> String {
        let [server, library, key] = self
            .lines()
            .map(|(label, value)| format!("{label} {value}"));
        format!("Delupad recovery page\n\n{server}\n{library}\n{key}\n\n{WARNING}\n")
    }

    /// The printed page.
    pub(super) fn html(&self) -> String {
        let lines: String = self
            .lines()
            .iter()
            .map(|(label, value)| {
                format!(
                    "<p><b>{label}</b><br><span style=\"font-family: monospace; font-size: 18px;\">{}</span></p>",
                    escaped(value)
                )
            })
            .collect();
        format!(
            "<html><body style=\"font-family: sans-serif; padding: 40px;\"><h1>Delupad recovery page</h1>{lines}<p>{}</p></body></html>",
            escaped(WARNING)
        )
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Why a part of a paste is not there to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    Missing,
    Wrong,
}

/// A key as a paste had it, which does not read: shown in its box, to be
/// compared with the page, and nowhere else.
#[derive(PartialEq, Eq)]
pub(super) struct Mistyped(pub(super) String);

impl std::fmt::Debug for Mistyped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Mistyped")
    }
}

/// What a paste gave, part by part. The key's `Debug` shows none of it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Pasted {
    pub(super) mistyped: Option<Mistyped>,
    pub(super) server: Result<String, Fault>,
    pub(super) library: Result<VaultId, Fault>,
    pub(super) key: Result<RecoveryKey, Fault>,
}

impl Pasted {
    /// What is wrong with the paste: the parts by name, never what they hold.
    /// What the device already knows, the server or the library, is not
    /// wanted of the paste.
    pub(super) fn says(&self, server: bool, library: bool) -> Option<String> {
        let parts = [
            (
                "server address",
                server.then(|| self.server.as_ref().err()).flatten(),
                WRONG_SERVER,
            ),
            (
                "Library ID",
                library.then(|| self.library.as_ref().err()).flatten(),
                WRONG_LIBRARY,
            ),
            ("recovery key", self.key.as_ref().err(), MISTYPED_KEY),
        ];
        let missing: Vec<&str> = parts
            .iter()
            .filter(|(_, fault, _)| *fault == Some(&Fault::Missing))
            .map(|(name, ..)| *name)
            .collect();
        let mut says = Vec::new();
        if !missing.is_empty() {
            let them = if missing.len() == 1 { "it" } else { "them" };
            says.push(format!(
                "The paste has no {}. Type {them} below.",
                missing.join(" and no ")
            ));
        }
        says.extend(
            parts
                .iter()
                .filter(|(_, fault, _)| *fault == Some(&Fault::Wrong))
                .map(|(.., wrong)| (*wrong).to_owned()),
        );
        (!says.is_empty()).then(|| says.join(" "))
    }
}

/// Whether `text` is a page, or lines off one, rather than one value.
pub(super) fn has_labels(text: &str) -> bool {
    [SERVER, LIBRARY, KEY].iter().any(|l| text.contains(l))
}

/// Whether `text` holds a recovery key, or lines off the page that has one.
/// No such text is ever saved, whatever box it was put in.
pub(super) fn holds_a_key(text: &str) -> bool {
    if has_labels(text) {
        return true;
    }
    // The key's 28 characters as neighbouring words: grouped, spaced or whole.
    let words: Vec<&str> = text
        .split(|c: char| c == '-' || c.is_whitespace())
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .collect();
    (0..words.len()).any(|from| {
        let mut run = String::new();
        for word in words.iter().skip(from) {
            run.push_str(word);
            if run.len() >= 28 {
                break;
            }
        }
        RecoveryKey::parse(&run).is_ok()
    })
}

/// What follows `label`, up to the next label or the end of its line, or the
/// next line when nothing follows it on its own (text copied off a print). A
/// box of one line turns a paste's line breaks into spaces.
fn after<'a>(text: &'a str, label: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(label)?;
    let end = [SERVER, LIBRARY, KEY]
        .iter()
        .filter_map(|l| rest.find(l))
        .min()
        .unwrap_or(rest.len());
    let mut lines = rest.get(..end)?.lines().map(str::trim);
    match lines.next() {
        Some("") => lines.next().or(Some("")),
        line => line.or(Some("")),
    }
}

/// The first words of `value` that have `length` letters and digits between
/// them: an ID or a key, whatever it is written in, without what follows it.
fn words_up_to(value: &str, length: usize) -> String {
    let mut out = String::new();
    let mut have = 0;
    for word in value.split_whitespace() {
        if have >= length {
            break;
        }
        have += word.chars().filter(|c| *c != '-').count();
        out.push_str(word);
    }
    out
}

/// Reads a paste of the page, or of an older file that held the key alone.
/// `None` when it holds none of the three.
pub(super) fn read(text: &str) -> Option<Pasted> {
    // A paste cut inside the address line leaves a shorter address that still
    // reads: it is taken only where the paste goes on past it.
    let goes_on = text
        .split_once(SERVER)
        .is_some_and(|(_, rest)| rest.trim_start().contains(char::is_whitespace));
    let server = match after(text, SERVER).map(|v| v.split_whitespace().next()) {
        Some(Some(word)) if goes_on => delu_sync::qr::validate_server_origin(word)
            .map(|()| word.to_owned())
            .map_err(|_| Fault::Wrong),
        _ => Err(Fault::Missing),
    };
    let library = match after(text, LIBRARY).map(|v| words_up_to(v, 26)) {
        Some(id) if !id.is_empty() => super::dsync::parse_vault_id(&id).map_err(|_| Fault::Wrong),
        _ => Err(Fault::Missing),
    };
    let mut mistyped = None;
    let key = match after(text, KEY).map(|v| words_up_to(v, 28)) {
        Some(key) if !key.is_empty() => RecoveryKey::parse(&key).map_err(|_| {
            mistyped = Some(Mistyped(key));
            Fault::Wrong
        }),
        Some(_) => Err(Fault::Missing),
        // The older file, or the key alone: a word of its own.
        None => RecoveryKey::parse(text)
            .ok()
            .or_else(|| {
                text.split_whitespace()
                    .find_map(|word| RecoveryKey::parse(word).ok())
            })
            .ok_or_else(|| {
                // Grouped as a key is, so one was meant.
                let meant = text
                    .split_whitespace()
                    .find(|w| w.matches('-').count() == 6);
                mistyped = meant.map(|w| Mistyped(w.to_owned()));
                if meant.is_some() {
                    Fault::Wrong
                } else {
                    Fault::Missing
                }
            }),
    };
    if !has_labels(text) && key == Err(Fault::Missing) {
        return None;
    }
    Some(Pasted {
        mistyped,
        server,
        library,
        key,
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const KEY_BYTES: [u8; 16] = [7; 16];

    fn key() -> String {
        RecoveryKey::from_bytes(KEY_BYTES).to_string()
    }

    fn page(server: &str, library: VaultId, key: &str) -> String {
        Page {
            server,
            library: &library.to_string(),
            key,
        }
        .file()
    }

    proptest! {
        /// What is saved is read back, as copied and as a box of one line
        /// holds it.
        #[test]
        fn a_saved_page_reads_back_whole(
            host in "[a-z]{1,12}",
            port in proptest::option::of(1u16..),
            library in any::<[u8; 16]>(),
            key in any::<[u8; 16]>(),
        ) {
            let port = port.map_or_else(String::new, |p| format!(":{p}"));
            let server = format!("https://{host}.example{port}");
            let library = VaultId::from_bytes(library);
            let key = RecoveryKey::from_bytes(key);
            let file = page(&server, library, &key.to_string());
            for text in [file.clone(), file.replace('\n', " "), file.replace('\n', "\r\n")] {
                let pasted = read(&text).expect("a page");
                prop_assert_eq!(&pasted.server, &Ok(server.clone()));
                prop_assert_eq!(&pasted.library, &Ok(library));
                prop_assert_eq!(&pasted.key, &Ok(key.clone()));
                prop_assert_eq!(pasted.says(true, true), None);
            }
        }

        /// Whatever is pasted, nothing that is said or logged holds the key.
        #[test]
        fn what_is_said_of_a_paste_never_holds_the_key(
            cut in 0usize..400,
            junk in "[ -~\n]{0,20}",
        ) {
            let mut text = page("https://sync.example", VaultId::from_bytes([1; 16]), &key());
            let at = cut.min(text.len());
            if text.is_char_boundary(at) {
                text.insert_str(at, &junk);
            }
            if let Some(pasted) = read(&text) {
                let said = format!("{:?} {:?}", pasted.says(true, true), pasted);
                prop_assert!(!said.contains(&key()), "{said}");
                prop_assert!(!said.contains(&key().replace('-', "")), "{said}");
            }
        }
    }

    /// The file this app saved before held the key alone.
    #[test]
    fn an_older_file_gives_the_key_and_says_what_it_lacks() {
        let file = format!(
            "Delu Sync recovery key\n\n{}\n\nKeep this key somewhere safe. If you lose every device and this key, the synced copy can't be opened again. Your files on each device are not affected. Delupad does not keep a copy of this key.\n",
            key()
        );
        for text in [file.clone(), file.replace('\n', " "), key()] {
            let pasted = read(&text).expect("a key");
            assert_eq!(pasted.key, Ok(RecoveryKey::from_bytes(KEY_BYTES)));
            assert_eq!(
                pasted.says(true, true).as_deref(),
                Some("The paste has no server address and no Library ID. Type them below.")
            );
            assert_eq!(pasted.says(false, false), None);
            // In another library folder the server is known, the ID is not.
            assert_eq!(
                pasted.says(false, true).as_deref(),
                Some("The paste has no Library ID. Type it below.")
            );
        }
    }

    #[test]
    fn each_wrong_part_is_named() {
        let library = VaultId::from_bytes([1; 16]);
        let good = page("https://sync.example", library, &key());
        assert_eq!(read("shopping list"), None);
        let said = |text: String| {
            read(&text)
                .expect("a page")
                .says(true, true)
                .expect("a fault")
        };
        assert_eq!(said(good.replace("https://", "ftp://")), WRONG_SERVER);
        let fours = in_fours(&library.to_string());
        assert_eq!(said(good.replace(&fours, &fours[..10])), WRONG_LIBRARY);
        assert_eq!(said(good.replace(&key(), &key()[..20])), MISTYPED_KEY);
        let wrong = read(&good.replace(&key(), &key()[..20])).expect("a page");
        assert_eq!(wrong.mistyped, Some(Mistyped(key()[..20].to_owned())));
        assert!(!format!("{wrong:?}").contains(&key()[..20]));
        assert_eq!(
            said(good.replace(&key(), "")),
            "The paste has no recovery key. Type it below."
        );
    }

    proptest! {
        /// However a key sits in a box, the text counts as holding it.
        #[test]
        fn a_key_is_seen_in_any_text(
            bytes in any::<[u8; 16]>(),
            before in "([a-zA-Z]{1,8} ){0,3}",
            after in "( [a-zA-Z.]{1,8}){0,3}",
        ) {
            let key = RecoveryKey::from_bytes(bytes).to_string();
            for key in [
                key.clone(),
                key.to_lowercase(),
                key.replace('-', ""),
                key.replace('-', " "),
                format!("\"{key}\"."),
            ] {
                let text = format!("{before}{key}{after}");
                prop_assert!(holds_a_key(&text), "{text}");
            }
        }
    }

    #[test]
    fn what_a_box_usually_holds_is_not_a_key() {
        for text in [
            "",
            "My laptop",
            "https://sync.example.com:8443",
            "git@github.com:you/notes.git",
            "https://github.com/you/my-long-notes-repository-name.git",
            "ghp_example7e42F292c6912E7710c838347Ae17",
            "01J8Z3M5-KQ7R-9TVB-2C4D-6F8G0H1J3K5M",
        ] {
            assert!(!holds_a_key(text), "{text}");
        }
        assert!(holds_a_key(&page(
            "https://sync.example",
            VaultId::from_bytes([1; 16]),
            "cut short"
        )));
    }

    #[test]
    fn an_address_cut_short_is_not_taken() {
        let file = page(
            "https://sync.example.com",
            VaultId::from_bytes([1; 16]),
            &key(),
        );
        let cut = file.find(".com").expect("the address");
        let pasted = read(&file[..cut]).expect("a page");
        assert_eq!(pasted.server, Err(Fault::Missing));
    }

    #[test]
    fn the_print_escapes_what_it_is_given() {
        let html = Page {
            server: "https://<b>&",
            library: "ABCD",
            key: "KEY",
        }
        .html();
        assert!(html.contains("https://&lt;b&gt;&amp;"), "{html}");
    }
}
