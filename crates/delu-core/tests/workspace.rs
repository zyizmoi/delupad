//! Index, links, search and editing over the fixture vault.

mod common;

use common::{ESSAY, block_with, fixture, open, p};
use delu_core::Error;
use delu_ports::MemoryVault;
use futures::executor::block_on;

#[test]
fn open_indexes_only_notes() {
    let ws = open(fixture());
    let paths: Vec<_> = ws.notes().map(|n| n.path.to_string()).collect();
    assert_eq!(
        paths,
        [
            "Essays/Parking Essay.md",
            "Home.md",
            "Journal/2026-01-01.md",
            "Journal/2026-01-02.md",
            "Old Name.md",
            "Reading List.md",
            "Zoning.md",
            "ideas/Zoning.md",
        ]
    );
    assert_eq!(ws.note_count(), 8);
}

#[test]
fn titles_tags_words() {
    let ws = open(fixture());
    let essay = ws.note(&p("Essays/Parking Essay.md")).unwrap();
    assert_eq!(essay.title, "Parking Essay");
    assert_eq!(essay.tags, ["housing", "policy"]);
    assert!(essay.word_count > 15);
    assert_eq!(
        ws.note(&p("Journal/2026-01-01.md")).unwrap().title,
        "Day one"
    );
    let housing: Vec<_> = ws
        .notes_with_tag("housing")
        .map(|n| n.path.as_str())
        .collect();
    assert_eq!(housing, ["Essays/Parking Essay.md", "Zoning.md"]);
    assert_eq!(ws.notes_with_tag("index").count(), 1);
    assert_eq!(ws.notes_with_tag("nope").count(), 0);
}

#[test]
fn links_resolve_obsidian_style() {
    let ws = open(fixture());
    let home = p("Home.md");
    let resolved: Vec<_> = ws
        .outgoing(&home)
        .into_iter()
        .map(|(l, t)| (l.target.clone(), t.map(ToString::to_string)))
        .collect();
    assert_eq!(
        resolved,
        [
            (
                "Parking Essay".to_string(),
                Some("Essays/Parking Essay.md".to_string())
            ),
            (
                "ideas/Zoning".to_string(),
                Some("ideas/Zoning.md".to_string())
            ),
            // Two notes are called Zoning: the shallowest wins.
            ("zoning".to_string(), Some("Zoning.md".to_string())),
        ]
    );
    // Markdown links, plain and with '..'.
    let day2: Vec<_> = ws
        .outgoing(&p("Journal/2026-01-02.md"))
        .into_iter()
        .map(|(_, t)| t.map(ToString::to_string))
        .collect();
    assert_eq!(
        day2,
        [
            Some("Journal/2026-01-01.md".to_string()),
            Some("Home.md".to_string())
        ]
    );
}

#[test]
fn aliases_and_headings_are_kept_on_links() {
    let ws = open(fixture());
    let zoning = ws.note(&p("Zoning.md")).unwrap();
    let link = &zoning.links[0];
    assert_eq!(link.heading.as_deref(), Some("Intro"));
    assert_eq!(link.alias.as_deref(), Some("the essay"));
    assert_eq!(
        ws.resolve(&zoning.path, link)
            .map(ToString::to_string)
            .as_deref(),
        Some("Essays/Parking Essay.md")
    );
}

#[test]
fn backlinks_and_unresolved() {
    let ws = open(fixture());
    let mut from: Vec<_> = ws
        .backlinks(&p("Essays/Parking Essay.md"))
        .iter()
        .map(|b| b.source.to_string())
        .collect();
    from.sort();
    assert_eq!(from, ["Home.md", "Zoning.md"]);
    let zoning: Vec<_> = ws
        .backlinks(&p("Zoning.md"))
        .iter()
        .map(|b| b.source.to_string())
        .collect();
    assert_eq!(zoning, ["Essays/Parking Essay.md", "Home.md"]);
    assert_eq!(ws.backlinks(&p("ideas/Zoning.md")).len(), 1);
    assert_eq!(ws.backlinks(&p("Reading List.md")).len(), 0);

    let unresolved = ws.unresolved();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].0.as_str(), "Essays/Parking Essay.md");
    assert_eq!(unresolved[0].1.target, "Missing Note");
}

#[test]
fn renamed_note_breaks_then_fixes_links() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    assert_eq!(ws.backlinks(&p("Old Name.md")).len(), 1);

    block_on(ws.rename_note(&p("Old Name.md"), &p("New Name.md"))).unwrap();
    assert!(ws.note(&p("Old Name.md")).is_none());
    assert_eq!(ws.note(&p("New Name.md")).unwrap().title, "Old Name");
    assert!(vault.get_string("New Name.md").is_some());
    assert_eq!(ws.unresolved().len(), 2, "Reading List now has a dead link");
    assert_eq!(ws.backlinks(&p("New Name.md")).len(), 0);

    // The reader fixes the link with an ordinary edit.
    let text = ws.text(&p("Reading List.md")).unwrap().to_owned();
    let i = block_with(&text, "Read Old Name");
    block_on(ws.apply_block_edit(&p("Reading List.md"), i, "Read [[New Name]] next.")).unwrap();
    assert_eq!(ws.unresolved().len(), 1);
    assert_eq!(ws.backlinks(&p("New Name.md")).len(), 1);

    assert!(matches!(
        block_on(ws.rename_note(&p("nope.md"), &p("x.md"))),
        Err(Error::NoSuchNote(_))
    ));
}

#[test]
fn search_ranks_titles_first() {
    let ws = open(fixture());
    let hits = ws.search("zoning", 10);
    let names: Vec<_> = hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(names[..2], ["Zoning.md", "ideas/Zoning.md"]);
    assert!(names.contains(&"Home.md"));
    let body = ws.search("deeper", 10);
    assert_eq!(body.len(), 1);
    assert!(body[0].snippet.as_deref().unwrap().contains("deeper"));
    assert_eq!(ws.search("zoning", 1).len(), 1);
    assert_eq!(ws.search("zoning parking", 10).len(), 3);
    assert_eq!(ws.search("", 10).len(), 0);
}

#[test]
fn block_edit_is_a_splice_and_updates_the_index() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    let path = p("Essays/Parking Essay.md");
    let i = block_with(ESSAY, "Second paragraph");
    let events =
        block_on(ws.apply_block_edit(&path, i, "Second paragraph, now with [[Home]].")).unwrap();
    assert!(events.is_empty(), "no annotations, no events");

    let expected = ESSAY.replace(
        "Second paragraph about [[Zoning]] and [[Missing Note]].",
        "Second paragraph, now with [[Home]].",
    );
    assert_eq!(vault.get_string(path.as_str()).unwrap(), expected);
    assert_eq!(ws.text(&path), Some(expected.as_str()));
    assert_eq!(ws.unresolved().len(), 0);
    assert_eq!(ws.backlinks(&p("Home.md")).len(), 3);
    // Un-annotated notes are never given an id and no sidecar appears.
    assert!(ws.note(&path).unwrap().id.is_none());
    assert!(vault.paths().iter().all(|p| p.extension() != Some("jsonl")));
}

#[test]
fn block_edit_errors() {
    let mut ws = open(fixture());
    assert!(matches!(
        block_on(ws.apply_block_edit(&p("nope.md"), 0, "x")),
        Err(Error::NoSuchNote(_))
    ));
    assert!(matches!(
        block_on(ws.apply_block_edit(&p("Home.md"), 99, "x")),
        Err(Error::Markdown(_))
    ));
    // Same text: nothing written, nothing changes.
    let i = block_with(ws.text(&p("Home.md")).unwrap(), "Home");
    assert_eq!(
        block_on(ws.apply_block_edit(&p("Home.md"), i, "# Home"))
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn external_changes_reindex() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    // A new note arrives from sync.
    vault
        .put("Inbox.md", "# Inbox\n\nSee [[Zoning]] #todo\n")
        .unwrap();
    let bytes = block_on(delu_core::Vault::read(&vault, &p("Inbox.md"))).unwrap();
    block_on(ws.external_change(&p("Inbox.md"), &bytes)).unwrap();
    assert_eq!(ws.note_count(), 9);
    assert_eq!(ws.backlinks(&p("Zoning.md")).len(), 3);
    assert_eq!(ws.notes_with_tag("todo").count(), 1);

    // Ignored paths and non-notes are not indexed.
    block_on(ws.external_change(&p(".git/x.md"), b"# x")).unwrap();
    block_on(ws.external_change(&p("pic.png"), &[0xff, 0xfe])).unwrap();
    assert_eq!(ws.note_count(), 9);

    // Invalid UTF-8 in a note is an error, not a panic.
    assert!(matches!(
        block_on(ws.external_change(&p("Bad.md"), &[0xff, 0xfe])),
        Err(Error::NotUtf8(_))
    ));

    ws.external_remove(&p("Inbox.md"));
    assert_eq!(ws.note_count(), 8);
    assert_eq!(ws.backlinks(&p("Zoning.md")).len(), 2);
}

#[test]
fn open_skips_non_utf8_notes() {
    let vault = fixture();
    block_on(delu_core::Vault::write(
        &vault,
        &p("binary.md"),
        &[0xff, 0xfe, 0x00],
    ))
    .unwrap();
    assert_eq!(open(vault).note_count(), 8);
}

fn alias_vault() -> MemoryVault {
    let v = MemoryVault::new();
    let files = [
        (
            "Home.md",
            "# Home\n\nSee [[Parking]], [[Brainstorm]], [[Plan]], [[zoning]], [[parking essay]] and [[Nope]].\n",
        ),
        (
            "Essays/Parking Essay.md",
            "---\naliases:\n  - Parking\n  - zoning\n---\n# Parking Essay\n",
        ),
        ("Zoning.md", "# Zoning\n"),
        (
            "Ideas/Scratch.md",
            "---\naliases: [Brainstorm, \"Ideas list\"]\ntags:\n  - idea\n---\n# Scratch\n",
        ),
        (
            "Work/Roadmap.md",
            "---\naliases:\n  - Plan\n---\n# Roadmap\n",
        ),
        (
            "Archive/2020/Old.md",
            "---\naliases:\n  - Plan\n---\n# Old\n",
        ),
    ];
    for (path, text) in files {
        v.put(path, text).unwrap();
    }
    v
}

#[test]
fn aliases_resolve_after_names() {
    let ws = open(alias_vault());
    let home = p("Home.md");
    let resolved: Vec<_> = ws
        .outgoing(&home)
        .into_iter()
        .map(|(l, t)| (l.target.clone(), t.map(ToString::to_string)))
        .collect();
    let want = |t: &str, to: &str| (t.to_string(), Some(to.to_string()));
    assert_eq!(
        resolved,
        [
            want("Parking", "Essays/Parking Essay.md"),
            want("Brainstorm", "Ideas/Scratch.md"),
            want("Plan", "Work/Roadmap.md"),
            want("zoning", "Zoning.md"),
            want("parking essay", "Essays/Parking Essay.md"),
            ("Nope".to_string(), None),
        ]
    );
    assert_eq!(ws.unresolved().len(), 1);
    let mut sources: Vec<_> = ws
        .backlinks(&p("Essays/Parking Essay.md"))
        .iter()
        .map(|b| b.source.to_string())
        .collect();
    sources.sort();
    // One backlink per link: [[Parking]] and [[parking essay]] both reach the essay.
    assert_eq!(sources, ["Home.md", "Home.md"]);
}

#[test]
fn alias_changes_are_reindexed() {
    let vault = alias_vault();
    let mut ws = open(vault.clone());
    assert_eq!(
        ws.notes_with_tag("idea").count(),
        1,
        "block-list tags are indexed"
    );
    assert_eq!(
        ws.note(&p("Ideas/Scratch.md")).unwrap().aliases,
        ["Brainstorm", "Ideas list"]
    );

    // An outside edit drops the alias: the link on Home goes dead.
    let edited = "---\ntags:\n  - idea\n---\n# Scratch\n";
    block_on(ws.external_change(&p("Ideas/Scratch.md"), edited.as_bytes())).unwrap();
    assert_eq!(ws.resolve(&p("Home.md"), &link("Brainstorm")), None);
    assert_eq!(
        ws.note(&p("Ideas/Scratch.md")).unwrap().aliases,
        Vec::<String>::new()
    );
    assert_eq!(ws.unresolved().len(), 2);
}

fn link(target: &str) -> delu_core::WikiLink {
    delu_md::links(&format!("[[{target}]]")).remove(0)
}
