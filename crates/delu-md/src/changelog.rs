//! The release sections of CHANGELOG.md, in the form `changes/README.md` writes down.
//!
//! Reading never fails: a section, group or line that is not in the form is left out. The
//! sections are read one at a time, so asking for the newest costs no more than that one.
//!
//! An entry for some systems only ends in a comment that names them, which GitHub does not show:
//! `<!-- only: mac linux -->`. Read for another system, the entry is left out.

use std::fmt;
use std::ops::Range;

/// One released version's section.
///
/// ```
/// let file = "## 1.2.0 - 2026-01-05\n\nSaving works again.\n\n### Fixed\n\n- **Saving works.** It did not.\n";
/// use delu_md::changelog::{System, releases};
/// let release = releases(file, System::Android).next().ok_or("no section")?;
/// assert_eq!(release.version, "1.2.0");
/// assert_eq!(release.date.to_string(), "5 Jan 2026");
/// assert_eq!(release.titles().next(), Some("Saving works"));
/// # Ok::<(), &str>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release<'a> {
    /// The version as its heading writes it.
    pub version: &'a str,
    /// The day it was released.
    pub date: Date,
    /// The paragraph under the heading.
    pub summary: Option<Prose<'a>>,
    /// The groups that have an entry, in the file's order.
    pub groups: Vec<Group<'a>>,
    /// The paragraph after the last group (the Android line).
    pub note: Option<Prose<'a>>,
}

impl Release<'_> {
    /// The entries' bold sentences, in the file's order.
    pub fn titles(&self) -> impl Iterator<Item = &str> {
        self.groups
            .iter()
            .flat_map(|g| g.entries.iter().map(|e| e.title.as_str()))
    }
}

/// A calendar day, shown as `5 Jan 2026`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

impl Date {
    fn parse(s: &str) -> Option<Self> {
        let mut parts = s.split('-');
        let mut number = |len: usize| {
            let p = parts.next()?;
            (p.len() == len && p.bytes().all(|b| b.is_ascii_digit()))
                .then(|| p.parse::<u16>().ok())?
        };
        let (year, month, day) = (number(4)?, number(2)?, number(2)?);
        let month = u8::try_from(month).ok().filter(|m| (1..=12).contains(m))?;
        let day = u8::try_from(day).ok().filter(|d| (1..=31).contains(d))?;
        parts.next().is_none().then_some(Self { year, month, day })
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let month = MONTHS
            .get(usize::from(self.month).saturating_sub(1))
            .copied()
            .unwrap_or_default();
        write!(f, "{} {month} {}", self.day, self.year)
    }
}

/// A system Delupad runs on, as an entry's `only:` comment names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    /// macOS.
    Mac,
    /// Linux.
    Linux,
    /// Windows.
    Windows,
    /// Android.
    Android,
    /// The web build.
    Web,
}

impl System {
    fn name(self) -> &'static str {
        match self {
            Self::Mac => "mac",
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Android => "android",
            Self::Web => "web",
        }
    }
}

/// The entry's text without its `only:` comment, if it is one for `system`.
fn entry_for(text: &str, system: System) -> Option<&str> {
    let Some((text, only)) = text
        .strip_suffix(" -->")
        .and_then(|t| t.rsplit_once(" <!-- only: "))
    else {
        return Some(text);
    };
    only.split(' ').any(|n| n == system.name()).then_some(text)
}

/// The groups a section may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupKind {
    /// Things that were not there before.
    New,
    /// Things that work better.
    Improved,
    /// Faults that are gone.
    Fixed,
    /// Speed, memory, battery, size and security.
    Technical,
}

impl GroupKind {
    fn parse(name: &str) -> Option<Self> {
        [Self::New, Self::Improved, Self::Fixed, Self::Technical]
            .into_iter()
            .find(|g| g.name() == name)
    }

    /// The group's heading.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Improved => "Improved",
            Self::Fixed => "Fixed",
            Self::Technical => "Technical",
        }
    }
}

/// A group and its entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group<'a> {
    /// Which group.
    pub kind: GroupKind,
    /// Its entries, at least one.
    pub entries: Vec<Entry<'a>>,
}

/// One change: a bold sentence, then what else there is to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry<'a> {
    /// The bold sentence, without marks or its full stop.
    pub title: String,
    /// The sentences after it; empty when the bold one says it all.
    pub body: Prose<'a>,
}

/// A line as a reader sees it, with the Markdown marks taken out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prose<'a> {
    /// The words.
    pub text: String,
    /// The byte ranges of `text` that are bold, in order.
    pub bold: Vec<Range<usize>>,
    /// A link that stood last, as a sentence of its own: it is not part of `text`. A link
    /// anywhere else keeps only its words.
    pub link: Option<Link<'a>>,
}

/// An `https` link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link<'a> {
    /// What it says.
    pub label: &'a str,
    /// Where it goes.
    pub url: &'a str,
}

/// The sections of `text` as `system` shows them, in the file's order (newest first). Lines above
/// the first `## `, a section whose heading is not `## <version> - <date>`, and one that says
/// nothing are left out.
pub fn releases(text: &str, system: System) -> impl Iterator<Item = Release<'_>> {
    let mut lines = text.lines().peekable();
    std::iter::from_fn(move || {
        loop {
            let line = lines.next()?;
            let Some((version, date)) = heading(line) else {
                continue;
            };
            let mut section = Section::new(version, date);
            while let Some(line) = lines.next_if(|l| !l.starts_with("## ")) {
                section.line(line.trim_end(), system);
            }
            if let Some(release) = section.finish() {
                return Some(release);
            }
        }
    })
}

/// The version and day of a `## <version> - <date>` line.
fn heading(line: &str) -> Option<(&str, Date)> {
    let (version, date) = line.strip_prefix("## ")?.trim_end().split_once(" - ")?;
    let version_ok = version.starts_with(|c: char| c.is_ascii_digit())
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let date = Date::parse(date)?;
    version_ok.then_some((version, date))
}

/// The section being read.
struct Section<'a> {
    release: Release<'a>,
    /// The group whose entries are being read; none above the first and in one not known.
    group: Option<GroupKind>,
    /// A group heading has been passed: a paragraph now is the closing note.
    grouped: bool,
}

impl<'a> Section<'a> {
    fn new(version: &'a str, date: Date) -> Self {
        Self {
            release: Release {
                version,
                date,
                summary: None,
                groups: Vec::new(),
                note: None,
            },
            group: None,
            grouped: false,
        }
    }

    fn line(&mut self, line: &'a str, system: System) {
        if line.is_empty() || line.starts_with("![") || line.starts_with(char::is_whitespace) {
            return;
        }
        if let Some(name) = line.strip_prefix("### ") {
            self.group = GroupKind::parse(name);
            self.grouped = true;
        } else if let Some(rest) = line.strip_prefix("- ") {
            if let (Some(kind), Some(entry)) = (self.group, entry_for(rest, system).and_then(entry))
            {
                match self.release.groups.last_mut() {
                    Some(g) if g.kind == kind => g.entries.push(entry),
                    _ => self.release.groups.push(Group {
                        kind,
                        entries: vec![entry],
                    }),
                }
            }
        } else if line.starts_with('#') {
            // a heading of another level is not in the form
        } else if self.grouped {
            self.release.note = Some(prose(line));
        } else if self.release.summary.is_none() {
            self.release.summary = Some(prose(line));
        }
    }

    fn finish(self) -> Option<Release<'a>> {
        let r = self.release;
        (r.summary.is_some() || !r.groups.is_empty()).then_some(r)
    }
}

/// `**Bold sentence.** More.`
fn entry(text: &str) -> Option<Entry<'_>> {
    let (bold, rest) = text.strip_prefix("**")?.split_once("**")?;
    let title = prose(bold).text;
    let title = title.trim();
    let title = title.strip_suffix('.').unwrap_or(title);
    if title.is_empty() {
        return None;
    }
    // the bold sentence is what a link that stands alone after it follows
    let mut body = prose(rest.trim());
    if body.link.is_none()
        && let Some(link) = lone_link(rest.trim())
    {
        body = Prose {
            link: Some(link),
            ..Prose::default()
        };
    }
    Some(Entry {
        title: title.to_owned(),
        body,
    })
}

/// `[label](https://…)` at the start of `s`: the link and what follows it.
fn link_at(s: &str) -> Option<(Link<'_>, &str)> {
    let (label, rest) = s.strip_prefix('[')?.split_once("](")?;
    let (url, rest) = rest.split_once(')')?;
    (url.starts_with("https://") && !label.contains(['[', ']']))
        .then_some((Link { label, url }, rest))
}

/// `s` when it is one link and nothing else but a full stop.
fn lone_link(s: &str) -> Option<Link<'_>> {
    link_at(s)
        .filter(|(_, rest)| matches!(*rest, "" | "."))
        .map(|(link, _)| link)
}

/// Takes the marks out of one line: `**bold**` and `[text](https://…)`. Every other character is
/// itself, a mark that never closes included.
fn prose(line: &str) -> Prose<'_> {
    let mut out = Prose::default();
    let mut bold_from = None;
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**") {
            if let Some(from) = bold_from.take() {
                if from < out.text.len() {
                    out.bold.push(from..out.text.len());
                }
                rest = after;
                continue;
            }
            if after.contains("**") {
                bold_from = Some(out.text.len());
                rest = after;
                continue;
            }
            out.text.push_str("**");
            rest = after;
            continue;
        }
        if let Some((link, after)) = link_at(rest) {
            let sentence_before = out.text.trim_end().ends_with(['.', '!', '?']);
            if sentence_before && matches!(after, "" | ".") {
                out.text.truncate(out.text.trim_end().len());
                out.link = Some(link);
                break;
            }
            out.text.push_str(&link.label.replace("**", ""));
            rest = after;
            continue;
        }
        out.text.push(c);
        rest = rest.get(c.len_utf8()..).unwrap_or_default();
    }
    // a bold run that a closing link cut short
    if let Some(from) = bold_from
        && from < out.text.len()
    {
        out.bold.push(from..out.text.len());
    }
    let len = out.text.len();
    for r in &mut out.bold {
        r.end = r.end.min(len);
    }
    out.bold.retain(|r| r.start < r.end);
    out
}

#[cfg(test)]
#[path = "changelog_tests.rs"]
mod tests;
