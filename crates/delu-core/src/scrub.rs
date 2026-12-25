//! Takes a writer's names and words out of a log line.
//!
//! The app's log stays on the device, but people attach it to bug reports. [`scrub_log`] is what
//! every log writer of the app runs a message through. What a developer needs stays: what failed,
//! the kind of error, ids and file extensions.
//!
//! It works on the shape of the text, so it errs towards taking out too much:
//!
//! - quoted text and web addresses go;
//! - an absolute path goes, up to its last file extension, or else up to the end of the line
//!   (an error tail such as `: Permission denied (os error 13)` stays);
//! - a relative path or a file name may hold spaces and colons, so it goes together with all the
//!   text before it, except the app's own fixed phrases ([`LEADS`], [`NAME_FOLLOWS`]).
//!
//! A bare name with no slash and no extension cannot be told from any other word. A message of the
//! app that holds one is listed in [`NAME_FOLLOWS`], or leaves the name out.

/// What a removed file or folder name reads as.
const NAME: &str = "<name>";

/// The app's own words that stand before a path or file name. Only these fixed words are ever kept
/// from the text before a relative name, so a missing entry costs a developer words, not a writer
/// their privacy.
const LEADS: &[&str] = &[
    "Moving a note failed: ",
    "Renaming failed: ",
    "Renaming the file after its title failed: ",
    "Could not preserve unsaved note: ",
    "Could not make the quick note folder: ",
    "Delu local keeping failed: ",
    "Delu comments failed: ",
    "Delu saving a card action failed: ",
    "Delu Sync failed: ",
    "Delu Sync preview failed: ",
    "Delu Sync restore failed: ",
    "Delu Sync, missing on the server: ",
    "Sync failed: ",
    "[delu-sync] ",
    "no Delu library at this folder: applying the change to ",
    "pre-sync snapshot refused: ",
    "clash snapshot failed for ",
    "clash snapshot incomplete for ",
    "clash snapshot skipped (store locked): ",
    "clash snapshot skipped (no note id yet): ",
    "clash pair record failed for ",
    "couldn't open the library store for ",
    "couldn't save a backup copy of ",
    "could not save ",
    "the library store is locked for ",
    "the content of ",
    "blob content hash mismatch for ",
    "the quote is not in note ",
    "Could not update the links in a note (",
    "Comments of a moved note (",
    "Moved to the other folder, but the original file could not be removed (",
    "note is not open: ",
    "no such note: ",
    "not valid UTF-8: ",
    "invalid note path ",
    "already exists: ",
    "not found: ",
    "changed since it was read: ",
    "i/o error: ",
    "reading ",
    "replacing ",
    "Could not read ",
    "reader: press sent nothing: ",
    "reader: press refused: ",
    "script fonts: ",
];

/// The app's own words that are followed by a name, which may be a bare one: what comes after them
/// goes even with no slash or extension to show it is a name.
const NAME_FOLLOWS: &[&str] = &[
    "A file with this name is already there: ",
    "A file with this name is already in the folder: ",
    "Could not create folder ",
    "Could not write ",
    "Could not find the file to import: ",
    "已存在同名文件：",
    "无法读取文档 ",
    "无法读取 ",
];

/// Fixed words that may follow a path, so they stay when the path has no extension.
const SAYS: &[&str] = &[
    " is not downloaded from iCloud",
    " is not embedded",
    " is no longer offered",
    " runs online",
    " is still only in iCloud",
    " cannot be reached",
    " could not be read",
    " could not be opened",
    " does not parse",
    " is not a folder",
    " is not empty",
    " is missing",
    " to history before sync",
    " exists",
    ": not found",
    ": refused",
];

/// The app's own files. Their names say which part failed and are the same for every writer.
const OWN_FILES: &[&str] = &[
    "clash-pairs.jsonl",
    "delu-pad.log",
    "device.json",
    "folders.json",
    "format.json",
    "graph.json",
    "index.json",
    "library.json",
    "migration.json",
    "move-journal.json",
    "preferences.json",
    "relations.jsonl",
    "rename-journal.json",
    "settings.json",
    "share.json",
    "shortcuts.json",
    "usage.jsonl",
];

/// Extensions of the files a library or a sync can hold.
const EXTENSIONS: &[&str] = &[
    "bak", "bmp", "canvas", "css", "csv", "docx", "gif", "heic", "htm", "html", "jpeg", "jpg",
    "json", "jsonl", "lock", "m4a", "markdown", "md", "mov", "mp3", "mp4", "otf", "partial", "pdf",
    "pin", "png", "svg", "tmp", "toml", "ttf", "txt", "wav", "webp", "xml", "yaml", "yml", "zip",
];

/// The folders an absolute path on a writer's computer or phone starts in. A path from anywhere
/// else is treated like a relative one, which takes out more.
///
/// Written without slashes: in the built app the names lie end to end, where `Users/data/` reads as
/// a folder of the build machine (`cargo xtask guard build-paths`).
const ROOTS: &[&str] = &[
    "Applications",
    "Users",
    "Volumes",
    "data",
    "home",
    "media",
    "mnt",
    "private",
    "root",
    "run",
    "sdcard",
    "storage",
    "system",
    "tmp",
    "var",
];

/// Words with a slash that are not paths.
const SLASH_WORDS: &[&str] = &["i/o", "I/O", "and/or", "TLS/SSL", "n/a", "N/A"];

/// The message as it may be written to a log: see the [module](self) for what goes.
///
/// ```
/// use delu_core::scrub_log;
///
/// assert_eq!(
///     scrub_log("reading /home/ada/Notes/My plan.md: Permission denied (os error 13)"),
///     "reading <name>.md: Permission denied (os error 13)",
/// );
/// assert_eq!(scrub_log("no such block: 4f2a"), "no such block: 4f2a");
/// ```
#[must_use]
pub fn scrub_log(message: &str) -> String {
    let lines: Vec<String> = message.split('\n').map(scrub_line).collect();
    lines.join("\n")
}

fn scrub_line(line: &str) -> String {
    let line = without_addresses(&without_quotes(line));
    let mut out = String::with_capacity(line.len());
    let mut rest = line.as_str();
    loop {
        // The app's own words at the start of what is left.
        let mut at = 0;
        let mut name_follows = false;
        while let Some((lead, follows)) = lead_of(&rest[at..]) {
            at += lead.len();
            name_follows |= follows;
        }
        let (kept, body) = rest.split_at(at);
        out.push_str(kept);
        let marker = first_marker(body);
        let start = match marker {
            Some((pos, true)) if !name_follows => pos,
            Some(_) => 0,
            None if name_follows && !body.is_empty() => 0,
            None => {
                out.push_str(body);
                return out;
            }
        };
        out.push_str(&body[..start]);
        let found = &body[start..];
        let end = name_end(found);
        out.push_str(&stand_in(&found[..end]));
        rest = &found[end..];
        if rest.is_empty() {
            return out;
        }
    }
}

/// The fixed phrase `text` starts with, and whether a name follows it.
fn lead_of(text: &str) -> Option<(&'static str, bool)> {
    let find = |list: &'static [&'static str]| list.iter().find(|l| text.starts_with(**l)).copied();
    find(NAME_FOLLOWS)
        .map(|l| (l, true))
        .or_else(|| find(LEADS).map(|l| (l, false)))
}

/// Where the first path or file name shows itself, and whether it is an absolute path (which
/// starts right there, so the words before it can stay).
fn first_marker(text: &str) -> Option<(usize, bool)> {
    let extension = text
        .char_indices()
        .find_map(|(i, c)| (c == '.' && extension_at(text, i).is_some()).then_some((i, false)));
    let slash = text.char_indices().find_map(|(i, c)| {
        if c != '/' && c != '\\' {
            return None;
        }
        // `/Users/…`, `~/…`, `C:\…`. Any other slash may sit inside a folder's name.
        if let Some(head) = text[..i].strip_suffix('~').or_else(|| drive(&text[..i])) {
            return Some((head.len(), true));
        }
        let opens = text[..i]
            .chars()
            .next_back()
            .is_none_or(|b| b.is_whitespace() || "(=".contains(b));
        let root = text[i + 1..].split_once('/').map(|(first, _)| first);
        if opens && root.is_some_and(|r| ROOTS.contains(&r)) {
            return Some((i, true));
        }
        (!in_slash_word(text, i)).then_some((i, false))
    });
    [extension, slash]
        .into_iter()
        .flatten()
        .min_by_key(|(at, _)| *at)
}

/// `text` without the drive letter and colon it ends with.
fn drive(text: &str) -> Option<&str> {
    let head = text.strip_suffix(':')?;
    let letter = head.chars().next_back()?;
    let head = &head[..head.len() - letter.len_utf8()];
    (letter.is_ascii_alphabetic() && !head.ends_with(char::is_alphanumeric)).then_some(head)
}

fn in_slash_word(text: &str, slash: usize) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '/';
    let from = text[..slash]
        .char_indices()
        .rev()
        .take_while(|(_, c)| word(*c))
        .last()
        .map_or(slash, |(i, _)| i);
    let to = text[slash..]
        .char_indices()
        .find(|(_, c)| !word(*c))
        .map_or(text.len(), |(i, _)| slash + i);
    SLASH_WORDS.contains(&&text[from..to])
}

/// The length of the known extension whose dot is at `dot`, when a name can end there.
fn extension_at(text: &str, dot: usize) -> Option<usize> {
    // A dot that starts a word is a hidden file or folder (`.delu`), not an extension.
    if text[..dot]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || c == '/')
    {
        return None;
    }
    let tail = &text[dot + 1..];
    let len = tail
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(tail.len());
    if !EXTENSIONS
        .iter()
        .any(|e| e.eq_ignore_ascii_case(&tail[..len]))
    {
        return None;
    }
    let after = &tail[len..];
    let ends = after.is_empty()
        || after.starts_with([':', ')', ']', ',', ';', '"', '\'', '：', '（'])
        || [
            " (",
            " is ",
            " was ",
            " cannot ",
            " could not ",
            " does not ",
            " exists",
            " to ",
        ]
        .iter()
        .any(|w| after.starts_with(w));
    ends.then_some(len)
}

/// Where the name that starts `text` ends.
fn name_end(text: &str) -> usize {
    let last_extension = text
        .char_indices()
        .rev()
        .filter(|(_, c)| *c == '.')
        .find_map(|(i, _)| extension_at(text, i).map(|len| i + 1 + len));
    if let Some(end) = last_extension {
        return end;
    }
    // No extension: a folder. It runs to the end of the line, less an error tail.
    let mut end = text.len();
    if let Some(os) = text.rfind("(os error ")
        && let Some(colon) = text[..os].rfind(": ").filter(|at| *at > 0)
    {
        end = colon;
    }
    SAYS.iter()
        .filter_map(|s| text[..end].rfind(s).filter(|at| *at > 0))
        .fold(end, usize::min)
}

/// What stands where a name was: the extension stays, and one of the app's own files stays whole.
fn stand_in(found: &str) -> String {
    let base = found.rsplit(['/', '\\']).next().unwrap_or(found);
    if OWN_FILES.contains(&base) {
        return if base == found {
            base.to_owned()
        } else {
            format!("<path>/{base}")
        };
    }
    match base.rfind('.').and_then(|dot| {
        let len = extension_at(base, dot)?;
        (dot + 1 + len == base.len()).then(|| &base[dot..])
    }) {
        Some(extension) => format!("{NAME}{extension}"),
        None => NAME.to_owned(),
    }
}

/// Quoted text is a `Debug` value or what a parser met: either can be words from a note.
fn without_quotes(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some((open, quote)) = rest
        .char_indices()
        .find(|(_, c)| matches!(c, '"' | '“' | '`'))
    {
        let close = if quote == '“' { '”' } else { quote };
        let inner = &rest[open + quote.len_utf8()..];
        let mut escaped = false;
        let end = inner.char_indices().find_map(|(i, c)| {
            if escaped {
                escaped = false;
                return None;
            }
            escaped = c == '\\';
            (c == close).then_some(i)
        });
        let Some(end) = end else { break };
        out.push_str(&rest[..open]);
        out.push(quote);
        out.push('…');
        let held = &inner[..end];
        if let Some(dot) = held.rfind('.')
            && extension_at(held, dot).is_some_and(|len| dot + 1 + len == held.len())
        {
            out.push_str(&held[dot..]);
        }
        out.push(close);
        rest = &inner[end + close.len_utf8()..];
    }
    out.push_str(rest);
    out
}

/// A web address keeps its host; a link of the app, a file or anything else keeps its scheme.
fn without_addresses(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let scheme_from = rest[..at]
            .rfind(|c: char| !c.is_ascii_alphanumeric() && !"+-.".contains(c))
            .map_or(0, |i| {
                i + rest[i..].chars().next().map_or(1, char::len_utf8)
            });
        let scheme = &rest[scheme_from..at];
        let tail = &rest[at + 3..];
        // A web address is written encoded, so it ends at a space. A link of the app or a file
        // may be as a person typed it, spaces and all, so it takes the rest of the line.
        let web = matches!(scheme, "http" | "https");
        let end = if web {
            let end = tail
                .find(|c: char| c.is_whitespace() || "()<>\"'".contains(c))
                .unwrap_or(tail.len());
            // A colon or full stop that ends the address belongs to the sentence.
            tail[..end].trim_end_matches([':', '.', ',']).len()
        } else {
            tail.len()
        };
        out.push_str(&rest[..scheme_from]);
        if web {
            let authority = tail[..end].split(['/', '?', '#']).next().unwrap_or("");
            let host = authority.rsplit('@').next().unwrap_or("");
            out.extend(["<", scheme, " ", host, ">"]);
        } else {
            out.extend(["<", scheme, " link>"]);
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::scrub_log;
    use proptest::prelude::*;

    /// Messages as the app and its crates write them, and what a developer reads.
    #[test]
    fn what_failed_the_kind_and_the_extension_stay() {
        for (message, written) in [
            (
                "Moving a note failed: reading /Users/ada/My Notes/Dear diary: day 2.md: Permission denied (os error 13)",
                "Moving a note failed: reading <name>.md: Permission denied (os error 13)",
            ),
            (
                "replacing /home/ada/Notes/.delu/library/index.json: No space left on device (os error 28)",
                "replacing <path>/index.json: No space left on device (os error 28)",
            ),
            (
                "a folder under /Users/ada/Library/Mobile Documents/Acme Layoffs could not be read",
                "a folder under <name> could not be read",
            ),
            (
                "/storage/emulated/0/Notes/Plan B.md is not downloaded from iCloud",
                "<name>.md is not downloaded from iCloud",
            ),
            (
                "C:\\Users\\ada\\Notes\\Plan.md: not found",
                "<name>.md: not found",
            ),
            (
                "[delu-sync] pre-sync snapshot refused: couldn't save a backup copy of Work/Why I quit.md to History (No space left on device (os error 28))",
                "[delu-sync] pre-sync snapshot refused: couldn't save a backup copy of <name>.md to History (No space left on device (os error 28))",
            ),
            (
                "Delu Sync, missing on the server: Work/Why I quit.md",
                "Delu Sync, missing on the server: <name>.md",
            ),
            (
                "Delu Sync failed: the content of Work/Why I quit.md is missing on the server",
                "Delu Sync failed: the content of <name>.md is missing on the server",
            ),
            (
                "Could not update the links in a note (Why I quit (draft).md): it changed",
                "Could not update the links in a note (<name>.md): it changed",
            ),
            (
                "Renaming failed: A file with this name is already there: Secret plans",
                "Renaming failed: A file with this name is already there: <name>",
            ),
            (
                "the quote is not in note Work/A.md: \"we will \\\"never\\\" sell\"",
                "the quote is not in note <name>.md: \"…\"",
            ),
            ("link delu://open?note=Why%20I%20quit", "link <delu link>"),
            (
                "network error: error sending request for url (https://ada:pw@api.example.com/v1/x?q=secret): timed out",
                "network error: error sending request for url (<https api.example.com>): timed out",
            ),
            (
                "settings: /Users/ada/Library/Application Support/delu-pad/preferences.json does not parse (expected value at line 1 column 1)",
                "settings: <path>/preferences.json does not parse (expected value at line 1 column 1)",
            ),
        ] {
            assert_eq!(scrub_log(message), written, "{message}");
        }
    }

    #[test]
    fn a_message_with_no_name_in_it_is_left_alone() {
        for message in [
            "library: listed 5000 entries in 0.42 s; taken over in 3 ms, windows 12 ms",
            "trash purge: 00000000000009515GDCKH559V: permission denied",
            "i/o error: connection reset",
            "Delu Check me: the open note is not Markdown",
            "start of a new round",
            "font lxgw-wenkai: the download failed (HTTP 404)",
            "",
        ] {
            assert_eq!(scrub_log(message), message);
        }
    }

    #[test]
    fn a_message_of_several_lines_is_scrubbed_line_by_line() {
        assert_eq!(
            scrub_log("first\nreading /tmp/zq/one.md\nlast"),
            "first\nreading <name>.md\nlast"
        );
    }

    /// A made-up name: words that stand out, joined by what writers put between words.
    fn name() -> impl Strategy<Value = String> {
        let joined =
            proptest::sample::select(vec![" ", ": ", " (", ") ", ". ", "-", "' ", ", ", "_"]);
        (
            "zq[a-y]{3,6}",
            proptest::collection::vec((joined, "zq[a-y]{3,6}"), 0..4),
        )
            .prop_map(|(first, more)| {
                more.into_iter()
                    .fold(first, |all, (between, word)| all + between + &word)
            })
    }

    proptest! {
        /// Whatever a note and its folder are called, no word of either reaches the log.
        #[test]
        fn no_word_of_a_name_is_written(folder in name(), note in name(), words in name()) {
            let file = format!("/Users/ada/Notes/{folder}/{note}.md");
            let dir = format!("/home/ada/{folder}/{note}");
            let elsewhere = format!("/srv/{folder}/{note}.md");
            let relative = format!("{folder}/{note}.md");
            let bare = format!("{note}.md");
            for message in [
                format!("reading {file}: Permission denied (os error 13)"),
                format!("replacing {file}"),
                format!("{file} is still only in iCloud and wasn't written"),
                format!("a folder under {dir} could not be read"),
                format!("cannot open vault folder {dir}: No such file or directory (os error 2)"),
                format!("reading {dir}: this is broken"),
                format!("reading {elsewhere}: this is broken"),
                format!("Delu Sync failed: blob content hash mismatch for {bare}"),
                format!("Sync failed: the content of {relative} is missing on the server"),
                format!("Could not update the links in a note ({relative}): it changed"),
                format!("A file with this name is already there: {folder}/{note}"),
                format!("A file with this name is already there: {note}"),
                format!("[delu-sync] clash snapshot failed for {relative}: disk full"),
                format!("Delu Sync, missing on the server: {relative}, {bare}"),
                format!("some new message about {relative} going wrong"),
                format!("the quote is not in note {bare}: {words:?}"),
                format!("unknown entry {words:?}"),
                format!("link delu://open?note={folder}"),
                format!("GET https://example.com/{}", relative.replace(' ', "%20")),
            ] {
                let written = scrub_log(&message);
                prop_assert!(!written.contains("zq"), "{message} -> {written}");
            }
        }
    }
}
