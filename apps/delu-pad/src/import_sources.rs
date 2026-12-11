//! 从其他应用导入: the apps notes come in from and the folders of theirs found on this
//! computer. The 从其他应用导入… panel (`transfer`) lists from here; each source
//! says what to pick and which import brings it in.
#![allow(
    unsafe_code,
    reason = "the ubiquitous-item URL key of Foundation, read through Objective-C messages"
)]

use crate::settings::tr;
use crate::transfer::ImportKind;
use delu_doc::vfs::{KindExt as _, PathExt as _};
use std::path::{Path, PathBuf};

/// An app the panel offers, in its order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Source {
    Obsidian,
    Typora,
    Markdown,
}

impl Source {
    pub(crate) const ALL: [Source; 3] = [Source::Obsidian, Source::Typora, Source::Markdown];
    pub(crate) fn name(self) -> &'static str {
        match self {
            Source::Obsidian => "Obsidian",
            Source::Typora => "Typora",
            Source::Markdown => tr("其他 Markdown 文件夹", "Other Markdown Folder"),
        }
    }
    /// What to pick, in one line.
    pub(crate) fn hint(self) -> &'static str {
        match self {
            Source::Obsidian => tr("选择库文件夹", "Choose the vault folder"),
            Source::Typora => tr(
                "选择放 Markdown 的文件夹",
                "Choose the folder of your Markdown files",
            ),
            Source::Markdown => tr("选择文件夹", "Choose a folder"),
        }
    }
    /// Every source is a folder picked on this computer: one folder glyph for all (the maintainer, 2026-11-25).
    pub(crate) fn icon(self) -> &'static str {
        "folder"
    }
    /// The import that brings it in: a folder of Markdown.
    pub(crate) fn kind(self) -> ImportKind {
        ImportKind::Folder
    }
    /// Short: a stable name for ids and scripts.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Source::Obsidian => "obsidian",
            Source::Typora => "typora",
            Source::Markdown => "markdown",
        }
    }
}

/// Notes another app keeps on this computer (`discover`).
#[derive(Clone)]
pub(crate) struct Found {
    /// The app, by its own name.
    pub(crate) app: &'static str,
    /// The name it is imported under.
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    /// Markdown files inside.
    pub(crate) count: usize,
}

impl Found {
    /// Obsidian · Thesis; just the app when the folder goes by its name.
    pub(crate) fn title(&self) -> String {
        if self.app == "Markdown" || self.name == self.app {
            self.app.to_string()
        } else {
            format!("{} · {}", self.app, self.name)
        }
    }
    /// Where it is and how much is in it: iCloud 云盘 · 42 篇 Markdown.
    pub(crate) fn desc(&self) -> String {
        crate::localized_count!(
            self.count,
            "{} · {} 篇 Markdown",
            "{} · {} Markdown file",
            "{} · {} Markdown files",
            where_short(&self.path),
            self.count
        )
    }
    /// How it comes in: always as a folder of Markdown.
    pub(crate) fn source(&self) -> Source {
        if self.app == "Obsidian" {
            Source::Obsidian
        } else if self.app == "Typora" {
            Source::Typora
        } else {
            Source::Markdown
        }
    }
}

/// Markdown files under `dir`, without hidden folders, up to a budget of entries.
fn count_md(dir: &Path, depth: usize, budget: &mut usize) -> usize {
    let Ok(rd) = delu_doc::vfs::read_dir(dir) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "node_modules" {
            continue;
        }
        let Ok(ft) = e.file_type() else { continue };
        if ft.fs_is_dir() && depth > 0 {
            n += count_md(&e.path(), depth - 1, budget);
        } else if ft.fs_is_file() && crate::local_files::is_markdown_path(&e.path()) {
            n += 1;
        }
    }
    n
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    delu_doc::vfs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.file_type().is_ok_and(|t| t.fs_is_dir())
                        && !e.file_name().to_string_lossy().starts_with('.')
                })
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default()
}

/// Notes other apps keep on this computer, read only and off the main
/// thread. Only an app's own places are looked at (never the user's other
/// folders), and an app shows only when its place really holds notes.
/// Only folders that already hold Markdown: apps that keep notes in their
/// own format (Bear, Ulysses…) are not offered.
/// `skip`: folders it must not offer, nor anything inside or around them (the
/// library being imported into, top-level folders already open).
pub(crate) fn discover(skip: &[PathBuf]) -> Vec<Found> {
    let home = dirs::home_dir().unwrap_or_default();
    let mobile = home.join("Library/Mobile Documents");
    let mut candidates: Vec<(&'static str, PathBuf)> = vec![];
    // Obsidian lists its vaults in obsidian.json (macOS, Windows and Linux alike), and keeps iCloud vaults in its container.
    if let Some(cfg) =
        dirs::config_dir().and_then(|d| delu_doc::vfs::read(d.join("obsidian/obsidian.json")).ok())
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&cfg)
        && let Some(vaults) = v.get("vaults").and_then(|v| v.as_object())
    {
        for vault in vaults.values() {
            if let Some(p) = vault.get("path").and_then(|p| p.as_str()) {
                candidates.push(("Obsidian", PathBuf::from(p)));
            }
        }
    }
    for d in subdirs(&mobile.join("iCloud~md~obsidian/Documents")) {
        candidates.push(("Obsidian", d));
    }
    // Logseq names each graph's folder in ~/.logseq/graphs: `logseq_local_++Users++me++notes.transit`.
    for g in delu_doc::vfs::read_dir(home.join(".logseq/graphs"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = g.file_name().to_string_lossy().into_owned();
        if let Some(p) = name
            .strip_prefix("logseq_local_")
            .and_then(|n| n.strip_suffix(".transit"))
        {
            candidates.push(("Logseq", PathBuf::from(p.replace("++", "/"))));
        }
    }
    for d in subdirs(&mobile.join("iCloud~com~logseq~logseq/Documents")) {
        candidates.push(("Logseq", d));
    }
    candidates.push(("iA Writer", mobile.join("27N4MQEA55~pro~writer/Documents")));
    candidates.push(("Typora", mobile.join("iCloud~abnerworks~Typora/Documents")));
    let mut out: Vec<Found> = vec![];
    for (app, path) in candidates {
        if !path.fs_is_dir()
            || skip
                .iter()
                .any(|s| path.starts_with(s) || s.starts_with(&path))
        {
            continue;
        }
        let key = delu_doc::vfs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if out
            .iter()
            .any(|f| delu_doc::vfs::canonicalize(&f.path).unwrap_or_else(|_| f.path.clone()) == key)
        {
            continue;
        }
        let mut budget = 20_000;
        let count = count_md(&path, 6, &mut budget);
        if count == 0 {
            continue;
        }
        let name = found_name(app, &path, &mobile);
        out.push(Found {
            app,
            name,
            path,
            count,
        });
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.count));
    out
}

/// The name a found folder shows and is imported under: its own, except an
/// app's iCloud folder, which is just "Documents" and goes by the app's name.
fn found_name(app: &str, path: &Path, mobile: &Path) -> String {
    if path.starts_with(mobile) && path.file_name().is_some_and(|n| n == "Documents") {
        return app.to_string();
    }
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Where a found folder lives, in a few words: its app's iCloud container
/// reads as iCloud 云盘, anything else as its short path.
fn where_short(p: &Path) -> String {
    let mobile = dirs::home_dir()
        .unwrap_or_default()
        .join("Library/Mobile Documents");
    if p.starts_with(&mobile) {
        tr("iCloud 云盘", "iCloud Drive").to_string()
    } else {
        short_path(p)
    }
}

/// Whether macOS keeps `path` (or the nearest folder above it that exists)
/// in iCloud; this also covers Documents with 桌面与文稿 syncing on.
#[cfg(target_os = "macos")]
pub(crate) fn ubiquitous(path: &Path) -> bool {
    use delu_doc::vfs::PathExt as _;
    use objc::runtime::{BOOL, NO, Object};
    use objc::{class, msg_send, sel, sel_impl};
    #[link(name = "Foundation", kind = "framework")]
    unsafe extern "C" {
        static NSURLIsUbiquitousItemKey: *mut Object;
    }
    let mut p = path;
    while !p.fs_exists() {
        match p.parent() {
            Some(q) => p = q,
            None => return false,
        }
    }
    let s = p.to_string_lossy();
    // SAFETY: Foundation messages to objects made here, inside `pooled`'s autorelease pool;
    // the URL and its resource value are only read (a BOOL) before the pool drains, and the
    // manually released `ns` balances its alloc (A07-09).
    crate::macos_access::pooled(|| unsafe {
        let ns: *mut Object = msg_send![class!(NSString), alloc];
        let ns: *mut Object =
            msg_send![ns, initWithBytes:s.as_ptr() length:s.len() encoding:4usize];
        let url: *mut Object = msg_send![class!(NSURL), fileURLWithPath:ns];
        let _: () = msg_send![ns, release];
        let mut value: *mut Object = std::ptr::null_mut();
        let ok: BOOL = msg_send![url, getResourceValue:&mut value forKey:NSURLIsUbiquitousItemKey error:std::ptr::null_mut::<*mut Object>()];
        if ok == NO || value.is_null() {
            return false;
        }
        let on: BOOL = msg_send![value, boolValue];
        on != NO
    })
}

/// A path as people know it: 文稿 › Delu Pad, iCloud 云盘 › Notes, Dropbox › …;
/// deep ones keep their first and last two names.
pub(crate) fn short_path(p: &Path) -> String {
    let home = dirs::home_dir().unwrap_or_default();
    let places: [(PathBuf, &str); 5] = [
        (
            home.join("Library/Mobile Documents/com~apple~CloudDocs"),
            tr("iCloud 云盘", "iCloud Drive"),
        ),
        (
            dirs::document_dir().unwrap_or_else(|| home.join("Documents")),
            tr("文稿", "Documents"),
        ),
        (
            dirs::desktop_dir().unwrap_or_else(|| home.join("Desktop")),
            tr("桌面", "Desktop"),
        ),
        (
            dirs::download_dir().unwrap_or_else(|| home.join("Downloads")),
            tr("下载", "Downloads"),
        ),
        (home.join("Library/Mobile Documents"), "iCloud"),
    ];
    let names = |r: &Path| {
        r.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    let (base, rest): (String, Vec<String>) = if let Some((b, r)) = places
        .iter()
        .find_map(|(b, n)| p.strip_prefix(b).ok().map(|r| (n.to_string(), names(r))))
    {
        (b, r)
    } else if let Ok(r) = p.strip_prefix(home.join("Library/CloudStorage")) {
        let mut r = names(r);
        let provider = if r.is_empty() {
            String::new()
        } else {
            r.remove(0)
        };
        (
            provider.split('-').next().unwrap_or(&provider).to_string(),
            r,
        )
    } else if let Ok(r) = p.strip_prefix(&home) {
        ("~".into(), names(r))
    } else {
        (
            String::new(),
            names(p).into_iter().filter(|c| c != "/").collect(),
        )
    };
    let rest = if rest.len() > 3 {
        vec![
            rest[0].clone(),
            "…".into(),
            rest[rest.len() - 2].clone(),
            rest[rest.len() - 1].clone(),
        ]
    } else {
        rest
    };
    let mut parts = vec![];
    if !base.is_empty() {
        parts.push(base)
    }
    parts.extend(rest);
    parts.join(" › ")
}

#[cfg(test)]
mod tests {
    use super::{Found, Source, found_name};
    use std::path::{Path, PathBuf};

    #[test]
    fn icloud_app_folders_go_by_the_app() {
        let m = Path::new("/Users/me/Library/Mobile Documents");
        assert_eq!(
            found_name("iA Writer", &m.join("27N4MQEA55~pro~writer/Documents"), m),
            "iA Writer"
        );
        assert_eq!(
            found_name("Typora", &m.join("iCloud~abnerworks~Typora/Documents"), m),
            "Typora"
        );
        assert_eq!(
            found_name(
                "Obsidian",
                &m.join("iCloud~md~obsidian/Documents/Thesis"),
                m
            ),
            "Thesis"
        );
        assert_eq!(
            found_name("Obsidian", Path::new("/Users/me/Documents"), m),
            "Documents"
        );
    }

    /// Every source comes in as a folder of Markdown; a found folder by the source of its app.
    #[test]
    fn each_source_names_its_import() {
        use crate::transfer::ImportKind;
        assert!(
            Source::ALL
                .iter()
                .all(|s| matches!(s.kind(), ImportKind::Folder))
        );
        let found = |app| Found {
            app,
            name: "x".into(),
            path: PathBuf::from("/x"),
            count: 1,
        };
        assert_eq!(found("Obsidian").source(), Source::Obsidian);
        assert_eq!(found("Logseq").source(), Source::Markdown);
        assert_eq!(found("Obsidian").title(), "Obsidian · x");
    }
}
