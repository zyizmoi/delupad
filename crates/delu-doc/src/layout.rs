//! FORMAT 4 layout: the folders on disk are the library's folders, a
//! document's file name is its title, and links are paths relative to the
//! file. Names, relative paths and the directory scan live here.

use super::*;

/// Characters no file name may hold on macOS or Windows, and what stands in for them.
const ILLEGAL: [(char, char); 9] = [
    ('/', '／'),
    ('\\', '＼'),
    (':', '：'),
    ('*', '＊'),
    ('?', '？'),
    ('"', '＂'),
    ('<', '＜'),
    ('>', '＞'),
    ('|', '｜'),
];
/// Longest name kept, in bytes, before the ` (2)` suffix and the extension.
const NAME_BYTES: usize = 120;

/// A title as a file or folder name (no extension): illegal characters become
/// their full-width forms, control characters spaces; no leading `.`, no
/// trailing dot or space (Windows drops them), Windows device names get a
/// `_`, and at most 120 bytes. Empty: `model::untitled()`.
pub fn file_name_for(title: &str) -> String {
    let mut s: String = title
        .chars()
        .map(|c| match ILLEGAL.iter().find(|(a, _)| *a == c) {
            Some((_, b)) => *b,
            None if c.is_control() => ' ',
            None => c,
        })
        .collect();
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' ']);
    let mut s = if s.is_empty() {
        crate::model::untitled().to_string()
    } else {
        s.to_string()
    };
    if s.len() > NAME_BYTES {
        let mut end = NAME_BYTES;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s = s.trim_end_matches(['.', ' ']).to_string();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if reserved {
        s.insert(stem.len(), '_');
    }
    s
}

/// The name (no extension) a 本机文件 takes from a title: `/`, `\` and `:` become `_`, control
/// characters spaces, no leading dot, and at most 120 bytes like a library file's. Empty when
/// nothing is left. Only the name is shortened: the full title is kept in the file (see
/// `name_holds`).
pub fn local_name_for(title: &str) -> String {
    let s: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' => '_',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let mut s = s.trim().trim_start_matches('.').to_string();
    if s.len() > NAME_BYTES {
        let mut end = NAME_BYTES;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s = s.trim_end().to_string();
    }
    s
}

/// Whether `stem` is a file name `title` could have been given (`file_name_for`, numbered or
/// not, or `local_name_for`). A name is a lossy, shortened form of a title (illegal characters
/// swapped, spaces folded, 120 bytes at most): the file keeps the whole title in its
/// front matter, and this says whether that title still belongs to the name it sits under, or
/// the file was renamed since.
pub fn name_holds(stem: &str, title: &str) -> bool {
    let title = title.trim();
    !title.is_empty() && (name_fits(stem, &file_name_for(title)) || stem == local_name_for(title))
}

/// Whether a file name, under the library's rule or a 本机文件's, could not say `title` whole:
/// the only kind of title Delu keeps in the front matter, so it is also the only kind it reads
/// back. A title any name says whole (`My Post`) is never Delu's key.
pub(crate) fn says_less_than_title(title: &str) -> bool {
    !(name_is_title(title, false) && name_is_title(title, true))
}

/// Whether the name a title is given says all of it: no character swapped, folded or cut.
pub(crate) fn name_is_title(title: &str, local: bool) -> bool {
    let title = title.trim();
    if local {
        local_name_for(title) == title
    } else {
        file_name_for(title) == title
    }
}

/// Whether `stem` is `base`, or `base` numbered because the name was taken:
/// `base (2)`, `base (3)` … as made now, or `base 2` as older versions did.
pub(crate) fn name_fits(stem: &str, base: &str) -> bool {
    let number = |n: &str| !n.starts_with('0') && n.parse::<u32>().is_ok_and(|n| n >= 2);
    stem == base
        || stem
            .strip_prefix(base)
            .and_then(|r| r.strip_prefix(' '))
            .is_some_and(|r| {
                number(r)
                    || r.strip_prefix('(')
                        .and_then(|r| r.strip_suffix(')'))
                        .is_some_and(number)
            })
}

/// Whether `title` is no title: empty, or only the name a note without one is filed under
/// (`Untitled`, numbered or not; see `name_fits`).
pub fn is_untitled(title: &str) -> bool {
    let title = title.trim();
    title.is_empty() || name_fits(title, crate::model::untitled())
}

/// `base` numbered for the `n`th clash (`n` ≥ 2).
pub(super) fn numbered(base: &str, n: u32) -> String {
    format!("{base} ({n})")
}

/// `stem` without the ` (2)` (or older ` 2`) a clash gave it.
pub(super) fn unnumbered(stem: &str) -> &str {
    match stem.rsplit_once(' ') {
        Some((head, n)) if !head.is_empty() && name_fits(stem, head) && !n.is_empty() => head,
        _ => stem,
    }
}

/// The folder part of a relative path ("" at the top).
pub(super) fn parent_rel(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}
/// The last part of a relative path.
pub(super) fn base_name(rel: &str) -> &str {
    rel.rsplit_once('/').map_or(rel, |(_, n)| n)
}
/// A file name without its extension.
pub(super) fn stem_of(name: &str) -> &str {
    name.rsplit_once('.')
        .filter(|(s, _)| !s.is_empty())
        .map_or(name, |(s, _)| s)
}
pub(super) fn join_rel(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// `to` (relative to the library) as written in a file in folder `from`.
pub fn relative(from: &str, to: &str) -> String {
    let a: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    let b: Vec<&str> = to.split('/').filter(|s| !s.is_empty()).collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<&str> = std::iter::repeat_n("..", a.len() - common).collect();
    parts.extend(&b[common..]);
    parts.join("/")
}

/// A link written in a file in folder `from`, relative to the library;
/// `None` when it is not a relative path or leaves the library.
pub fn resolve(from: &str, href: &str) -> Option<String> {
    if href.is_empty()
        || href.starts_with('/')
        || href.starts_with('\\')
        || href.contains("://")
        || href.starts_with('#')
    {
        return None;
    }
    let href = href.split(['#', '?']).next().unwrap_or("");
    let mut parts: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    for p in href.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// A plain link to a file beside the document (`[报告](附件/报告.pdf)`,
/// `[周报](../工作/周报.md)`): not a place on the page, a web address or a `[[wiki]]` link.
pub fn file_link(url: &str) -> bool {
    !url.starts_with(['#', '?'])
        && !url.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("www."))
        && crate::paste::relative_link(url)
}

/// `href`, written in a file in folder `from`, as a path from the library's
/// top (`%20` and friends decoded, `#…` dropped); it starts with `..` when it
/// leaves the library. `None`: not a file link, or the folder itself.
pub fn link_path(from: &str, href: &str) -> Option<String> {
    if !file_link(href) {
        return None;
    }
    let path = crate::markdown::percent_decode(href.split(['#', '?']).next().unwrap_or(""));
    let mut parts: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// `href` from a file that was in folder `from` and is now in `to`, its
/// target moved as `moved` says (a path from the library's top to where it
/// went). `None`: written the same as before.
pub(super) fn rebase_link(
    from: &str,
    to: &str,
    href: &str,
    moved: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let path = link_path(from, href)?;
    let target = moved(&path).unwrap_or(path);
    let new = relative(to, &target);
    written_as(href, new)
}

/// What `href`, written in a file in folder `from`, points at, as a whole path.
/// `None`: not a link to a file.
pub(super) fn link_target(from: &Path, href: &str) -> Option<PathBuf> {
    if !file_link(href) {
        return None;
    }
    let path = crate::markdown::percent_decode(href.split(['#', '?']).next().unwrap_or(""));
    Some(crate::paths::resolve(&path, from))
}

/// `rebase_link` on whole paths, so that `from`, `to` and the target may lie in different top
/// folders. `None`: written the same as before, or neither the file nor its target moved.
pub(super) fn rebase_path(
    from: &Path,
    to: &Path,
    href: &str,
    moved: &dyn Fn(&Path) -> Option<PathBuf>,
) -> Option<String> {
    let target = link_target(from, href)?;
    let new = match moved(&target) {
        Some(new) => new,
        None if from == to => return None,
        None => target,
    };
    let new = crate::paths::portable(&new, to)?;
    written_as(href, if new == "." { String::new() } else { new })
}

/// The path `new` as the link `href` was written: `./` kept, escaped when it was, its `#…` or
/// `?…` after it. `None`: no path, or the same text.
fn written_as(href: &str, mut new: String) -> Option<String> {
    if new.is_empty() {
        return None;
    }
    let at = href.find(['#', '?']).unwrap_or(href.len());
    if href.starts_with("./") && !new.starts_with("../") {
        new.insert_str(0, "./");
    }
    if href[..at].contains('%') {
        new = new
            .replace('%', "%25")
            .replace(' ', "%20")
            .replace('(', "%28")
            .replace(')', "%29");
    }
    new.push_str(&href[at..]);
    (new != href).then_some(new)
}

/// What a scan found: the folders and documents, relative to the library.
#[derive(Default)]
pub(super) struct Scan {
    /// Folders with something listed in them (at any depth), after their contents.
    pub dirs: Vec<String>,
    pub docs: Vec<String>,
    /// iCloud placeholders (`.<name>.icloud`), by the path the file will have.
    pub pending: Vec<String>,
    /// A folder could not be read: what is missing may just be unreadable.
    pub partial: bool,
    /// Folders gone into that hold nothing listed, though something is in them: not shown unless the user made them.
    pub empty: Vec<String>,
    /// Folders not gone into (`shown::skips_dir`, `.gitignore`): what is in them is not looked at.
    pub skipped: Vec<String>,
    /// Library files left out: ignored, or not ours inside (`shown::ours`).
    pub left: Vec<String>,
}

impl Scan {
    /// Whether an entry with `key` (a folder's ends in `/`) is still there on disk
    /// but not shown: in a folder not gone into, an empty folder, a file left out.
    pub fn hider(&self) -> impl Fn(&str) -> bool + '_ {
        let skipped: HashSet<&str> = self.skipped.iter().map(String::as_str).collect();
        let empty: HashSet<&str> = self.empty.iter().map(String::as_str).collect();
        let left: HashSet<&str> = self.left.iter().map(String::as_str).collect();
        move |key: &str| {
            let rel = key.trim_end_matches('/');
            let mut up = rel;
            while let Some((dir, _)) = up.rsplit_once('/') {
                if skipped.contains(dir) {
                    return true;
                }
                up = dir;
            }
            if key.ends_with('/') {
                skipped.contains(rel) || empty.contains(rel)
            } else {
                left.contains(rel)
            }
        }
    }
}

/// Walk the library: its files (`DocKind::of_name`, and `ours` for what is inside
/// one) and the folders holding them, not going into those `shown` skips; names
/// starting with `.` (`.delu/library`, `.assets`, `.git` …) are not the user's notes.
/// `ours` is asked about a `.xml` by path relative to the library
/// and on disk; a caller that keeps no memory of it answers `shown::ours`.
pub(super) fn scan(root: &Path, ours: &mut dyn FnMut(&str, &Path, DocKind, bool) -> bool) -> Scan {
    scan_observing(root, ours, &mut |_| {})
}

/// Observe each input before reading it, so a change during the walk invalidates the next poll.
pub(super) fn scan_observing(
    root: &Path,
    ours: &mut dyn FnMut(&str, &Path, DocKind, bool) -> bool,
    observe: &mut impl FnMut(&Path),
) -> Scan {
    /// True when something under `rel` is listed.
    fn walk(
        root: &Path,
        rel: &str,
        rules: &mut Vec<crate::shown::Ignore>,
        ours: &mut dyn FnMut(&str, &Path, DocKind, bool) -> bool,
        out: &mut Scan,
        observe: &mut impl FnMut(&Path),
    ) -> bool {
        let dir = if rel.is_empty() {
            root.to_path_buf()
        } else {
            root.join(rel)
        };
        observe(&dir);
        let Ok(rd) = crate::vfs::read_dir(&dir) else {
            out.partial = true;
            return false;
        };
        let mut entries = vec![];
        for e in rd {
            let Ok(e) = e else {
                out.partial = true;
                continue;
            };
            let Some(name) = e.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Ok(kind) = e.file_type() else {
                out.partial = true;
                continue;
            };
            entries.push((name, kind));
        }
        let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
        let git = entries.iter().any(|(n, k)| n == ".git" && k.fs_is_dir());
        let ignore = entries
            .iter()
            .any(|(n, k)| n == ".gitignore" && k.fs_is_file());
        if git {
            observe(&dir.join(".git/info/exclude"));
        }
        if ignore {
            observe(&dir.join(".gitignore"));
        }
        let pushed = crate::shown::Ignore::read(&dir, rel, git, ignore);
        let n_rules = pushed.len();
        rules.extend(pushed);
        let mut shows = false;
        for (name, kind) in entries {
            if let Some(real) = name
                .strip_prefix('.')
                .and_then(|n| n.strip_suffix(".icloud"))
            {
                // Not downloaded: taken by its name, as reading it would download it.
                let child = join_rel(rel, real);
                if crate::store::DocKind::of_name(real).is_some()
                    && !crate::shown::ignored(rules, &child, false)
                {
                    out.pending.push(child);
                    shows = true;
                }
                continue;
            }
            if name.starts_with('.') {
                continue;
            }
            // Symbolic links are not followed: a link to a parent would never end.
            let child = join_rel(rel, &name);
            if kind.fs_is_dir() {
                if crate::shown::skips_dir(&name, base_name(rel), &names)
                    || crate::shown::ignored(rules, &child, true)
                {
                    out.skipped.push(child);
                    continue;
                }
                if walk(root, &child, rules, ours, out, observe) {
                    out.dirs.push(child);
                    shows = true;
                } else {
                    out.empty.push(child);
                }
            } else if kind.fs_is_file()
                && let Some((k, md)) = crate::store::DocKind::of_name(&name)
                && !stem_of(&name).is_empty()
            {
                if crate::shown::ignored(rules, &child, false)
                    || !ours(&child, &dir.join(&name), k, md)
                {
                    out.left.push(child);
                } else {
                    out.docs.push(child);
                    shows = true;
                }
            }
        }
        rules.truncate(rules.len() - n_rules);
        // Nothing in it at all (a `.DS_Store` aside): a folder just made in the Finder, or emptied
        // there, shows as the Finder shows it (#493). One holding only files that are not notes
        // (a code checkout's `src`) stays out.
        shows
            || (!rel.is_empty()
                && names
                    .iter()
                    .all(|n| n.starts_with('.') && !n.ends_with(".icloud")))
    }
    let mut out = Scan::default();
    walk(root, "", &mut vec![], ours, &mut out, observe);
    out
}

/// Ask iCloud to download a placeholder, once per run.
pub(super) fn download(path: &Path) {
    static ASKED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> =
        std::sync::LazyLock::new(Default::default);
    // (a panic elsewhere while it was held leaves the set as it was: still usable)
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if !asked.insert(path.to_path_buf()) {
        return;
    }
    drop(asked);
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/brctl")
        .arg("download")
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// The iCloud placeholder that stands for `path` while it is not downloaded.
pub(super) fn placeholder(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!(".{name}.icloud")))
}

/// Visit every inline object of a document, titles of tables' cells included.
pub(super) fn each_inline(doc: &mut Document, f: &mut dyn FnMut(&mut crate::model::Inline)) {
    fn walk(blocks: &mut [crate::model::Block], f: &mut dyn FnMut(&mut crate::model::Inline)) {
        for b in blocks {
            for r in &mut b.text.runs {
                if let Some(i) = r.marks.inline.as_mut() {
                    f(i);
                }
            }
            walk(&mut b.children, f);
            if let crate::model::BlockKind::Table(t) = &mut b.kind {
                for row in &mut t.rows {
                    for cell in row {
                        walk(&mut cell.blocks, f);
                    }
                }
            }
        }
    }
    walk(&mut doc.blocks, f);
}

/// The library's images and attachments moved from `assets/` to `.assets/`:
/// `="assets/…"` inside a tag of a DocxXML file.
pub(super) fn hide_assets_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if in_tag && rest.starts_with("=\"assets/") {
            out.push_str("=\".assets/");
            rest = &rest["=\"assets/".len()..];
            continue;
        }
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ => {}
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The same for a Markdown file: `](assets/…` and `src="assets/…"`.
/// Fenced code is left as written: a note about Markdown may quote such a link (C06-10).
pub(super) fn hide_assets_md(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // The open fence: its character and length.
    let mut fence: Option<(char, usize)> = None;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        let mark = t
            .chars()
            .next()
            .filter(|c| matches!(c, '`' | '~'))
            .map(|c| (c, t.chars().take_while(|&x| x == c).count()))
            .filter(|(_, n)| *n >= 3);
        match (fence, mark) {
            (None, Some(m)) => fence = Some(m),
            (Some((c, n)), Some((c2, n2))) if c == c2 && n2 >= n && t[n2..].trim().is_empty() => {
                fence = None
            }
            _ => {}
        }
        if fence.is_some() || mark.is_some() {
            out.push_str(line);
        } else {
            out.push_str(
                &line
                    .replace("](assets/", "](.assets/")
                    .replace("src=\"assets/", "src=\".assets/")
                    .replace("](<assets/", "](<.assets/"),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_become_file_names() {
        assert_eq!(file_name_for("周报"), "周报");
        assert_eq!(
            file_name_for("a/b\\c:d*e?f\"g<h>i|j"),
            "a／b＼c：d＊e？f＂g＜h＞i｜j"
        );
        assert_eq!(file_name_for("  ..隐藏. "), "隐藏");
        assert_eq!(file_name_for(""), crate::model::untitled());
        assert_eq!(file_name_for("..."), crate::model::untitled());
        assert_eq!(file_name_for("一\n二\t三"), "一 二 三");
        assert_eq!(file_name_for("con"), "con_");
        assert_eq!(file_name_for("COM3.txt"), "COM3_.txt");
        assert_eq!(file_name_for("COM0"), "COM0");
        assert_eq!(file_name_for("console"), "console");
        let long = file_name_for(&"字".repeat(100));
        assert!(long.len() <= 120 && long.chars().all(|c| c == '字'));
    }

    #[test]
    fn numbered_names() {
        assert!(
            name_fits("周报", "周报")
                && name_fits("周报 2", "周报")
                && name_fits("周报 12", "周报")
        );
        assert!(name_fits("周报 (2)", "周报") && name_fits("周报 (12)", "周报"));
        assert!(
            !name_fits("周报 (1)", "周报")
                && !name_fits("周报 (02)", "周报")
                && !name_fits("周报 (2", "周报")
                && !name_fits("周报 2)", "周报")
                && !name_fits("周报(2)", "周报")
        );
        assert_eq!(
            (
                unnumbered("周报 (2)"),
                unnumbered("周报 2"),
                unnumbered("周报 (x)"),
                unnumbered("(2)")
            ),
            ("周报", "周报", "周报 (x)", "(2)")
        );
        assert!(
            !name_fits("周报 1", "周报")
                && !name_fits("周报 02", "周报")
                && !name_fits("周报2", "周报")
                && !name_fits("周", "周报")
        );
        assert_eq!(unnumbered("周报 3"), "周报");
        assert_eq!(unnumbered("周报"), "周报");
        assert_eq!(unnumbered("Q 1"), "Q 1");
    }

    #[test]
    fn relative_paths() {
        assert_eq!(relative("", "a.xml"), "a.xml");
        assert_eq!(relative("工作", "工作/周报.xml"), "周报.xml");
        assert_eq!(relative("工作/子", "随手记.md"), "../../随手记.md");
        assert_eq!(relative("工作/子", "工作/其他/b.xml"), "../其他/b.xml");
        for (from, to) in [("", "a/b.xml"), ("a/b", "a/c/d.xml"), ("x", "y.md")] {
            assert_eq!(resolve(from, &relative(from, to)).as_deref(), Some(to));
        }
        assert_eq!(resolve("", "../a.xml"), None);
        assert_eq!(resolve("a", "https://x/y"), None);
        assert_eq!(resolve("a", "./b/../c.xml#x"), Some("a/c.xml".into()));
    }

    #[test]
    fn assets_hidden_only_in_tags() {
        let x = "<title cover=\"assets/c.png\">T</title>\n<p>=\"assets/x\"</p>\n<img src=\"assets/i.png\"/>";
        assert_eq!(
            hide_assets_xml(x),
            "<title cover=\".assets/c.png\">T</title>\n<p>=\"assets/x\"</p>\n<img src=\".assets/i.png\"/>"
        );
    }

    #[test]
    fn hide_assets_md_leaves_fenced_code() {
        let md = "![a](assets/a.png)\n```md\n![b](assets/b.png)\n```\n<img src=\"assets/c.png\">\n~~~~\n](assets/d\n~~~\n~~~~\n[e](<assets/e.pdf>)\n";
        assert_eq!(
            hide_assets_md(md),
            "![a](.assets/a.png)\n```md\n![b](assets/b.png)\n```\n<img src=\".assets/c.png\">\n~~~~\n](assets/d\n~~~\n~~~~\n[e](<.assets/e.pdf>)\n"
        );
    }
}
