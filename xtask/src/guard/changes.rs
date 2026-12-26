//! `guard changes`: the release notes keep the form that changes/README.md writes down.
//!
//! It reads each file in changes/ and the newest section of CHANGELOG.md, which the app and GitHub
//! show. In the commit that added that section it also proves that every file it deleted from
//! changes/ is listed in the message, and that none is left. It never asks for a file: a change that
//! nobody notices has none. A shallow clone has no such commit, so that part passes there.

use crate::util::{self, Report, git_files, root};
use anyhow::{Context, Result};
use regex::Regex;
use std::process::Command;

const README: &str = "changes/README.md";
const WORDS_HEADING: &str = "## Words the check refuses";
/// The groups of a section, in the order they stand.
const GROUPS: [&str; 4] = ["New", "Improved", "Fixed", "Technical"];
const ENTRY_MAX: usize = 200;
const PARAGRAPH_MAX: usize = 300;
const SECTION_MAX: usize = 25;
const TECHNICAL_MAX: usize = 4;

/// What a sentence may not say, and how a reader counts it.
struct Words {
    refused: Regex,
    pixels: Regex,
    code: Regex,
    only: Regex,
    link: Regex,
    link_last: Regex,
}

impl Words {
    /// The refused words are the fenced block under their heading in changes/README.md.
    fn from_readme(readme: &str) -> Result<Self> {
        let list: Vec<String> = readme
            .lines()
            .skip_while(|l| l.trim_end() != WORDS_HEADING)
            .skip_while(|l| !l.starts_with("```"))
            .skip(1)
            .take_while(|l| !l.starts_with("```"))
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(regex::escape)
            .collect();
        anyhow::ensure!(
            !list.is_empty(),
            "{README}: no words under '{WORDS_HEADING}'"
        );
        Ok(Self {
            refused: Regex::new(&format!(r"(?i)\b(?:{})\w*", list.join("|")))?,
            pixels: Regex::new(r"(?i)\b\d+(?:\.\d+)?[ -]?(?:px|pixels?)\b")?,
            code: Regex::new(r"\w*::\w*|\w+\(\)|\b[a-z]+_[a-z_]+\b")?,
            only: Regex::new(r" <!-- only:(?: (?:mac|linux|windows|android|web))+ -->$")?,
            link: Regex::new(r"\[([^\]]*)\]\(([^)]*)\)")?,
            link_last: Regex::new(r"[.!?](?:\*\*)? \[[^\]]*\]\([^)]*\)\.?$")?,
        })
    }

    /// The text a reader sees: no bold marks and no link addresses.
    fn seen(&self, text: &str) -> String {
        self.link.replace_all(text, "$1").replace("**", "")
    }

    /// The wording and length of one line.
    fn check(&self, at: &str, text: &str, max: usize, problems: &mut Vec<String>) {
        if text.contains("<!--") {
            problems.push(format!(
                "{at}: only an entry ends in a comment, '<!-- only: mac linux windows android web -->'"
            ));
        }
        let seen = self.seen(text);
        let length = seen.chars().count();
        if length > max {
            problems.push(format!("{at}: {length} characters, at most {max}"));
        }
        for (what, re) in [
            ("a refused word", &self.refused),
            ("a pixel size", &self.pixels),
            ("a name from the code", &self.code),
        ] {
            if let Some(found) = re.find(&seen) {
                problems.push(format!("{at}: {what}, '{}'", found.as_str()));
            }
        }
        let mut links = 0;
        for link in self.link.captures_iter(text) {
            links += 1;
            if !link[2].starts_with("https://") {
                problems.push(format!(
                    "{at}: a link is a full https address, not '{}'",
                    &link[2]
                ));
            }
        }
        // The app shows the link as a button under the text, and reads no other Markdown.
        if links > 1 || (links == 1 && !self.link_last.is_match(text)) {
            problems.push(format!("{at}: one link, last, after a full sentence"));
        }
        if text.contains('`') {
            problems.push(format!(
                "{at}: the app shows a backtick as it is, so write none"
            ));
        }
    }

    /// One entry: a bold sentence, then what else there is to say.
    fn entry(&self, at: &str, text: &str, problems: &mut Vec<String>) {
        // The systems it is for are not read by anyone.
        let text = &*self.only.replace(text, "");
        let bold = text
            .strip_prefix("**")
            .and_then(|rest| rest.split_once("**"))
            .map(|(bold, _)| bold);
        if !bold.is_some_and(|b| b.ends_with(['.', '?', '!'])) {
            problems.push(format!("{at}: an entry opens with a bold sentence"));
        }
        self.check(at, text, ENTRY_MAX, problems);
    }
}

/// The version of a `## <version> - <date>` line.
fn heading_version(line: &str) -> Option<&str> {
    let (version, date) = line.strip_prefix("## ")?.split_once(" - ")?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (core, beta) = match version.split_once("-beta.") {
        Some((core, n)) => (core, Some(n)),
        None => (version, None),
    };
    let version_ok =
        core.split('.').count() == 3 && core.split('.').all(digits) && beta.is_none_or(digits);
    let parts: Vec<&str> = date.split('-').collect();
    let date_ok = matches!(parts[..], [y, m, d] if [y, m, d].map(str::len) == [4, 2, 2])
        && parts.iter().all(|p| digits(p));
    (version_ok && date_ok).then_some(version)
}

/// The released versions, newest first.
fn released(changelog: &str) -> Vec<&str> {
    changelog.lines().filter_map(heading_version).collect()
}

/// Every heading of the file, and the whole of its newest section.
fn check_changelog(changelog: &str, words: &Words) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen = Vec::new();
    for line in changelog.lines().filter(|l| l.starts_with("## ")) {
        match heading_version(line) {
            Some(v) if seen.contains(&v) => problems.push(format!("CHANGELOG.md: {v} has two sections")),
            Some(v) => seen.push(v),
            None => problems.push(format!(
                "CHANGELOG.md: '{line}' is not '## <version> - <date>' (a change goes in changes/, see {README})"
            )),
        }
    }
    let mut lines = changelog.lines().skip_while(|l| !l.starts_with("## "));
    let Some(heading) = lines.next() else {
        problems.push("CHANGELOG.md: no section".into());
        return problems;
    };
    let at = format!("CHANGELOG.md, '{}'", heading.trim_start_matches("## "));
    let (mut summary, mut closing) = (false, false);
    // The group being read, and how many entries it has.
    let mut group: Option<(usize, usize)> = None;
    let (mut entries, mut technical, mut pictures) = (0, 0, 0);
    let empty = |group: Option<(usize, usize)>, problems: &mut Vec<String>| {
        if let Some((g, 0)) = group {
            problems.push(format!("{at}: {} has no entry, so leave it out", GROUPS[g]));
        }
    };
    for line in lines.take_while(|l| !l.starts_with("## ")) {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        if closing {
            problems.push(format!(
                "{at}: nothing follows the Android line, not '{line}'"
            ));
        }
        if let Some(name) = line.strip_prefix("### ") {
            empty(group, &mut problems);
            match GROUPS.iter().position(|g| *g == name) {
                Some(g) => {
                    if group.is_some_and(|(last, _)| g <= last) {
                        problems.push(format!(
                            "{at}: {name} is twice or out of order ({})",
                            GROUPS.join(", ")
                        ));
                    }
                    group = Some((g, 0));
                }
                None => problems.push(format!(
                    "{at}: '{name}' is not a group ({})",
                    GROUPS.join(", ")
                )),
            }
        } else if let Some(text) = line.strip_prefix("- ") {
            match &mut group {
                Some((g, n)) => {
                    *n += 1;
                    entries += 1;
                    technical += usize::from(GROUPS[*g] == "Technical");
                }
                None => problems.push(format!("{at}: an entry stands under a group, not '{line}'")),
            }
            words.entry(&format!("{at}: '{line}'"), text, &mut problems);
        } else if line.starts_with("![") {
            pictures += 1;
            if !matches!(group, Some((0, n)) if n > 0) {
                problems.push(format!("{at}: a picture stands under a New entry"));
            }
        } else if line.starts_with(char::is_whitespace) {
            problems.push(format!("{at}: each entry is one line, not '{line}'"));
        } else {
            if group.is_none() && !summary {
                summary = true;
            } else if group.is_some() && line.starts_with("Android") {
                closing = true;
            } else {
                problems.push(format!(
                    "{at}: one summary paragraph, then the groups and the Android line, not '{line}'"
                ));
            }
            words.check(
                &format!("{at}: '{line}'"),
                line,
                PARAGRAPH_MAX,
                &mut problems,
            );
        }
    }
    empty(group, &mut problems);
    if !summary {
        problems.push(format!("{at}: no summary paragraph"));
    }
    if entries > SECTION_MAX {
        problems.push(format!("{at}: {entries} entries, at most {SECTION_MAX}"));
    }
    if technical > TECHNICAL_MAX {
        problems.push(format!(
            "{at}: {technical} entries under Technical, at most {TECHNICAL_MAX}"
        ));
    }
    if pictures > 1 {
        problems.push(format!("{at}: {pictures} pictures, at most one"));
    }
    problems
}

/// One file of changes/: a category line and the entry.
fn check_file(name: &str, text: &str, released: &[&str], words: &Words) -> Vec<String> {
    let mut problems = Vec::new();
    if !name.ends_with(".md") || name.matches('/').count() != 1 {
        problems.push(format!("{name}: changes/ holds only .md files"));
        return problems;
    }
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .collect();
    let [category, entry] = lines[..] else {
        problems.push(format!(
            "{name}: a category line, a blank line and the entry on one line (see {README})"
        ));
        return problems;
    };
    match category.split_once(' ') {
        Some(("Fixed", version)) => {
            if !released.contains(&version) {
                problems.push(format!(
                    "{name}: {version} has no section in CHANGELOG.md, so it was not released"
                ));
            }
        }
        None if ["New", "Improved", "Technical", "Android"].contains(&category) => {}
        _ => problems.push(format!(
            "{name}: '{category}' is not New, Improved, Fixed <version>, Technical or Android"
        )),
    }
    if category == "Android" {
        words.check(name, entry, PARAGRAPH_MAX, &mut problems);
    } else {
        words.entry(name, entry, &mut problems);
    }
    problems
}

/// What the release commit says about the files it deleted, and what it left behind.
fn check_release(message: &str, deleted: &[&str], left: &[&str]) -> Vec<String> {
    let name = |path: &str| path.trim_start_matches("changes/").to_owned();
    let listed = |file: &str| {
        message.lines().any(|line| {
            let line = line.trim();
            let line = line.strip_prefix("- ").unwrap_or(line);
            line.strip_prefix("used: ") == Some(file)
                || line
                    .strip_prefix("left out: ")
                    .and_then(|rest| rest.strip_prefix(file))
                    .is_some_and(|why| why.starts_with(" (") && why.ends_with(')'))
        })
    };
    let unlisted = deleted
        .iter()
        .filter(|f| **f != README)
        .map(|f| name(f))
        .filter(|f| !listed(f))
        .map(|f| format!("the release commit lists neither 'used: {f}' nor 'left out: {f} (why)'"));
    let kept = left.iter().filter(|f| **f != README).map(|f| {
        format!("the release commit left {f}: list it as used or left out, and delete it")
    });
    unlisted.chain(kept).collect()
}

fn git(args: &[&str]) -> Result<String> {
    let mut c = Command::new("git");
    c.current_dir(root()).args(args);
    util::output(&mut c)
}

/// The commit that added the section of `version`, if it also took files from changes/.
fn release_commit(version: &str) -> Result<Vec<String>> {
    let added = format!("-S## {version} - ");
    let commit = git(&["log", "-1", "--format=%H", &added, "--", "CHANGELOG.md"])?;
    let commit = commit.trim();
    if commit.is_empty() {
        return Ok(Vec::new());
    }
    let deleted = git(&[
        "diff-tree",
        "--no-commit-id",
        "--name-only",
        "-r",
        "--diff-filter=D",
        commit,
        "--",
        "changes",
    ])?;
    if deleted.trim().is_empty() {
        return Ok(Vec::new());
    }
    let left = git(&["ls-tree", "-r", "--name-only", commit, "--", "changes"])?;
    let message = git(&["log", "-1", "--format=%B", commit])?;
    Ok(check_release(
        &message,
        &deleted.lines().collect::<Vec<_>>(),
        &left.lines().collect::<Vec<_>>(),
    ))
}

/// Entry point.
pub(super) fn run() -> Result<()> {
    let words = Words::from_readme(&util::read(README)?)?;
    let changelog = util::read("CHANGELOG.md")?;
    let released = released(&changelog);
    let mut problems = check_changelog(&changelog, &words);
    let mut files = 0;
    for file in git_files(true, &["changes"])? {
        let path = root().join(&file);
        if file == README || !path.exists() {
            continue;
        }
        let text = std::fs::read_to_string(&path).with_context(|| format!("reading {file}"))?;
        problems.extend(check_file(&file, &text, &released, &words));
        files += 1;
    }
    if let Some(newest) = released.first() {
        problems.extend(release_commit(newest)?);
    }
    let mut report = Report::new("guard changes");
    for p in problems {
        report.bad(p);
    }
    report.finish(&format!(
        "the newest section of CHANGELOG.md and {files} change files keep their form"
    ))
}

#[cfg(test)]
mod tests {
    use super::{Words, check_changelog, check_file, check_release, released};

    const GOOD: &str = "# Changelog\n\nThe header.\n\n\
        ## 0.2.0-beta.6 - 2027-01-02\n\nOne summary.\n\n\
        ### New\n\n- **A thing is new.** Use it.\n![A picture](https://example.com/a.png)\n\n\
        ### Improved\n\n- **A thing is better.**\n\n\
        ### Fixed\n\n- **A thing works.** It did not.\n\n\
        ### Technical\n\n- **It is faster.**\n\n\
        Android is experimental and has no download.\n\n\
        ## 0.1.0 - 2026-12-04\n\nThe first build.\n";

    fn words() -> Words {
        Words::from_readme("## Words the check refuses\n\n```text\nseamless\ncrate\n```\n").unwrap()
    }

    /// The problems of `GOOD` with `old` replaced by `new`.
    fn with(old: &str, new: &str) -> Vec<String> {
        assert!(GOOD.contains(old), "{old}");
        check_changelog(&GOOD.replacen(old, new, 1), &words())
    }

    #[track_caller]
    fn says(problems: &[String], part: &str) {
        assert!(
            problems.iter().any(|p| p.contains(part)),
            "{part}: {problems:?}"
        );
    }

    #[test]
    fn a_section_of_the_written_form_passes() {
        assert_eq!(check_changelog(GOOD, &words()), Vec::<String>::new());
        assert_eq!(released(GOOD), ["0.2.0-beta.6", "0.1.0"]);
    }

    #[test]
    fn a_heading_has_a_version_and_a_date_once() {
        says(
            &with("## 0.1.0 - 2026-12-04", "## [Unreleased]"),
            "is not '## <version>",
        );
        says(
            &with("## 0.1.0 - 2026-12-04", "## 0.1 - 2026-12-04"),
            "is not '## <version>",
        );
        says(&with("2027-01-02", "2 January"), "is not '## <version>");
        says(&with("## 0.1.0 -", "## 0.2.0-beta.6 -"), "has two sections");
        says(&check_changelog("# Changelog\n", &words()), "no section");
    }

    #[test]
    fn one_summary_opens_a_section() {
        says(&with("One summary.\n", ""), "no summary paragraph");
        says(
            &with("One summary.\n", "One summary.\n\nAnother.\n"),
            "one summary paragraph",
        );
    }

    #[test]
    fn groups_are_known_once_in_order_and_not_empty() {
        says(
            &with("### Improved", "### Changed"),
            "'Changed' is not a group",
        );
        says(&with("### Improved", "### New"), "twice or out of order");
        says(&with("### Fixed", "### Technical"), "twice or out of order");
        says(
            &with("- **A thing is better.**\n", ""),
            "Improved has no entry",
        );
        says(&with("- **It is faster.**\n", ""), "Technical has no entry");
        says(&with("### New\n\n", ""), "an entry stands under a group");
    }

    #[test]
    fn an_entry_opens_with_a_bold_sentence_on_one_line() {
        says(
            &with("- **A thing is better.**", "- A thing is better."),
            "bold sentence",
        );
        says(
            &with("- **A thing is better.**", "- **A thing is better**"),
            "bold sentence",
        );
        says(&with("Use it.", "Use\n  it."), "one line");
    }

    #[test]
    fn a_length_counts_what_a_reader_sees() {
        // 200 characters with the link's text, its address and the marks left out of the count.
        let fill = "a".repeat(200 - "A. . b".len());
        let line = |more: &str| format!("- **A.** {more}{fill}. [b](https://example.com/{fill})");
        assert_eq!(
            with("- **A thing is better.**", &line("")),
            Vec::<String>::new()
        );
        says(
            &with("- **A thing is better.**", &line("a")),
            "201 characters",
        );
        says(&with("One summary.", &"a".repeat(301)), "301 characters");
    }

    #[test]
    fn a_section_has_at_most_25_entries_and_4_under_technical() {
        let many = |n: usize| "- **More.**\n".repeat(n);
        // GOOD has four entries, one of them under Technical.
        let at = "- **A thing works.** It did not.\n";
        assert_eq!(with(at, &format!("{at}{}", many(21))), Vec::<String>::new());
        says(&with(at, &format!("{at}{}", many(22))), "26 entries");
        let at = "- **It is faster.**\n";
        assert_eq!(with(at, &format!("{at}{}", many(3))), Vec::<String>::new());
        says(
            &with(at, &format!("{at}{}", many(4))),
            "5 entries under Technical",
        );
    }

    #[test]
    fn one_picture_stands_under_a_new_entry() {
        let picture = "![A picture](https://example.com/a.png)\n";
        says(&with(picture, &picture.repeat(2)), "2 pictures");
        says(
            &with(
                "- **A thing is better.**\n",
                &format!("- **A thing is better.**\n{picture}"),
            ),
            "a picture stands under a New entry",
        );
    }

    #[test]
    fn only_the_android_line_follows_the_groups() {
        says(&with("Android is", "Phones are"), "one summary paragraph");
        says(
            &with("no download.", "no download.\n\nAndroid again."),
            "nothing follows",
        );
    }

    #[test]
    fn refused_words_pixel_sizes_and_code_names_are_named() {
        let entry = |text: &str| with("Use it.", text);
        says(
            &entry("It is Seamlessly done."),
            "a refused word, 'Seamlessly'",
        );
        says(&entry("Rows are 44 px tall."), "a pixel size, '44 px'");
        says(
            &entry("See set_title for more."),
            "a name from the code, 'set_title'",
        );
        says(&entry("See Editor::save."), "a name from the code");
        says(
            &entry("Call save() twice."),
            "a name from the code, 'save()'",
        );
        // What a person reads stays: a command, an address, a processor, a price.
        assert_eq!(
            entry("Run delu new on x86_64 for $5. [Here](https://example.com/a_b)"),
            Vec::<String>::new()
        );
        says(&entry("Run `delu new`."), "backtick");
        says(
            &with("One summary.", "A seamless release."),
            "a refused word",
        );
    }

    #[test]
    fn a_link_is_a_full_address_that_stands_last() {
        let entry = |text: &str| with("Use it.", text);
        says(&entry("Use it. [This](docs/a.md)"), "a full https address");
        says(
            &entry("Read [this](https://example.com) first."),
            "one link, last",
        );
        says(&entry("Use [this](https://example.com)"), "one link, last");
        says(
            &entry("Use it. [A](https://example.com). [B](https://example.com)"),
            "one link, last",
        );
        assert_eq!(
            entry("Use it. [This](https://example.com)."),
            Vec::<String>::new()
        );
    }

    #[test]
    fn an_entry_may_name_its_systems() {
        let entry = |text: &str| with("Use it.", text);
        assert_eq!(
            entry("Use it. [This](https://example.com) <!-- only: mac android web -->"),
            Vec::<String>::new()
        );
        says(&entry("Use it. <!-- only: phone -->"), "only an entry ends");
        says(&entry("Use it. <!-- only: -->"), "only an entry ends");
        says(
            &with("One summary.", "One summary. <!-- only: mac -->"),
            "only an entry ends",
        );
    }

    #[test]
    fn the_refused_words_come_from_the_readme() {
        assert!(Words::from_readme("# No list here\n").is_err());
    }

    #[test]
    fn a_change_file_names_its_category_and_a_released_version() {
        let check = |text: &str| check_file("changes/a.md", text, &["0.2.0-beta.5"], &words());
        let entry = "**A thing works.** It did not.";
        for category in ["New", "Improved", "Technical", "Fixed 0.2.0-beta.5"] {
            assert_eq!(
                check(&format!("{category}\n\n{entry}\n")),
                Vec::<String>::new()
            );
        }
        assert_eq!(check("Android\n\nBuild it again.\n"), Vec::<String>::new());
        says(&check(&format!("Fixed\n\n{entry}\n")), "is not New");
        says(&check(&format!("Changed\n\n{entry}\n")), "is not New");
        says(
            &check(&format!("Fixed 0.3.0\n\n{entry}\n")),
            "was not released",
        );
        says(&check("New\n\nNo bold.\n"), "bold sentence");
        says(&check("New\n"), "a category line");
        says(
            &check(&format!("New\n\n{entry}\n{entry}\n")),
            "a category line",
        );
        says(&check("New\n\n**A crate.**\n"), "a refused word");
        says(
            &check_file("changes/a.txt", "", &[], &words()),
            "only .md files",
        );
    }

    #[test]
    fn the_release_commit_lists_every_file_and_leaves_none() {
        let deleted = ["changes/a.md", "changes/b.md"];
        let message = "docs: notes\n\n- used: a.md\nleft out: b.md (few writers meet it)\n";
        assert_eq!(
            check_release(message, &deleted, &["changes/README.md"]),
            Vec::<String>::new()
        );
        // Another file's name, and a file left out with no reason, do not count.
        says(
            &check_release("used: aa.md\nused: b.md", &deleted, &[]),
            "used: a.md",
        );
        says(
            &check_release("used: a.md\nleft out: b.md", &deleted, &[]),
            "used: b.md",
        );
        says(
            &check_release(message, &deleted, &["changes/c.md"]),
            "left changes/c.md",
        );
    }
}
