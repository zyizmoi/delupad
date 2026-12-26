use super::*;
use proptest::prelude::*;
use std::collections::BTreeSet;

const SECTION: &str = "# Changelog

The header, [a link](https://example.com) and all.

## Unreleased

- **Not out yet.**

## 0.3.0-beta.1 - 2027-01-02

Delu asks **plainer** questions. [What to do](https://example.com/do).

### New

- **Share a note.** You need [a server](https://example.com/s) of your own.
![A picture](https://example.com/a.png)
- **Toggles open and close.** [How](https://example.com/how)

### Fixed

- **delu new makes a Markdown note.**

Android is experimental and has no download.

## 0.2.0 - 2026-12-04

The first build.
";

#[test]
fn a_section_is_read_as_its_readers_see_it() {
    let mut all = releases(SECTION, System::Mac);
    let release = all.next().expect("the newest");
    assert_eq!(release.version, "0.3.0-beta.1");
    assert_eq!(release.date.to_string(), "2 Jan 2027");
    let summary = release.summary.as_ref().expect("a summary");
    assert_eq!(summary.text, "Delu asks plainer questions.");
    assert_eq!(summary.text.get(summary.bold[0].clone()), Some("plainer"));
    assert_eq!(
        summary.link,
        Some(Link {
            label: "What to do",
            url: "https://example.com/do"
        })
    );
    assert_eq!(
        release.titles().collect::<Vec<_>>(),
        [
            "Share a note",
            "Toggles open and close",
            "delu new makes a Markdown note"
        ]
    );
    assert_eq!(
        release.groups.iter().map(|g| g.kind).collect::<Vec<_>>(),
        [GroupKind::New, GroupKind::Fixed]
    );
    let share = &release.groups[0].entries[0].body;
    // a link inside a sentence keeps its words only
    assert_eq!(share.text, "You need a server of your own.");
    assert_eq!(share.link, None);
    let toggles = &release.groups[0].entries[1].body;
    assert_eq!(toggles.text, "");
    assert_eq!(toggles.link.map(|l| l.label), Some("How"));
    assert_eq!(
        release.note.map(|n| n.text),
        Some("Android is experimental and has no download.".to_owned())
    );
    assert_eq!(all.next().map(|r| r.version), Some("0.2.0"));
    assert_eq!(all.next(), None);
}

#[test]
fn what_is_not_in_the_form_is_left_out() {
    let text = "## 1.0.0 - yesterday\n\nNo day.\n\n\
        ## Next - 2027-01-01\n\nNo version.\n\n\
        ## 0.9.0 - 2027-13-01\n\nNo such month.\n\n\
        ## 0.8.0 - 2027-01-01\n\n\
        ## 0.7.0 - 2027-01-01\n\nSaid.\n\n\
        ### Removed\n\n- **Gone.**\n\n\
        ### Fixed\n\n- no bold\n- **Never closed\n- ** **\n- **Works.**\n";
    let all: Vec<_> = releases(text, System::Mac).collect();
    assert_eq!(all.len(), 1, "{all:#?}");
    assert_eq!(all[0].version, "0.7.0");
    assert_eq!(all[0].titles().collect::<Vec<_>>(), ["Works"]);
    assert_eq!(all[0].note, None);
}

#[test]
fn a_mark_that_never_closes_is_itself() {
    for line in ["2 ** 8 is 256", "a `name`", "[not](http://plain)", "[open"] {
        assert_eq!(prose(line).text, line);
        assert_eq!(prose(line).bold, [] as [Range<usize>; 0]);
    }
}

/// The file the app compiles in: every line under a version is somewhere in what was read, so a
/// section in a bad form fails here and not at a person.
#[test]
fn the_repositorys_changelog_is_read_whole() {
    let file = include_str!("../../../CHANGELOG.md");
    let read: Vec<_> = releases(file, System::Mac).collect();
    let body: Vec<&str> = file
        .lines()
        .skip_while(|l| !l.starts_with("## "))
        .filter(|l| !l.trim().is_empty() && !l.starts_with("!["))
        .collect();
    let count = |prefix: &str| body.iter().filter(|l| l.starts_with(prefix)).count();
    // an entry may be for some systems only: each is read for one of them at least
    let (mut groups, mut titles) = (BTreeSet::new(), BTreeSet::new());
    for system in [
        System::Mac,
        System::Linux,
        System::Windows,
        System::Android,
        System::Web,
    ] {
        for r in releases(file, system) {
            for group in &r.groups {
                groups.insert((r.version, group.kind.name()));
                for entry in &group.entries {
                    titles.insert((r.version, entry.title.clone()));
                }
            }
        }
    }
    assert_eq!(
        read.len(),
        count("## "),
        "every heading is a version and a day"
    );
    assert_eq!(
        groups.len(),
        count("### "),
        "every group is one of the four, once, with an entry"
    );
    assert_eq!(
        titles.len(),
        count("- "),
        "every entry opens with a bold sentence, under a group"
    );
    let paragraphs = body.len() - count("## ") - count("### ") - count("- ");
    assert_eq!(
        read.iter()
            .map(|r| usize::from(r.summary.is_some()) + usize::from(r.note.is_some()))
            .sum::<usize>(),
        paragraphs,
        "one summary, and at most one line after the groups"
    );
    assert!(read.iter().all(|r| r.summary.is_some()));
}

proptest! {
    #[test]
    fn no_text_makes_it_panic(text in "\\PC{0,40}|(## 1\\.0\\.0 - 2026-01-0[0-9]\n|### (New|Fixed)\n|- |\\*\\*|\\[|\\]\\(https://|\\)|\\.|é| |x|\n){0,60}") {
        for release in releases(&text, System::Mac) {
            let prose = release
                .summary
                .iter()
                .chain(&release.note)
                .chain(release.groups.iter().flat_map(|g| g.entries.iter().map(|e| &e.body)));
            for p in prose {
                for r in &p.bold {
                    prop_assert!(p.text.get(r.clone()).is_some());
                }
            }
        }
    }
}

#[test]
fn an_entry_for_some_systems_is_left_out_on_the_others() {
    let text = "## 1.0.0 - 2027-01-01\n\nOne.\n\n### New\n\n\
        - **Local AI.** Use it. <!-- only: mac linux -->\n\
        - **Cards.** For all.\n\n\
        ### Fixed\n\n\
        - **Typing on a phone.** [How](https://example.com/how) <!-- only: android -->\n";
    let titles = |system| {
        let r = releases(text, system).next().expect("a section");
        r.titles().map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(titles(System::Mac), ["Local AI", "Cards"]);
    assert_eq!(titles(System::Linux), ["Local AI", "Cards"]);
    assert_eq!(titles(System::Windows), ["Cards"]);
    assert_eq!(titles(System::Web), ["Cards"]);
    assert_eq!(titles(System::Android), ["Cards", "Typing on a phone"]);
    // the comment is not part of the text, and a link before it still stands last
    let android = releases(text, System::Android).next().expect("a section");
    let fixed = &android.groups[1].entries[0].body;
    assert_eq!(fixed.text, "");
    assert_eq!(fixed.link.map(|l| l.label), Some("How"));
    let mac = releases(text, System::Mac).next().expect("a section");
    assert_eq!(mac.groups[0].entries[0].body.text, "Use it.");
    // a group with nothing for the system has no heading
    assert_eq!(mac.groups.len(), 1);
}
