//! Annotation flows: anchors stay exact, detach on deletion, log is append-only.

mod common;

use common::{ESSAY, QUOTE, block_with, fixture, open, p, span};
use delu_core::{Author, BlockId, Error, Event, Kind, NewAnnotation, NoteId, SourceQuote, State};
use delu_ports::MemoryVault;
use futures::executor::block_on;

const ESSAY_PATH: &str = "Essays/Parking Essay.md";

fn annotate(ws: &mut common::Ws) -> delu_core::AnnotationId {
    let (s, e) = span(ws.text(&p(ESSAY_PATH)).unwrap(), QUOTE);
    let mut n = NewAnnotation::new(
        Kind::Assumption,
        Author::Ai {
            model: "mock".into(),
        },
        s,
        e,
    );
    n.title = "Who carries the cost?".into();
    n.body = "This holds only if tenants pay.".into();
    block_on(ws.add_annotation(&p(ESSAY_PATH), n)).unwrap()
}

fn log(vault: &MemoryVault, id: &str) -> String {
    vault
        .get_string(&format!(".delu/annotations/{id}.jsonl"))
        .unwrap_or_default()
}

fn note_id(ws: &common::Ws) -> String {
    ws.note(&p(ESSAY_PATH))
        .unwrap()
        .id
        .as_ref()
        .unwrap()
        .to_string()
}

#[test]
fn first_annotation_mints_an_id_and_writes_the_log() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    assert!(ws.note(&p(ESSAY_PATH)).unwrap().id.is_none());
    assert_eq!(block_on(ws.annotations(&p(ESSAY_PATH))).unwrap().len(), 0);

    let ann_id = annotate(&mut ws);

    let id = note_id(&ws);
    let text = vault.get_string(ESSAY_PATH).unwrap();
    // Only the id line was added to the frontmatter.
    assert_eq!(
        text,
        ESSAY.replace("policy]\n", &format!("policy]\ndelu-id: {id}\n"))
    );
    assert_eq!(log(&vault, &id).lines().count(), 2, "home + created");

    let anns = block_on(ws.annotations(&p(ESSAY_PATH))).unwrap();
    assert_eq!(anns.len(), 1);
    assert_eq!(anns[0].id, ann_id);
    assert_eq!(
        anns[0].anchor.exact, QUOTE,
        "offsets were shifted past the new id line"
    );
    assert_eq!(anns[0].created_at, 1_000);
    assert_eq!(anns[0].state, State::Open);
    assert_eq!(ws.note_by_id(&anns[0].note_id).unwrap().path, p(ESSAY_PATH));

    // A second annotation reuses the id.
    let essay = p(ESSAY_PATH);
    assert_eq!(block_on(ws.ensure_note_id(&essay)).unwrap().as_str(), id);
    assert_eq!(vault.get_string(ESSAY_PATH).unwrap(), text);
}

#[test]
fn annotating_a_note_without_frontmatter_creates_it() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    let text = ws.text(&p("Home.md")).unwrap().to_owned();
    let (s, e) = span(&text, "Start with");
    block_on(ws.add_annotation(
        &p("Home.md"),
        NewAnnotation::new(Kind::Highlight, Author::User, s, e),
    ))
    .unwrap();
    let id = ws.note(&p("Home.md")).unwrap().id.clone().unwrap();
    assert_eq!(
        vault.get_string("Home.md").unwrap(),
        format!("---\ndelu-id: {id}\n---\n{text}")
    );
    let anns = block_on(ws.annotations(&p("Home.md"))).unwrap();
    assert_eq!(anns[0].anchor.exact, "Start with");
    // Other notes stay untouched.
    assert!(ws.note(&p("Zoning.md")).unwrap().id.is_none());
}

#[test]
fn editing_elsewhere_keeps_the_annotation_exact() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    annotate(&mut ws);
    let id = note_id(&ws);
    let before = log(&vault, &id);
    let path = p(ESSAY_PATH);

    // Edit after the quote: nothing to re-anchor.
    let text = ws.text(&path).unwrap().to_owned();
    let i = block_with(&text, "Second paragraph");
    let events =
        block_on(ws.apply_block_edit(&path, i, "Second paragraph, rewritten and longer.")).unwrap();
    assert_eq!(events.len(), 0);
    assert_eq!(log(&vault, &id), before, "log untouched when nothing moved");

    // Edit before the quote: it moves, and still matches exactly.
    let old_start = block_on(ws.annotations(&path)).unwrap()[0].anchor.start;
    let h = block_with(ws.text(&path).unwrap(), "Parking Essay");
    let events =
        block_on(ws.apply_block_edit(&path, h, "# A Much Longer Parking Essay Title")).unwrap();
    assert!(matches!(events.as_slice(), [Event::Reanchored { .. }]));

    let ann = &block_on(ws.annotations(&path)).unwrap()[0];
    assert_eq!(ann.anchor.exact, QUOTE);
    assert_eq!(
        ann.anchor.start,
        old_start + "A Much Longer Parking Essay Title".len() - "Parking Essay".len()
    );
    assert_eq!(ann.state, State::Open);
    let now = ws.text(&path).unwrap();
    let chars: String = now
        .chars()
        .skip(ann.anchor.start)
        .take(ann.anchor.end - ann.anchor.start)
        .collect();
    assert_eq!(chars, QUOTE);

    // Append-only: the old log is a prefix of the new one.
    let after = log(&vault, &id);
    assert!(after.starts_with(&before));
    assert_eq!(after.lines().count(), 3, "home + created + reanchored");
}

#[test]
fn deleting_the_quoted_text_detaches_without_deleting() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    let ann_id = annotate(&mut ws);
    let id = note_id(&ws);
    let before = log(&vault, &id);
    let path = p(ESSAY_PATH);

    let i = block_with(ws.text(&path).unwrap(), "Developers will build");
    let events = block_on(ws.apply_block_edit(&path, i, "Scrap the mandates.")).unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::StateChanged {
            state: State::Detached,
            ..
        }
    )));

    let anns = block_on(ws.annotations(&path)).unwrap();
    assert_eq!(anns.len(), 1, "never silently deleted");
    assert_eq!(anns[0].id, ann_id);
    assert_eq!(anns[0].state, State::Detached);
    assert_eq!(anns[0].anchor.exact, QUOTE, "the original quote is kept");

    let after = log(&vault, &id);
    assert!(after.starts_with(&before));
    assert!(after.lines().count() > before.lines().count());
    assert!(!after.contains("\"deleted\""));
}

#[test]
fn restoring_the_text_reattaches() {
    let mut ws = open(fixture());
    annotate(&mut ws);
    let path = p(ESSAY_PATH);
    let original = ws.text(&path).unwrap().to_owned();
    let i = block_with(&original, "Developers will build");
    let old_block = delu_md::parse(&original).blocks()[i].text.clone();
    block_on(ws.apply_block_edit(&path, i, "Scrap the mandates.")).unwrap();
    assert_eq!(
        block_on(ws.annotations(&path)).unwrap()[0].state,
        State::Detached
    );
    block_on(ws.apply_block_edit(&path, i, &old_block)).unwrap();
    let ann = &block_on(ws.annotations(&path)).unwrap()[0];
    assert_eq!(ann.state, State::Open);
    assert_eq!(ann.anchor.exact, QUOTE);
}

#[test]
fn external_edits_remap_annotations() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    annotate(&mut ws);
    let path = p(ESSAY_PATH);
    let old = ws.text(&path).unwrap().to_owned();

    // Another tool prepends a paragraph.
    let new = old.replacen(
        "# Parking Essay\n",
        "# Parking Essay\n\nAn editor's note added elsewhere.\n",
        1,
    );
    vault.put(ESSAY_PATH, &new).unwrap();
    let events = block_on(ws.external_change(&path, new.as_bytes())).unwrap();
    assert!(matches!(events.as_slice(), [Event::Reanchored { .. }]));
    assert_eq!(ws.text(&path), Some(new.as_str()));
    let ann = &block_on(ws.annotations(&path)).unwrap()[0];
    assert_eq!(ann.anchor.exact, QUOTE);
    assert_eq!(ann.state, State::Open);

    // An unchanged file is a no-op.
    assert_eq!(
        block_on(ws.external_change(&path, new.as_bytes()))
            .unwrap()
            .len(),
        0
    );

    // The quote is removed in another tool.
    let gone = new.replace(QUOTE, "something else entirely");
    vault.put(ESSAY_PATH, &gone).unwrap();
    block_on(ws.external_change(&path, gone.as_bytes())).unwrap();
    let ann = &block_on(ws.annotations(&path)).unwrap()[0];
    assert_ne!(
        ann.state,
        State::Open,
        "edited-away text is not shown as a clean match"
    );
}

#[test]
fn state_changes_and_replies_append_events() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    let ann_id = annotate(&mut ws);
    let id = note_id(&ws);
    let path = p(ESSAY_PATH);

    block_on(ws.set_state(&path, &ann_id, State::Pinned)).unwrap();
    let reply =
        block_on(ws.reply(&path, &ann_id, Author::User, "Fair, but tenants do pay.")).unwrap();
    block_on(ws.set_state(&path, &ann_id, State::Dismissed)).unwrap();

    let ann = &block_on(ws.annotations(&path)).unwrap()[0];
    assert_eq!(ann.state, State::Dismissed);
    assert_eq!(ann.replies.len(), 1);
    assert_eq!(ann.replies[0].id, reply);
    assert_eq!(ann.replies[0].body, "Fair, but tenants do pay.");
    assert_eq!(ann.replies[0].author, Author::User);
    assert_eq!(ann.updated_at, 1_000);

    assert_eq!(
        log(&vault, &id).lines().count(),
        5,
        "home + created + reply + edit + state"
    );
    // The note text only ever got the id line.
    assert_eq!(
        vault
            .get_string(ESSAY_PATH)
            .unwrap()
            .matches("Developers")
            .count(),
        1
    );
}

#[test]
fn unknown_targets_and_bad_ranges_are_errors() {
    let mut ws = open(fixture());
    let path = p(ESSAY_PATH);
    let bogus = delu_core::AnnotationId::new("nope");
    // No id yet, so no annotation can exist.
    assert!(matches!(
        block_on(ws.set_state(&path, &bogus, State::Pinned)),
        Err(Error::NoSuchAnnotation(_))
    ));
    annotate(&mut ws);
    assert!(matches!(
        block_on(ws.set_state(&path, &bogus, State::Pinned)),
        Err(Error::NoSuchAnnotation(_))
    ));
    assert!(matches!(
        block_on(ws.reply(&path, &bogus, Author::User, "x")),
        Err(Error::NoSuchAnnotation(_))
    ));
    assert!(matches!(
        block_on(ws.set_state(&p("nope.md"), &bogus, State::Pinned)),
        Err(Error::NoSuchNote(_))
    ));
    assert!(matches!(
        block_on(ws.annotations(&p("nope.md"))),
        Err(Error::NoSuchNote(_))
    ));

    let len = ws.text(&p("Home.md")).unwrap().chars().count();
    for (s, e) in [(5, 5), (6, 5), (0, len + 1)] {
        let n = NewAnnotation::new(Kind::Comment, Author::User, s, e);
        let r = block_on(ws.add_annotation(&p("Home.md"), n));
        assert!(matches!(r, Err(Error::InvalidRange { .. })), "{s}..{e}");
    }
    assert!(
        ws.note(&p("Home.md")).unwrap().id.is_none(),
        "a rejected range writes nothing"
    );
}

#[test]
fn annotations_survive_a_rename_and_a_reopen() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    annotate(&mut ws);
    let to = p("Essays/Parking.md");
    block_on(ws.rename_note(&p(ESSAY_PATH), &to)).unwrap();
    assert_eq!(block_on(ws.annotations(&to)).unwrap().len(), 1);

    let reopened = open(vault);
    let anns = block_on(reopened.annotations(&to)).unwrap();
    assert_eq!(anns.len(), 1);
    assert_eq!(anns[0].anchor.exact, QUOTE);
    assert_eq!(
        anns[0].author,
        Author::Ai {
            model: "mock".into()
        }
    );
}

#[test]
fn corrupt_log_lines_are_skipped_not_fatal() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    annotate(&mut ws);
    let id = note_id(&ws);
    let path = format!(".delu/annotations/{id}.jsonl");
    block_on(delu_core::Vault::append(&vault, &p(&path), b"{not json\n")).unwrap();
    assert_eq!(block_on(ws.annotations(&p(ESSAY_PATH))).unwrap().len(), 1);
}

fn assert_structured(a: &delu_core::Annotation) {
    assert_eq!(a.fallacy_name.as_deref(), Some("hasty_generalisation"));
    assert_eq!(
        a.question_for_author.as_deref(),
        Some("How many cases did you check?")
    );
    assert_eq!(a.sources.len(), 1);
    assert_eq!(a.sources[0].note_id.as_str(), "01EARLIER");
    assert_eq!(a.sources[0].block_id.as_str(), "p2");
    assert_eq!(
        a.sources[0].quote,
        "Minimum parking mandates raise housing costs."
    );
}

#[test]
fn ai_fields_are_stored_as_fields_and_survive_a_reload() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    let (s, e) = span(ws.text(&p(ESSAY_PATH)).unwrap(), QUOTE);
    let mut n = NewAnnotation::new(
        Kind::Fallacy,
        Author::Ai {
            model: "mock".into(),
        },
        s,
        e,
    );
    n.title = "Hasty generalisation".into();
    n.fallacy_name = Some("hasty_generalisation".into());
    n.question_for_author = Some("How many cases did you check?".into());
    n.sources = vec![SourceQuote {
        note_id: NoteId::new("01EARLIER"),
        block_id: BlockId::new("p2"),
        quote: "Minimum parking mandates raise housing costs.".into(),
    }];
    block_on(ws.add_annotation(&p(ESSAY_PATH), n)).unwrap();

    let in_session = block_on(ws.annotations(&p(ESSAY_PATH))).unwrap();
    assert_eq!(in_session.len(), 1);
    assert_structured(&in_session[0]);

    // A fresh workspace reads the fields back from the JSONL log alone.
    let reopened = open(vault);
    let anns = block_on(reopened.annotations(&p(ESSAY_PATH))).unwrap();
    assert_eq!(anns.len(), 1);
    assert_structured(&anns[0]);
    assert_eq!(anns[0].title, "Hasty generalisation");
}

#[test]
fn a_plain_annotation_stores_no_ai_fields() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    annotate(&mut ws);
    let id = note_id(&ws);
    // Unset optional fields are left out of the log. `sources` is always written, as an
    // empty list, matching the format in the brief.
    let line = log(&vault, &id);
    assert!(!line.contains("fallacy_name") && !line.contains("question_for_author"));
    assert!(line.contains("\"sources\":[]"));

    let reopened = open(vault);
    let anns = block_on(reopened.annotations(&p(ESSAY_PATH))).unwrap();
    assert_eq!(anns[0].fallacy_name, None);
    assert_eq!(anns[0].question_for_author, None);
    assert_eq!(anns[0].sources, Vec::new());
}

fn highlight(ws: &mut common::Ws) -> delu_core::AnnotationId {
    let (s, e) = span(ws.text(&p(ESSAY_PATH)).unwrap(), QUOTE);
    block_on(ws.add_annotation(
        &p(ESSAY_PATH),
        NewAnnotation::new(Kind::Highlight, Author::User, s, e),
    ))
    .unwrap()
}

#[test]
fn a_highlight_lives_in_the_sidecar_and_can_be_toggled_off() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    let path = p(ESSAY_PATH);
    let id = highlight(&mut ws);
    let note = note_id(&ws);
    assert!(log(&vault, &note).contains("\"kind\":\"highlight\""));
    // the note body only gained its id line
    assert_eq!(
        vault.get_string(ESSAY_PATH).unwrap(),
        ESSAY.replace("policy]\n", &format!("policy]\ndelu-id: {note}\n"))
    );
    let anns = block_on(ws.annotations(&path)).unwrap();
    assert_eq!(
        (anns[0].kind, anns[0].author.clone()),
        (Kind::Highlight, Author::User)
    );
    block_on(ws.delete_annotation(&path, &id)).unwrap();
    assert_eq!(block_on(ws.annotations(&path)).unwrap().len(), 0);
    assert!(matches!(
        block_on(ws.delete_annotation(&path, &id)),
        Err(Error::NoSuchAnnotation(_))
    ));
}

#[test]
fn only_the_users_own_notes_can_be_edited() {
    let vault = fixture();
    let mut ws = open(vault);
    let path = p(ESSAY_PATH);
    let ai = annotate(&mut ws);
    assert!(matches!(
        block_on(ws.edit_annotation(&path, &ai, "mine now")),
        Err(Error::NotYours(_))
    ));
    let (s, e) = span(ws.text(&path).unwrap(), QUOTE);
    let mut n = NewAnnotation::new(Kind::Comment, Author::User, s, e);
    n.body = "first thought".into();
    let mine = block_on(ws.add_annotation(&path, n)).unwrap();
    block_on(ws.edit_annotation(&path, &mine, "second thought")).unwrap();
    let anns = block_on(ws.annotations(&path)).unwrap();
    let got = anns.iter().find(|a| a.id == mine).unwrap();
    assert_eq!(got.body, "second thought");
    assert_eq!(
        anns.iter().find(|a| a.id == ai).unwrap().body,
        "This holds only if tenants pay."
    );
}

#[test]
fn a_detached_highlight_can_be_reattached_to_new_text() {
    let vault = fixture();
    let mut ws = open(vault);
    let path = p(ESSAY_PATH);
    let id = highlight(&mut ws);
    // delete the quoted paragraph's words from the note: the highlight detaches
    let text = ws.text(&path).unwrap().to_owned();
    let gone = text.replace(QUOTE, "");
    block_on(ws.external_change(&path, gone.as_bytes())).unwrap();
    let a = &block_on(ws.annotations(&path)).unwrap()[0];
    assert_eq!(a.state, State::Detached);
    // re-attach it to the heading text
    let (s, e) = span(ws.text(&path).unwrap(), "Second paragraph");
    block_on(ws.reattach_annotation(&path, &id, s, e)).unwrap();
    let a = &block_on(ws.annotations(&path)).unwrap()[0];
    assert_eq!(
        (a.state, a.anchor.exact.as_str()),
        (State::Open, "Second paragraph")
    );
    // a range outside the note is refused
    assert!(matches!(
        block_on(ws.reattach_annotation(&path, &id, 5, 99_999)),
        Err(Error::InvalidRange { .. })
    ));
}

/// QA3: undoing a text move reattaches the moved run's quotes; a card the user dismissed
/// must stay dismissed (reattach moves the anchor, it does not reopen a decided card).
#[test]
fn reattaching_a_dismissed_annotation_keeps_it_dismissed() {
    let vault = fixture();
    let mut ws = open(vault);
    let path = p(ESSAY_PATH);
    let id = annotate(&mut ws);
    block_on(ws.set_state(&path, &id, State::Dismissed)).unwrap();
    assert_eq!(
        block_on(ws.annotations(&path)).unwrap()[0].state,
        State::Dismissed
    );
    let (s, e) = span(ws.text(&path).unwrap(), QUOTE);
    block_on(ws.reattach_annotation(&path, &id, s, e)).unwrap();
    let a = &block_on(ws.annotations(&path)).unwrap()[0];
    assert_eq!(a.state, State::Dismissed, "reattach must not reopen it");
    assert_eq!(a.anchor.exact, QUOTE, "the anchor still moved");
    // and an accepted card is a decision too: it stays accepted
    block_on(ws.set_state(&path, &id, State::Accepted)).unwrap();
    block_on(ws.reattach_annotation(&path, &id, s, e)).unwrap();
    assert_eq!(
        block_on(ws.annotations(&path)).unwrap()[0].state,
        State::Accepted
    );
}

#[test]
fn an_append_after_a_torn_last_line_keeps_the_new_event() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    let ann_id = annotate(&mut ws);
    let id = note_id(&ws);
    // A crash left half a line at the end of the log, with no newline.
    let path = format!(".delu/annotations/{id}.jsonl");
    let torn = format!(
        "{}{{\"type\":\"created\",\"event_id\":\"half",
        log(&vault, &id)
    );
    vault.put(&path, &torn).unwrap();

    block_on(ws.set_state(&p(ESSAY_PATH), &ann_id, State::Dismissed)).unwrap();

    let anns = block_on(ws.annotations(&p(ESSAY_PATH))).unwrap();
    assert_eq!(anns.len(), 1);
    assert_eq!(anns[0].state, State::Dismissed, "the new event survived");
    let errors = block_on(ws.annotation_log_errors(&p(ESSAY_PATH))).unwrap();
    assert_eq!(
        errors.len(),
        1,
        "only the torn line is unreadable, and it is reported"
    );
}

#[test]
fn a_user_id_that_is_not_file_safe_is_kept_and_its_annotations_stay() {
    let vault = MemoryVault::new();
    let text = "---\nid: my.note\n---\nSome text worth a highlight.\n";
    vault.put("Dotted.md", text).unwrap();
    let mut ws = open(vault.clone());
    let path = p("Dotted.md");
    assert_eq!(
        ws.note(&path).unwrap().id,
        None,
        "not our format, not our id"
    );
    let (s, e) = span(text, "worth a highlight");
    let n = NewAnnotation::new(Kind::Highlight, Author::User, s, e);
    block_on(ws.add_annotation(&path, n)).unwrap();
    // The author's line is byte for byte, and ours sits beside it.
    let after = vault.get_string("Dotted.md").unwrap();
    assert!(after.contains("\nid: my.note\n"), "{after:?}");
    let ours = delu_md::frontmatter_get(&after, "delu-id").expect("our id beside it");
    assert!(delu_md::is_safe_note_id(&ours), "{ours}");
    assert_eq!(
        after.replace(&format!("delu-id: {ours}\n"), ""),
        text,
        "nothing else changed"
    );
    // Reading the spliced note again keeps the annotations reachable.
    block_on(ws.external_change(&path, after.as_bytes())).unwrap();
    assert_eq!(block_on(ws.annotations(&path)).unwrap().len(), 1);
}

/// Ten notes sharing one foreign `id:` (an Obsidian/Zettelkasten habit):
/// opening, repairing, checking one and restarting leave every author's
/// line and every other file byte for byte; only the checked note gains
/// a `delu-id:` beside its own id.
#[test]
fn ten_notes_with_one_foreign_id_are_never_touched() {
    let vault = MemoryVault::new();
    let mut originals = Vec::new();
    for i in 0..10 {
        let text =
            format!("---\nid: 202401011200\n---\n# N{i}\n\nUnique words {i} worth a highlight.\n");
        vault.put(&format!("N{i}.md"), &text).unwrap();
        originals.push(text);
    }
    let mut ws = open(vault.clone());
    let notes: Vec<delu_core::NoteSnapshot> = originals
        .iter()
        .enumerate()
        .map(|(i, text)| delu_core::NoteSnapshot {
            path: p(&format!("N{i}.md")),
            text: text.clone(),
            modified: 0,
        })
        .collect();
    assert!(
        delu_core::plan_repairs(&notes, &[]).is_empty(),
        "a foreign id: is never ours to repair"
    );
    for (i, text) in originals.iter().enumerate() {
        assert_eq!(vault.get_string(&format!("N{i}.md")).unwrap(), *text);
    }
    assert_eq!(ws.duplicate_note_ids().len(), 0);
    // Check one (a highlight is its first question).
    let checked = p("N3.md");
    let (s, e) = span(&originals[3], "worth a highlight");
    block_on(ws.add_annotation(
        &checked,
        NewAnnotation::new(Kind::Highlight, Author::User, s, e),
    ))
    .unwrap();
    for (i, text) in originals.iter().enumerate() {
        let now = vault.get_string(&format!("N{i}.md")).unwrap();
        if i == 3 {
            assert!(now.contains("\nid: 202401011200\n"), "{now:?}");
            assert!(
                delu_md::frontmatter_get(&now, "delu-id").is_some(),
                "{now:?}"
            );
        } else {
            assert_eq!(now, *text, "note {i} untouched");
        }
    }
    // Restart: same picture.
    let ws2 = open(vault.clone());
    assert_eq!(block_on(ws2.annotations(&checked)).unwrap().len(), 1);
    assert_eq!(ws2.note(&p("N4.md")).unwrap().id, None);
    for (i, text) in originals.iter().enumerate() {
        if i != 3 {
            assert_eq!(vault.get_string(&format!("N{i}.md")).unwrap(), *text);
        }
    }
}

#[test]
fn two_notes_with_one_id_are_reported_and_not_reanchored_over_each_other() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    annotate(&mut ws);
    let id = note_id(&ws);
    let copy = vault.get_string(ESSAY_PATH).unwrap();
    vault.put("Essays/Parking Essay copy.md", &copy).unwrap();
    let copy_path = p("Essays/Parking Essay copy.md");
    block_on(ws.external_change(&copy_path, copy.as_bytes())).unwrap();
    let dups = ws.duplicate_note_ids();
    assert_eq!(dups.len(), 1);
    assert_eq!(dups[0].0.as_str(), id);
    assert_eq!(dups[0].1.len(), 2);
    // Editing the copy away from the quote must not detach the original's annotation.
    let edited = copy.replace(QUOTE, "nothing like it at all");
    let events = block_on(ws.external_change(&copy_path, edited.as_bytes())).unwrap();
    assert_eq!(events.len(), 0, "{events:?}");
    let anns = block_on(ws.annotations(&p(ESSAY_PATH))).unwrap();
    assert_eq!(anns[0].state, State::Open);
}
/// The note holding the quotes keeps the id (and its log); a copy edited
/// away from the quotes loses only its `id:` line; when no note holds them
/// the older file wins; a loser mints fresh when annotated; a repair
/// changes nothing the second time.
#[test]
fn plan_strips_the_copy_and_keeps_the_quote_holder() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    annotate(&mut ws);
    let id = note_id(&ws);
    let copy_path = p("Essays/Parking Essay copy.md");
    let edited = vault
        .get_string(ESSAY_PATH)
        .unwrap()
        .replace(QUOTE, "nothing like it at all");
    vault.put("Essays/Parking Essay copy.md", &edited).unwrap();
    block_on(ws.external_change(&copy_path, edited.as_bytes())).unwrap();
    assert_eq!(ws.duplicate_note_ids().len(), 1);

    // The duplicate now shares a delu-id (annotate minted under delu-id).
    let notes = vec![
        delu_core::NoteSnapshot {
            path: p(ESSAY_PATH),
            text: vault.get_string(ESSAY_PATH).unwrap(),
            modified: 0,
        },
        delu_core::NoteSnapshot {
            path: copy_path.clone(),
            text: edited.clone(),
            modified: 0,
        },
    ];
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new(&id),
        text: log(&vault, &id),
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert!(
        plan.actions
            .contains(&delu_core::RepairAction::StripDeluId {
                path: copy_path.clone()
            }),
        "{plan:?}"
    );
    assert!(
        !plan.actions.iter().any(
            |a| matches!(a, delu_core::RepairAction::StripDeluId { path } if *path == p(ESSAY_PATH))
        ),
        "the holder keeps its id"
    );
}

/// When no note holds the quotes, the older file keeps the id.
#[test]
fn plan_falls_back_to_the_older_file_when_no_note_holds_the_quotes() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    annotate(&mut ws);
    let id = note_id(&ws);
    let copy = vault.get_string(ESSAY_PATH).unwrap();
    let copy_path = p("Essays/Parking Essay copy.md");
    vault.put("Essays/Parking Essay copy.md", &copy).unwrap();
    block_on(ws.external_change(&copy_path, copy.as_bytes())).unwrap();
    let away = copy.replace(QUOTE, "nothing like it at all");
    block_on(ws.external_change(&p(ESSAY_PATH), away.as_bytes())).unwrap();
    block_on(ws.external_change(&copy_path, away.as_bytes())).unwrap();
    let notes = vec![
        delu_core::NoteSnapshot {
            path: p(ESSAY_PATH),
            text: away.clone(),
            modified: 100,
        },
        delu_core::NoteSnapshot {
            path: copy_path.clone(),
            text: away,
            modified: 200,
        },
    ];
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new(&id),
        text: log(&vault, &id),
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert!(
        plan.actions
            .contains(&delu_core::RepairAction::StripDeluId { path: copy_path }),
        "{plan:?}"
    );
}

fn with_home(log_text: &str, path: &str) -> String {
    let ev = delu_annot::Event::Home {
        event_id: "01ARZ3NDEKTSV4RRFFQ69G5FBW".into(),
        at: 1_700_000_100_000,
        path: path.to_owned(),
    };
    format!("{log_text}{}", delu_annot::to_jsonl(&[ev]).unwrap())
}

fn apply_plan_for_test(ws: &mut common::Ws, plan: &delu_core::RepairPlan) {
    for action in &plan.actions {
        match action {
            delu_core::RepairAction::AssignDeluId { path, id } => {
                block_on(ws.set_own_id_line(path, Some(id))).unwrap();
            }
            delu_core::RepairAction::StripDeluId { path } => {
                block_on(ws.set_own_id_line(path, None)).unwrap();
            }
            delu_core::RepairAction::MoveCard {
                annotation,
                from,
                to,
            } => {
                block_on(ws.record_move(from, annotation, to)).unwrap();
            }
            delu_core::RepairAction::Reattach { log, id, anchor } => {
                block_on(ws.record_reattach(log, id, anchor)).unwrap();
            }
            delu_core::RepairAction::RecordHome { log, path } => {
                block_on(ws.record_home(log, path)).unwrap();
            }
        }
    }
}

/// One log holding two notes' cards: the keeper's card stays (its wrong
/// Detached re-attaches), the other card moves to its own note's mint.

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one damaged-library scenario end to end: build, damage, plan, apply, settle"
)]
fn plan_splits_two_notes_cards_and_undoes_a_wrong_detach() {
    let vault = MemoryVault::new();
    let a_text = "---\ndelu-id: 00000000000009515GDCKH559V\n---\n# A\n\nAlpha quote lives here.\n";
    let b_text = "# B\n\nBeta quote lives here.\n";
    vault.put("A.md", a_text).unwrap();
    vault.put("B.md", b_text).unwrap();
    let mut ws = open(vault.clone());
    let (s, e) = span(a_text, "Alpha quote");
    let qa = block_on(ws.add_annotation(
        &p("A.md"),
        NewAnnotation::new(Kind::Comment, Author::User, s, e),
    ))
    .unwrap();
    let (s, e) = span(b_text, "Beta quote");
    let qb = block_on(ws.add_annotation(
        &p("B.md"),
        NewAnnotation::new(Kind::Comment, Author::User, s, e),
    ))
    .unwrap();
    // B's card sits in B's own minted log; giving B the shared delu-id
    // line after the fact makes B a duplicate carrier with the card in
    // the wrong log — the damaged state the plan repairs. (Annotating B
    // while duplicated would mint fresh instead of filing under K.)
    let b_bare = b_text;
    let b_mint = ws.note(&p("B.md")).unwrap().id.clone().unwrap();
    let b_shared = delu_md::frontmatter_set(b_bare, "delu-id", "00000000000009515GDCKH559V");
    vault.put("B.md", &b_shared).unwrap();
    block_on(ws.external_change(&p("B.md"), b_shared.as_bytes())).unwrap();
    assert!(ws.note(&p("B.md")).unwrap().id.is_some());
    block_on(ws.set_state(&p("A.md"), &qa, State::Detached)).unwrap();
    let log_before = log(&vault, "00000000000009515GDCKH559V");

    let notes = vec![
        delu_core::NoteSnapshot {
            path: p("A.md"),
            text: a_text.into(),
            modified: 0,
        },
        delu_core::NoteSnapshot {
            path: p("B.md"),
            text: b_shared.clone(),
            modified: 0,
        },
    ];
    let logs = vec![
        delu_core::LogSnapshot {
            id: delu_core::NoteId::new("00000000000009515GDCKH559V"),
            text: log_before.clone(),
            home_ok: true,
            gone: false,
        },
        delu_core::LogSnapshot {
            id: b_mint.clone(),
            text: log(&vault, b_mint.as_str()),
            home_ok: true,
            gone: false,
        },
    ];
    let plan = delu_core::plan_repairs(&notes, &logs);
    apply_plan_for_test(&mut ws, &plan);

    let a_anns = block_on(ws.annotations(&p("A.md"))).unwrap();
    assert_eq!(a_anns.len(), 1);
    assert_eq!(a_anns[0].id, qa);
    assert_eq!(a_anns[0].state, State::Open, "the wrong detach is undone");
    let b_id = ws.note(&p("B.md")).unwrap().id.clone().unwrap();
    assert!(b_id.as_str().starts_with("mv-"), "{b_id}");
    let b_anns = block_on(ws.annotations(&p("B.md"))).unwrap();
    assert_eq!(b_anns.len(), 1);
    assert_eq!(b_anns[0].id, qb);
    assert_eq!(b_anns[0].note_id, b_id);
    assert_eq!(b_anns[0].state, State::Open);
    // Append-only: both source logs keep their original Created lines;
    // the move appended a Deleted to B's minted log.
    let log_after = log(&vault, "00000000000009515GDCKH559V");
    for line in log_before.lines() {
        assert!(log_after.contains(line), "kept: {line}");
    }
    assert!(
        log(&vault, b_mint.as_str()).contains("\"deleted\""),
        "B's minted log gained the Deleted"
    );
    // A second plan over the repaired state is empty.
    let notes2 = vec![
        delu_core::NoteSnapshot {
            path: p("A.md"),
            text: vault.get_string("A.md").unwrap(),
            modified: 0,
        },
        delu_core::NoteSnapshot {
            path: p("B.md"),
            text: vault.get_string("B.md").unwrap(),
            modified: 0,
        },
    ];
    let logs2 = vec![
        delu_core::LogSnapshot {
            id: delu_core::NoteId::new("00000000000009515GDCKH559V"),
            text: log(&vault, "00000000000009515GDCKH559V"),
            home_ok: true,
            gone: false,
        },
        delu_core::LogSnapshot {
            id: b_id.clone(),
            text: log(&vault, b_id.as_str()),
            home_ok: true,
            gone: false,
        },
    ];
    let plan2 = delu_core::plan_repairs(&notes2, &logs2);
    // Only settling the moved card's new home may remain.
    apply_plan_for_test(&mut ws, &plan2);
    let notes3 = vec![
        delu_core::NoteSnapshot {
            path: p("A.md"),
            text: vault.get_string("A.md").unwrap(),
            modified: 0,
        },
        delu_core::NoteSnapshot {
            path: p("B.md"),
            text: vault.get_string("B.md").unwrap(),
            modified: 0,
        },
    ];
    let logs3 = vec![
        delu_core::LogSnapshot {
            id: delu_core::NoteId::new("00000000000009515GDCKH559V"),
            text: log(&vault, "00000000000009515GDCKH559V"),
            home_ok: true,
            gone: false,
        },
        delu_core::LogSnapshot {
            id: b_id.clone(),
            text: log(&vault, b_id.as_str()),
            home_ok: true,
            gone: false,
        },
    ];
    assert!(
        delu_core::plan_repairs(&notes3, &logs3).is_empty(),
        "settled after recording the new home"
    );
}

/// An orphan log whose cards' words live in two notes: adoption must not
/// attach the shared card through the keeper chosen by the other card.
#[test]
fn plan_never_attaches_a_multi_home_card_by_adoption() {
    let vault = MemoryVault::new();
    vault
        .put(
            "Keeper.md",
            "# K\n\nUnique keeper words and the shared sentence.\n",
        )
        .unwrap();
    vault
        .put("Other.md", "# O\n\nThe shared sentence lives here too.\n")
        .unwrap();
    // Hand-build the orphan log through a temporary holder note.
    vault.put("Tmp.md", "---\ndelu-id: 00000000000009515GDCKH559V\n---\nUnique keeper words and the shared sentence.\n").unwrap();
    let mut ws = open(vault.clone());
    let t = vault.get_string("Tmp.md").unwrap();
    let (s, e) = span(&t, "Unique keeper words");
    block_on(ws.add_annotation(
        &p("Tmp.md"),
        NewAnnotation::new(Kind::Comment, Author::User, s, e),
    ))
    .unwrap();
    let (s, e) = span(&t, "shared sentence");
    block_on(ws.add_annotation(
        &p("Tmp.md"),
        NewAnnotation::new(Kind::Comment, Author::User, s, e),
    ))
    .unwrap();
    let notes = vec![
        delu_core::NoteSnapshot {
            path: p("Keeper.md"),
            text: vault.get_string("Keeper.md").unwrap(),
            modified: 0,
        },
        delu_core::NoteSnapshot {
            path: p("Other.md"),
            text: vault.get_string("Other.md").unwrap(),
            modified: 0,
        },
    ];
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new("00000000000009515GDCKH559V"),
        text: log(&vault, "00000000000009515GDCKH559V"),
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    // No adoption: the shared card would attach to Keeper through the
    // unique card. The unique card moves; the shared one stays orphaned.
    assert!(
        !plan.actions.iter().any(|a| matches!(a, delu_core::RepairAction::AssignDeluId { id, .. } if id.as_str() == "00000000000009515GDCKH559V")),
        "{plan:?}"
    );
    let moves: Vec<_> = plan
        .actions
        .iter()
        .filter(|a| matches!(a, delu_core::RepairAction::MoveCard { .. }))
        .collect();
    assert_eq!(moves.len(), 1, "{plan:?}");
}

/// The same damaged library planned on two devices: identical plans,
/// identical splices, no conflict copies.
#[test]
fn two_devices_planning_the_same_library_converge() {
    const K: &str = "00000000000009515GDCKH559V";
    let build = || {
        let vault = MemoryVault::new();
        let a_text = format!("---\ndelu-id: {K}\n---\n# A\n\nAlpha quote lives here.\n");
        let b_text = "# B\n\nBeta quote lives here.\n";
        vault.put("A.md", &a_text).unwrap();
        vault.put("B.md", b_text).unwrap();
        let mut ws = open(vault.clone());
        let (s, e) = span(&a_text, "Alpha quote");
        block_on(ws.add_annotation(
            &p("A.md"),
            NewAnnotation::new(Kind::Comment, Author::User, s, e),
        ))
        .unwrap();
        let (s, e) = span(b_text, "Beta quote");
        block_on(ws.add_annotation(
            &p("B.md"),
            NewAnnotation::new(Kind::Comment, Author::User, s, e),
        ))
        .unwrap();
        let b_mint = ws.note(&p("B.md")).unwrap().id.clone().unwrap();
        let shared = delu_md::frontmatter_set(b_text, "delu-id", K);
        vault.put("B.md", &shared).unwrap();
        block_on(ws.external_change(&p("B.md"), shared.as_bytes())).unwrap();
        let notes = vec![
            delu_core::NoteSnapshot {
                path: p("A.md"),
                text: vault.get_string("A.md").unwrap(),
                modified: 0,
            },
            delu_core::NoteSnapshot {
                path: p("B.md"),
                text: vault.get_string("B.md").unwrap(),
                modified: 0,
            },
        ];
        let logs = vec![
            delu_core::LogSnapshot {
                id: delu_core::NoteId::new(K),
                text: log(&vault, K),
                home_ok: true,
                gone: false,
            },
            delu_core::LogSnapshot {
                id: b_mint.clone(),
                text: log(&vault, b_mint.as_str()),
                home_ok: true,
                gone: false,
            },
        ];
        delu_core::plan_repairs(&notes, &logs)
    };
    let (pa, pb) = (build(), build());
    assert_eq!(pa, pb, "one deterministic plan on both devices");
    assert!(pa.actions.iter().any(|a| matches!(a, delu_core::RepairAction::AssignDeluId { path, .. } if path.as_str() == "B.md")));
}

/// A large healthy library: the plan is empty.
#[test]
fn plan_on_a_large_healthy_library_is_empty() {
    let vault = MemoryVault::new();
    let mut notes = Vec::new();
    let mut logs = Vec::new();
    let mut ws_texts: Vec<(String, String)> = Vec::new();
    for i in 0..5000u64 {
        let id_line = format!(
            "delu-id: {}\n",
            delu_ports::ulid(1_700_000_000_000 + i, u128::from(i))
        );
        let text = format!("---\n{id_line}---\n# N{i}\n\nUnique words number {i} for searching.\n");
        vault.put(&format!("N{i}.md"), &text).unwrap();
        ws_texts.push((format!("N{i}.md"), text));
    }
    let mut ws = open(vault.clone());
    for (i, _) in ws_texts.iter().enumerate().step_by(10) {
        let path = format!("N{i}.md");
        let text = vault.get_string(&path).unwrap();
        let (s, e) = span(&text, "Unique words");
        block_on(ws.add_annotation(
            &p(&path),
            NewAnnotation::new(Kind::Comment, Author::User, s, e),
        ))
        .unwrap();
    }
    // The first-open pass records each annotated lone carrier's home
    // (first annotations on file-carried ids write no Home themselves).
    for i in (0..5000u64).step_by(10) {
        let id = delu_ports::ulid(1_700_000_000_000 + i, u128::from(i));
        block_on(ws.record_home(&delu_core::NoteId::new(&id), &p(&format!("N{i}.md")))).unwrap();
    }
    for (path, text) in &ws_texts {
        notes.push(delu_core::NoteSnapshot {
            path: p(path),
            text: text.clone(),
            modified: 0,
        });
    }
    for i in (0..5000u64).step_by(10) {
        let id = delu_ports::ulid(1_700_000_000_000 + i, u128::from(i));
        logs.push(delu_core::LogSnapshot {
            id: delu_core::NoteId::new(&id),
            text: log(&vault, &id),
            home_ok: true,
            gone: false,
        });
    }
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert!(plan.is_empty(), "{plan:?}");
}

/// Finder copies keep the original's modification time, so time ties and
/// the quote is in every carrier: the base name must win over copy names
/// (`x copy`, `x copy 2`) whatever the snapshot order.
#[test]
fn plan_dup_equal_times_keeps_the_base_name_over_finder_copies() {
    let vault = MemoryVault::new();
    let text = "---\ndelu-id: 00000000000009515GDCKH559V\n---\n# Inbox test three\n\nShops should open on Sundays.\n";
    vault.put("Inbox test three.md", text).unwrap();
    let mut ws = open(vault.clone());
    let (hs, he) = span(text, "Shops should open");
    block_on(ws.add_annotation(
        &p("Inbox test three.md"),
        NewAnnotation::new(Kind::Question, Author::User, hs, he),
    ))
    .unwrap();
    let make = |path: &str| delu_core::NoteSnapshot {
        path: p(path),
        text: text.to_string(),
        modified: 100,
    };
    // Copies first: snapshot order must not elect the keeper.
    let notes = vec![
        make("Inbox test three copy 2.md"),
        make("Inbox test three copy.md"),
        make("Inbox test three.md"),
    ];
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new("00000000000009515GDCKH559V"),
        text: log(&vault, "00000000000009515GDCKH559V"),
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert!(
        plan.actions
            .contains(&delu_core::RepairAction::StripDeluId {
                path: p("Inbox test three copy.md")
            }),
        "{plan:?}"
    );
    assert!(
        plan.actions
            .contains(&delu_core::RepairAction::StripDeluId {
                path: p("Inbox test three copy 2.md")
            }),
        "{plan:?}"
    );
    assert!(
        !plan.actions.iter().any(|a| matches!(
            a,
            delu_core::RepairAction::StripDeluId { path } if path.as_str() == "Inbox test three.md"
        )),
        "the original keeps the id: {plan:?}"
    );
}

/// A card a mirror id-line strip marked stale, whose quoted words never
/// changed, goes back to Open by re-attach in its holder's log.
#[test]
fn plan_reattaches_a_stale_card_whose_words_are_unchanged() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    annotate(&mut ws);
    let id = note_id(&ws);
    let ann = block_on(ws.annotations(&p(ESSAY_PATH))).unwrap()[0].clone();
    block_on(ws.set_state(&p(ESSAY_PATH), &ann.id, State::Stale)).unwrap();
    let notes = vec![delu_core::NoteSnapshot {
        path: p(ESSAY_PATH),
        text: vault.get_string(ESSAY_PATH).unwrap(),
        modified: 0,
    }];
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new(&id),
        text: log(&vault, &id),
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert!(
        plan.actions.iter().any(|a| matches!(
            a,
            delu_core::RepairAction::Reattach { log, id: aid, .. } if log.as_str() == id && *aid == ann.id
        )),
        "{plan:?}"
    );
    apply_plan_for_test(&mut ws, &plan);
    let after = block_on(ws.annotations(&p(ESSAY_PATH))).unwrap();
    assert_eq!(after[0].state, State::Open);
}

/// Incumbent path gone (the original was renamed while the app was
/// closed): fall through to the copy-name tie-break at equal times.
#[test]
fn plan_dup_gone_incumbent_falls_back_to_the_base_name() {
    let vault = MemoryVault::new();
    let text = "---\ndelu-id: 00000000000009515GDCKH559V\n---\n# Old name\n\nShops should open on Sundays.\n";
    vault.put("Old name.md", text).unwrap();
    let mut ws = open(vault.clone());
    let (hs, he) = span(text, "Shops should open");
    block_on(ws.add_annotation(
        &p("Old name.md"),
        NewAnnotation::new(Kind::Question, Author::User, hs, he),
    ))
    .unwrap();
    let make = |path: &str| delu_core::NoteSnapshot {
        path: p(path),
        text: text.to_string(),
        modified: 100,
    };
    let notes = vec![make("Old name copy.md"), make("Renamed note.md")];
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new("00000000000009515GDCKH559V"),
        text: log(&vault, "00000000000009515GDCKH559V"),
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert!(
        plan.actions
            .contains(&delu_core::RepairAction::StripDeluId {
                path: p("Old name copy.md")
            }),
        "{plan:?}"
    );
    assert!(
        !plan.actions.iter().any(|a| matches!(
            a,
            delu_core::RepairAction::StripDeluId { path } if path.as_str() == "Renamed note.md"
        )),
        "the renamed original (not a copy name) keeps the id: {plan:?}"
    );
}

/// Home first, always: even when the original was edited after the copy
/// (newer time) and even when its sentence was deleted from it (the copy
/// is then the unique quote holder) — the card stays home, Detached.
#[test]
fn plan_dup_home_wins_when_the_original_was_edited_after_copying() {
    let vault = MemoryVault::new();
    let text = "---\ndelu-id: 00000000000009515GDCKH559V\n---\n# Inbox test three\n\nShops should open on Sundays.\n";
    vault.put("Inbox test three.md", text).unwrap();
    let mut ws = open(vault.clone());
    let (hs, he) = span(text, "Shops should open");
    block_on(ws.add_annotation(
        &p("Inbox test three.md"),
        NewAnnotation::new(Kind::Question, Author::User, hs, he),
    ))
    .unwrap();
    let edited = text.replace(
        "Shops should open on Sundays.",
        "Shops may open when they like.",
    );
    let make = |path: &str, t: &str, modified: u64| delu_core::NoteSnapshot {
        path: p(path),
        text: t.to_string(),
        modified,
    };
    let notes = vec![
        make("Inbox test three copy.md", text, 100),
        make("Inbox test three.md", &edited, 200),
    ];
    let base = log(&vault, "00000000000009515GDCKH559V");
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new("00000000000009515GDCKH559V"),
        text: with_home(&base, "Inbox test three.md"),
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert!(
        plan.actions
            .contains(&delu_core::RepairAction::StripDeluId {
                path: p("Inbox test three copy.md")
            }),
        "{plan:?}"
    );
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, delu_core::RepairAction::MoveCard { .. })),
        "the card stays home (Detached there), never moves to the copy: {plan:?}"
    );
    assert!(
        !plan.actions.iter().any(|a| matches!(
            a,
            delu_core::RepairAction::StripDeluId { path } if path.as_str() == "Inbox test three.md"
        )),
        "{plan:?}"
    );
}

/// A lone carrier whose log records no (or a stale) home becomes the
/// home: one `RecordHome`, nothing else.
#[test]
fn plan_lone_carrier_becomes_the_home() {
    let vault = MemoryVault::new();
    let text =
        "---\ndelu-id: 00000000000009515GDCKH559V\n---\n# Solo\n\nShops should open on Sundays.\n";
    vault.put("Solo.md", text).unwrap();
    let mut ws = open(vault.clone());
    let (hs, he) = span(text, "Shops should open");
    block_on(ws.add_annotation(
        &p("Solo.md"),
        NewAnnotation::new(Kind::Highlight, Author::User, hs, he),
    ))
    .unwrap();
    // Strip the Home the first annotation recorded: a pre-home-era log.
    let raw = log(&vault, "00000000000009515GDCKH559V");
    let without_home: String = raw
        .lines()
        .filter(|l| !l.contains("\"type\":\"home\""))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let notes = vec![delu_core::NoteSnapshot {
        path: p("Solo.md"),
        text: text.to_string(),
        modified: 0,
    }];
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new("00000000000009515GDCKH559V"),
        text: without_home,
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert_eq!(
        plan.actions,
        vec![delu_core::RepairAction::RecordHome {
            log: delu_core::NoteId::new("00000000000009515GDCKH559V"),
            path: p("Solo.md"),
        }],
        "{plan:?}"
    );
}

/// A note whose file already carries a `delu-id:` but has no log yet: its
/// first annotation must not write `Home` from the (possibly capped)
/// mirror. The full-list plan records the home for the lone carrier.
#[test]
fn first_annotation_with_a_file_id_but_no_log_writes_no_home() {
    let vault = MemoryVault::new();
    let id = "00000000000009515GDCKH559V";
    let text = format!("---\ndelu-id: {id}\n---\n# Solo\n\nShops should open on Sundays.\n");
    vault.put("Solo.md", &text).unwrap();
    let mut ws = open(vault.clone());
    let (hs, he) = span(&text, "Shops should open");
    block_on(ws.add_annotation(
        &p("Solo.md"),
        NewAnnotation::new(Kind::Highlight, Author::User, hs, he),
    ))
    .unwrap();
    let raw = log(&vault, id);
    assert_eq!(raw.lines().count(), 1, "created only, no home: {raw}");
    assert!(!raw.contains("\"type\":\"home\""), "{raw}");
    // The plan over the full list records the lone carrier as home.
    let notes = vec![delu_core::NoteSnapshot {
        path: p("Solo.md"),
        text: text.clone(),
        modified: 0,
    }];
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new(id),
        text: raw,
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert!(
        plan.actions.contains(&delu_core::RepairAction::RecordHome {
            log: delu_core::NoteId::new(id),
            path: p("Solo.md"),
        }),
        "{plan:?}"
    );
}

/// Clock skew: the log's newest Home is ahead of this device's clock. A new
/// Home must be stamped after it, so it counts — and the next plan finds
/// the carrier already home and writes nothing more.
#[test]
fn record_home_stays_ahead_of_a_clock_behind_the_last_home() {
    let vault = MemoryVault::new();
    let id = "00000000000009515GDCKH559V";
    let text = format!("---\ndelu-id: {id}\n---\n# Solo\n\nShops should open on Sundays.\n");
    vault.put("Solo.md", &text).unwrap();
    let mut ws = open(vault.clone()); // clock at 1_000
    let (hs, he) = span(&text, "Shops should open");
    block_on(ws.add_annotation(
        &p("Solo.md"),
        NewAnnotation::new(Kind::Highlight, Author::User, hs, he),
    ))
    .unwrap();
    // Another device, its clock 1,000 s ahead, recorded Home(Old.md) at 2_000.
    let ahead = delu_annot::Event::Home {
        event_id: "01ARZ3NDEKTSV4RRFFQ69G5FBW".into(),
        at: 2_000,
        path: "Old.md".to_owned(),
    };
    let raw = format!(
        "{}{}",
        log(&vault, id),
        delu_annot::to_jsonl(&[ahead]).unwrap()
    );
    vault
        .put(&format!(".delu/annotations/{id}.jsonl"), &raw)
        .unwrap();
    let snap = |text: &str| delu_core::NoteSnapshot {
        path: p("Solo.md"),
        text: text.to_string(),
        modified: 0,
    };
    let plan1 = delu_core::plan_repairs(
        &[snap(&text)],
        &[delu_core::LogSnapshot {
            id: delu_core::NoteId::new(id),
            text: raw,
            home_ok: true,
            gone: false,
        }],
    );
    let record = plan1
        .actions
        .iter()
        .find_map(|a| match a {
            delu_core::RepairAction::RecordHome { log, path } => Some((log.clone(), path.clone())),
            _ => None,
        })
        .expect("first plan records the lone carrier");
    block_on(ws.record_home(&record.0, &record.1)).unwrap();
    let raw = log(&vault, id);
    let events = delu_annot::parse_jsonl(&raw).events;
    assert_eq!(
        delu_annot::home_path(&events),
        Some("Solo.md"),
        "the recording must win over the ahead-clock home: {raw}"
    );
    let plan2 = delu_core::plan_repairs(
        &[snap(&text)],
        &[delu_core::LogSnapshot {
            id: delu_core::NoteId::new(id),
            text: raw.clone(),
            home_ok: true,
            gone: false,
        }],
    );
    assert!(
        !plan2
            .actions
            .iter()
            .any(|a| matches!(a, delu_core::RepairAction::RecordHome { .. })),
        "second plan writes no further home: {plan2:?}"
    );
    assert_eq!(
        raw.lines()
            .filter(|l| l.contains("\"type\":\"home\""))
            .count(),
        2,
        "the ahead home + this recording, no growth on the second plan: {raw}"
    );
}

/// A Home stamped at the largest time saturates instead of overflowing:
/// the next recording still lands (same stamp, larger event id wins).
#[test]
fn record_home_saturates_at_the_largest_time() {
    let vault = MemoryVault::new();
    let id = "00000000000009515GDCKH559V";
    let text = format!("---\ndelu-id: {id}\n---\n# Solo\n\nShops should open on Sundays.\n");
    vault.put("Solo.md", &text).unwrap();
    let mut ws = open(vault.clone()); // clock at 1_000
    let (hs, he) = span(&text, "Shops should open");
    block_on(ws.add_annotation(
        &p("Solo.md"),
        NewAnnotation::new(Kind::Highlight, Author::User, hs, he),
    ))
    .unwrap();
    let ahead = delu_annot::Event::Home {
        event_id: "00000000000000000000000000".into(),
        at: i64::MAX,
        path: "Old.md".to_owned(),
    };
    let raw = format!(
        "{}{}",
        log(&vault, id),
        delu_annot::to_jsonl(&[ahead]).unwrap()
    );
    vault
        .put(&format!(".delu/annotations/{id}.jsonl"), &raw)
        .unwrap();
    block_on(ws.record_home(&delu_core::NoteId::new(id), &p("Solo.md"))).unwrap();
    let events = delu_annot::parse_jsonl(&log(&vault, id)).events;
    assert_eq!(
        delu_annot::home_path(&events),
        Some("Solo.md"),
        "saturated recording wins: {:?}",
        events.iter().map(delu_annot::Event::at).collect::<Vec<_>>()
    );
}

/// Case-only rename while closed: the recorded home matches the carrier
/// case-insensitively (unique), so it still wins.
#[test]
fn plan_dup_home_matches_a_case_only_rename() {
    let vault = MemoryVault::new();
    let text =
        "---\ndelu-id: 00000000000009515GDCKH559V\n---\n# Note\n\nShops should open on Sundays.\n";
    vault.put("Note.md", text).unwrap();
    let mut ws = open(vault.clone());
    let (hs, he) = span(text, "Shops should open");
    block_on(ws.add_annotation(
        &p("Note.md"),
        NewAnnotation::new(Kind::Question, Author::User, hs, he),
    ))
    .unwrap();
    let make = |path: &str| delu_core::NoteSnapshot {
        path: p(path),
        text: text.to_string(),
        modified: 100,
    };
    let notes = vec![make("note copy.md"), make("note.md")];
    let base = log(&vault, "00000000000009515GDCKH559V");
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new("00000000000009515GDCKH559V"),
        text: with_home(&base, "Note.md"),
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert!(
        plan.actions
            .contains(&delu_core::RepairAction::StripDeluId {
                path: p("note copy.md")
            }),
        "{plan:?}"
    );
    assert!(
        !plan.actions.iter().any(|a| matches!(
            a,
            delu_core::RepairAction::StripDeluId { path } if path.as_str() == "note.md"
        )),
        "{plan:?}"
    );
}

/// Copy-name shapes at equal times with no home: `x (1)`, `x Copy` and
/// `Copy of x` all lose to the base name.
#[test]
fn plan_dup_copy_name_shapes_lose_to_the_base_name() {
    let vault = MemoryVault::new();
    let text =
        "---\ndelu-id: 00000000000009515GDCKH559V\n---\n# Note\n\nShops should open on Sundays.\n";
    vault.put("Note.md", text).unwrap();
    let mut ws = open(vault.clone());
    let (hs, he) = span(text, "Shops should open");
    block_on(ws.add_annotation(
        &p("Note.md"),
        NewAnnotation::new(Kind::Question, Author::User, hs, he),
    ))
    .unwrap();
    let make = |path: &str| delu_core::NoteSnapshot {
        path: p(path),
        text: text.to_string(),
        modified: 100,
    };
    for copy in ["Note (1).md", "Note Copy.md", "Copy of Note.md"] {
        let notes = vec![make(copy), make("Note.md")];
        let logs = vec![delu_core::LogSnapshot {
            id: delu_core::NoteId::new("00000000000009515GDCKH559V"),
            text: log(&vault, "00000000000009515GDCKH559V"),
            home_ok: true,
            gone: false,
        }];
        let plan = delu_core::plan_repairs(&notes, &logs);
        assert!(
            plan.actions
                .contains(&delu_core::RepairAction::StripDeluId { path: p(copy) }),
            "{copy}: {plan:?}"
        );
        assert!(
            !plan.actions.iter().any(|a| matches!(
                a,
                delu_core::RepairAction::StripDeluId { path } if path.as_str() == "Note.md"
            )),
            "{copy}: {plan:?}"
        );
    }
}

/// A legitimately stale card (surrounding words edited, block hash
/// differs) is NOT flipped to Open: only the false shape is repaired.
#[test]
fn plan_leaves_a_legitimately_stale_card_stale() {
    let vault = fixture();
    let mut ws = open(vault.clone());
    annotate(&mut ws);
    let id = note_id(&ws);
    let ann = block_on(ws.annotations(&p(ESSAY_PATH))).unwrap()[0].clone();
    block_on(ws.set_state(&p(ESSAY_PATH), &ann.id, State::Stale)).unwrap();
    // Surrounding words edited in the note; the quote itself is intact.
    let edited = vault
        .get_string(ESSAY_PATH)
        .unwrap()
        .replace("Developers will build", "Developers will happily build");
    let notes = vec![delu_core::NoteSnapshot {
        path: p(ESSAY_PATH),
        text: edited,
        modified: 0,
    }];
    let logs = vec![delu_core::LogSnapshot {
        id: delu_core::NoteId::new(&id),
        text: log(&vault, &id),
        home_ok: true,
        gone: false,
    }];
    let plan = delu_core::plan_repairs(&notes, &logs);
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, delu_core::RepairAction::Reattach { .. })),
        "hash differs: no flip: {plan:?}"
    );
}
