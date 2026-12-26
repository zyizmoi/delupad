//! What a folder page's cards show of their notes: words that can be read in whole lines, the first
//! picture, tick boxes, an early table, and two cards across on a phone.

use super::{draw, open_files};
use crate::app::Workspace;
use crate::delu_reader::bridge::Action;
use crate::store::EntryKey;
use delu_annot::{Anchor, Annotation, Author, Event, EventId, Kind, to_jsonl};
use gpui::{Bounds, Entity, Painted, Pixels, TestAppContext, VisualTestContext, px};

const DESK: (f32, f32) = (1360., 900.);
const PHONE: (f32, f32) = (390., 844.);

/// A window over these notes, all in the folder "Box", whose page may be open already.
fn library<'a>(
    cx: &'a mut TestAppContext,
    notes: &[(&str, &str)],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let files: Vec<(String, String)> = notes
        .iter()
        .map(|(name, text)| (format!("Box/{name}"), (*text).to_owned()))
        .collect();
    open_files(cx, &files)
}

/// The page of the folder `rel`, as cards.
fn page(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str, size: (f32, f32)) {
    let folder = key(ws, cx, rel).id().to_owned();
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&folder, window, cx)));
    ws.update(cx, |w, _| w.folder_page.grid = true);
    draw(cx, ws, size);
    draw(cx, ws, size);
}

fn key(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) -> EntryKey {
    ws.read_with(cx, |w, _| {
        let e = w.entries.iter().find(|e| e.meta.rel == rel);
        e.unwrap_or_else(|| panic!("{rel} is listed")).key()
    })
}

fn card(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) -> Bounds<Pixels> {
    let id = key(ws, cx, rel);
    ws.read_with(cx, |w, _| w.folder_page.folders.card_bounds(id.id()))
        .unwrap_or_else(|| panic!("{rel} has a card"))
}

/// Where the part `part` of the card of `rel` is, if it has one.
fn part(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    part: &str,
    rel: &str,
) -> Option<Bounds<Pixels>> {
    let name = format!("{part}-{}", key(ws, cx, rel).id());
    cx.update(|window, _| window.debug_bounds(&name))
}

/// The lines painted inside the element `name`, with where they are.
fn painted(cx: &mut VisualTestContext, name: &str) -> Vec<(String, Bounds<Pixels>)> {
    let records = cx.update(|window, cx| {
        window.debug_record_paint();
        window.draw(cx).clear(cx);
        window.debug_paint_records().to_vec()
    });
    records
        .into_iter()
        .filter(|r| r.path.iter().any(|p| p == name))
        .filter_map(|r| match r.what {
            Painted::Text { text, .. } => Some((text.to_string(), r.bounds)),
            _ => None,
        })
        .collect()
}

fn words(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    rel: &str,
) -> Vec<(String, Bounds<Pixels>)> {
    let name = format!("card-words-{}", key(ws, cx, rel).id());
    painted(cx, &name)
}

/// `shown` is the start of `all`, cut after a whole word.
fn cut_at_a_word(shown: &str, all: &str) -> bool {
    let kept = shown.strip_suffix('\u{2026}').unwrap_or_default();
    !kept.is_empty() && all.strip_prefix(kept).is_some_and(|r| r.starts_with(' '))
}

/// The words were a page drawn at a quarter of its size, cut through by the card's foot.
#[gpui::test]
fn a_cards_words_end_on_a_whole_line_at_a_word(cx: &mut TestAppContext) {
    let long = "seats matter more than walls when the hall is small ".repeat(30);
    let text = format!("{long}\n");
    let long = long.trim_end();
    let (ws, cx) = library(cx, &[("Alpha", text.as_str())]);
    for size in [DESK, PHONE] {
        page(&ws, cx, "Box", size);
        let lines = words(&ws, cx, "Box/Alpha.md");
        let [(shown, at)] = lines.as_slice() else {
            panic!("one paragraph: {lines:?}");
        };
        assert!(cut_at_a_word(shown, long), "{size:?}: {shown:?}");
        let date = part(&ws, cx, "note-edited", "Box/Alpha.md").expect("its date");
        assert!(at.bottom() <= date.top(), "{size:?}: {at:?} over {date:?}");
        let rows = f32::from(at.size.height) / 20.;
        assert!(rows >= 2. && rows.fract() < 0.01, "{size:?}: {rows} rows");
    }
}

/// A list that goes on after what the card holds ends in "…", as a cut paragraph does; one that is
/// there whole does not.
#[gpui::test]
fn a_cards_list_that_goes_on_says_so(cx: &mut TestAppContext) {
    let long: String = (1..=30).map(|i| format!("- Item {i}.\n")).collect();
    let (ws, cx) = library(cx, &[("Long", &long), ("Short", "- One.\n- Two.\n")]);
    for size in [DESK, PHONE] {
        page(&ws, cx, "Box", size);
        let lines = words(&ws, cx, "Box/Long.md");
        let shown: Vec<&str> = lines.iter().map(|(text, _)| text.as_str()).collect();
        let last = format!("Item {}\u{2026}", shown.len());
        assert!(
            shown.len() < 30 && shown.last() == Some(&last.as_str()),
            "{size:?}: {shown:?}"
        );
        assert!(
            shown[..shown.len() - 1].iter().all(|l| l.ends_with('.')),
            "{shown:?}"
        );
        let short = words(&ws, cx, "Box/Short.md");
        let short: Vec<&str> = short.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(short, ["One.", "Two."], "{size:?}");
    }
}

#[gpui::test]
fn a_long_title_has_two_lines_and_no_title_says_untitled(cx: &mut TestAppContext) {
    let long = "Everything the council said about the parking quota debate in the long winter";
    let (ws, cx) = library(cx, &[(long, "Words.\n"), ("Untitled", "Milk and eggs\n")]);
    page(&ws, cx, "Box", DESK);
    let rel = format!("Box/{long}.md");
    let title = part(&ws, cx, "card-title", &rel).expect("a title");
    assert_eq!(title.size.height, px(40.), "two lines of 20");
    let name = format!("card-title-{}", key(&ws, cx, &rel).id());
    let shown = painted(cx, &name);
    assert!(cut_at_a_word(&shown[0].0, long), "{shown:?}");
    assert_eq!(words(&ws, cx, &rel)[0].0, "Words.");

    let blank = format!("card-title-{}", key(&ws, cx, "Box/Untitled.md").id());
    assert_eq!(painted(cx, &blank)[0].0, "Untitled");
    assert_eq!(words(&ws, cx, "Box/Untitled.md")[0].0, "Milk and eggs");
}

/// The heading that is the note's title again is not said twice, and one at the foot of the card
/// would head nothing.
#[gpui::test]
fn a_heading_is_neither_the_title_again_nor_the_last_line(cx: &mut TestAppContext) {
    let parts: String = (1..12)
        .map(|n| format!("## Part {n}\n\nOne line of {n}.\n\n"))
        .collect();
    let text = format!("# Alpha\n\n{parts}");
    let (ws, cx) = library(cx, &[("Alpha", text.as_str())]);
    page(&ws, cx, "Box", DESK);
    let lines = words(&ws, cx, "Box/Alpha.md");
    assert_eq!(lines[0].0, "Part 1", "{lines:?}");
    let last = &lines[lines.len() - 1].0;
    assert!(last.starts_with("One line of"), "{lines:?}");
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_first_picture_stands_at_the_foot_of_the_card(cx: &mut TestAppContext) {
    let text = "Words first.\n\n![](.assets/gone.png)\n\n![A map](.assets/map.png)\n";
    let (ws, cx) = library(cx, &[("Alpha", text), ("Beta", "![](.assets/gone.png)\n")]);
    page(&ws, cx, "Box", DESK);
    assert!(part(&ws, cx, "card-picture", "Box/Alpha.md").is_none());
    let root = ws.read_with(cx, |w, _| w.store.shown_tops().remove(0).2);
    let assets = root.join("Box/.assets");
    for dir in [root.join(".assets"), assets] {
        std::fs::create_dir_all(&dir).expect("a folder for it");
        image::RgbaImage::new(60, 40)
            .save(dir.join("map.png"))
            .expect("a picture");
    }
    // and one that comes after its note shows when the page is opened again
    page(&ws, cx, "Box", DESK);
    let whole = card(&ws, cx, "Box/Alpha.md");
    let picture = part(&ws, cx, "card-picture", "Box/Alpha.md").expect("its picture");
    let date = part(&ws, cx, "note-edited", "Box/Alpha.md").expect("its date");
    assert_eq!(picture.size.height, px(72.));
    assert!(
        picture.left() > whole.left() && picture.right() < whole.right(),
        "{picture:?} in {whole:?}"
    );
    assert!(
        picture.bottom() <= date.top() + px(0.5),
        "{picture:?} {date:?}"
    );
    let lines = words(&ws, cx, "Box/Alpha.md");
    assert_eq!(lines.len(), 1, "the caption is not shown: {lines:?}");
    assert!(lines[0].1.bottom() <= picture.top());
    // a picture that is not there leaves no hole
    assert!(part(&ws, cx, "card-picture", "Box/Beta.md").is_none());
}

#[gpui::test]
fn a_list_keeps_its_tick_boxes(cx: &mut TestAppContext) {
    let text = "- [x] Book the hall\n- [ ] Ask Ana\n- Bring chairs\n";
    let (ws, cx) = library(cx, &[("Alpha", text)]);
    page(&ws, cx, "Box", DESK);
    let lines = words(&ws, cx, "Box/Alpha.md");
    let said: Vec<&str> = lines.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(said, ["Book the hall", "Ask Ana", "Bring chairs"]);
    for (tick, line) in [("card-tick-true", 0), ("card-tick-false", 1)] {
        let (b, at) = (cx.debug_bounds(tick).expect(tick), lines[line].1);
        assert_eq!(b.size.width, px(13.), "{tick}");
        assert!(b.right() < at.left(), "{tick}: before its words");
        assert!(at.top() <= b.top() && b.bottom() <= at.bottom(), "{tick}");
    }
}

/// A table shows when a row of it fits under its head; further down the words have the card.
#[gpui::test]
fn a_table_shows_only_where_it_comes_early(cx: &mut TestAppContext) {
    let table = "| Hall | Seats |\n| --- | --- |\n| North | 40 |\n| South | 60 |\n";
    let late = format!("{}\n\n{table}", "seats matter more than walls ".repeat(40));
    let (ws, cx) = library(cx, &[("Early", table), ("Late", late.as_str())]);
    page(&ws, cx, "Box", DESK);
    let shown = part(&ws, cx, "card-table", "Box/Early.md").expect("a table");
    assert_eq!(shown.size.height, px(60.), "its three rows");
    let cells = words(&ws, cx, "Box/Early.md");
    assert!(cells.iter().any(|(t, _)| t == "South"), "{cells:?}");
    assert!(part(&ws, cx, "card-table", "Box/Late.md").is_none());
    assert!(!words(&ws, cx, "Box/Late.md").is_empty());
}

/// A line that starts in Hebrew or Arabic stands at the right, its bullet too.
#[gpui::test]
fn right_to_left_words_stand_at_the_right(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &[("Alpha", "- \u{5E9}\u{5DC}\u{5D5}\u{5DD}\n")]);
    page(&ws, cx, "Box", DESK);
    let inside = part(&ws, cx, "card-words", "Box/Alpha.md").expect("its words");
    let sign = cx.debug_bounds("card-sign").expect("its bullet");
    let line = words(&ws, cx, "Box/Alpha.md")[0].1;
    assert!(
        (sign.right() - inside.right()).abs() < px(1.),
        "{sign:?} {inside:?}"
    );
    assert!(
        (line.right() - sign.left()).abs() < px(1.),
        "{line:?} {sign:?}"
    );
}

/// 6:5 with a pointer; on a phone two across, a folder's card beside a note's.
#[gpui::test]
fn cards_are_wide_and_two_across_on_a_phone(cx: &mut TestAppContext) {
    let notes = [
        ("Alpha", "Words.\n"),
        ("Beta", "Words.\n"),
        ("Sub/Gamma", "x\n"),
    ];
    let (ws, cx) = library(cx, &notes);
    page(&ws, cx, "Box", DESK);
    for rel in ["Box/Alpha.md", "Box/Sub"] {
        let size = card(&ws, cx, rel).size;
        let tall = (f32::from(size.width) * 5. / 6.).max(196.);
        assert!(
            (f32::from(size.height) - tall).abs() < 1.,
            "{rel}: {size:?}"
        );
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for size in [PHONE, (360., 780.)] {
        draw(cx, &ws, size);
        draw(cx, &ws, size);
        let all = ["Box/Alpha.md", "Box/Beta.md", "Box/Sub"].map(|r| card(&ws, cx, r));
        let mut lefts: Vec<i32> = all.iter().map(|b| f32::from(b.left()) as i32).collect();
        lefts.sort_unstable();
        lefts.dedup();
        assert_eq!(lefts.len(), 2, "{size:?}: two columns: {all:?}");
        for b in all {
            assert_eq!(b.size.height, px(196.), "{size:?}: {b:?}");
            assert!(b.left() >= px(0.) && b.right() <= px(size.0), "{b:?}");
        }
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The second line of the note in a folder's card was cut through by the folder's front.
#[gpui::test]
fn the_note_in_a_folder_shows_whole_lines_above_its_front(cx: &mut TestAppContext) {
    let long = "seats matter more than walls when the hall is small ".repeat(9);
    let (ws, cx) = library(cx, &[("Sub/Alpha", long.as_str()), ("Beta", "x\n")]);
    for size in [DESK, PHONE] {
        page(&ws, cx, "Box", size);
        let folder = card(&ws, cx, "Box/Sub");
        let front = folder.top() + folder.size.height * 0.49;
        let paper = format!("folder-paper-{}", key(&ws, cx, "Box/Sub").id());
        let lines = painted(cx, &paper);
        assert!(
            lines.len() >= 2,
            "{size:?}: the title and a line: {lines:?}"
        );
        for (text, at) in lines {
            assert!(
                at.bottom() <= front + px(0.5),
                "{size:?}: {text:?} at {at:?}"
            );
        }
    }
}

const LINE: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
const QUOTED: &str = "Cities copy the same parking quota from each other every year.";

/// A note with the id line `id`.
fn lined(id: &str) -> String {
    format!("---\ndelu-id: {id}\n---\n\n{QUOTED}\n")
}

/// The comment log of the note `id`: `c0`, `c1` … of Delu's, and one of the person's own.
fn log(id: &str, delus: usize) -> (String, String) {
    let made = |name: String, kind: Kind, author: Author| {
        let mut a = Annotation::new(
            name.as_str(),
            id,
            kind,
            author,
            Anchor::from_range(QUOTED, 0, 34),
            1,
        );
        a.body = "Is that so?".to_owned();
        Event::Created {
            event_id: EventId::new(format!("e-{name}")),
            at: 1,
            annotation: a,
        }
    };
    let delu = || Author::Ai {
        model: "mock".to_owned(),
    };
    let mut events: Vec<Event> = (0..delus)
        .map(|n| made(format!("c{n}"), Kind::Question, delu()))
        .collect();
    events.push(made("mine".to_owned(), Kind::Comment, Author::User));
    (
        format!(".delu/annotations/{id}.jsonl"),
        to_jsonl(&events).expect("a log"),
    )
}

/// "Box" with the note Alpha, with `delus` comments of Delu's and one of the person's own, and Beta
/// with none.
fn commented(cx: &mut TestAppContext, delus: usize) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Box/Alpha".to_owned(), lined(LINE)),
            ("Box/Beta".to_owned(), format!("{QUOTED}\n")),
            log(LINE, delus),
        ],
    );
    counted(&ws, cx, DESK);
    (ws, cx)
}

/// The page of "Box", its notes' comments counted.
fn counted(ws: &Entity<Workspace>, cx: &mut VisualTestContext, size: (f32, f32)) {
    page(ws, cx, "Box", size);
    cx.run_until_parked();
    draw(cx, ws, size);
}

/// The number at the foot of the card of `rel`.
fn number(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) -> Option<String> {
    let name = format!("note-comments-{}", key(ws, cx, rel).id());
    let mut lines = painted(cx, &name);
    assert!(lines.len() <= 1, "{lines:?}");
    lines.pop().map(|(text, _)| text)
}

#[gpui::test]
fn a_card_shows_no_number_at_zero_and_not_your_own_comments(cx: &mut TestAppContext) {
    let (ws, cx) = commented(cx, 0);
    assert_eq!(number(&ws, cx, "Box/Alpha.md"), None, "only your own");
    assert_eq!(number(&ws, cx, "Box/Beta.md"), None);
}

#[gpui::test]
fn a_card_shows_how_many_comments_of_delus_are_open(cx: &mut TestAppContext) {
    let other = "01BX6F3KP00000000000000000";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Box/Alpha".to_owned(), lined(LINE)),
            ("Box/Beta".to_owned(), lined(other)),
            log(LINE, 1),
            log(other, 12),
        ],
    );
    counted(&ws, cx, DESK);
    assert_eq!(number(&ws, cx, "Box/Alpha.md").as_deref(), Some("1"));
    assert_eq!(number(&ws, cx, "Box/Beta.md").as_deref(), Some("12"));
}

/// The number is right before the person is back on the page.
#[gpui::test]
fn the_number_follows_an_answer_a_dismissal_and_an_undo(cx: &mut TestAppContext) {
    let (ws, cx) = commented(cx, 3);
    let note = key(&ws, cx, "Box/Alpha.md");
    ws.update(cx, |w, _| w.reader.window_active = true);
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(note.id(), window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    let now = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        ws.read_with(cx, |w, _| {
            w.folder_page.comments.of(note.folder(), note.id())
        })
    };
    assert_eq!(now(cx), 3, "setup: opening it changes nothing");
    ws.update(cx, |w, cx| w.reader_act("c0", Action::Accept, cx));
    assert_eq!(now(cx), 2, "answered");
    ws.update(cx, |w, cx| w.reader_act("c1", Action::Dismiss, cx));
    assert_eq!(now(cx), 1, "dismissed");
    ws.update(cx, |w, cx| w.reader_undo("c1", cx));
    assert_eq!(now(cx), 2, "taken back");
    counted(&ws, cx, DESK);
    assert_eq!(number(&ws, cx, "Box/Alpha.md").as_deref(), Some("2"));
}

/// The reader holds the first 500 notes by path; the cards know every note's comments.
#[gpui::test]
fn note_501_shows_its_number(cx: &mut TestAppContext) {
    let mut files: Vec<(String, String)> = (0..500)
        .map(|n| (format!("Aaa/N{n:03}"), "Words.\n".to_owned()))
        .collect();
    files.push(("Box/Zebra".to_owned(), lined(LINE)));
    files.push(log(LINE, 2));
    let (ws, cx) = open_files(cx, &files);
    counted(&ws, cx, DESK);
    assert_eq!(number(&ws, cx, "Box/Zebra.md").as_deref(), Some("2"));
}

/// The pill is taller than the date and takes no room for it: nothing moves when it comes.
#[gpui::test]
fn the_number_stands_beside_the_date_on_a_phone_too(cx: &mut TestAppContext) {
    let (ws, cx) = commented(cx, 12);
    for size in [DESK, PHONE] {
        counted(&ws, cx, size);
        let whole = card(&ws, cx, "Box/Alpha.md");
        let foot = part(&ws, cx, "note-edited", "Box/Alpha.md").expect("its foot");
        let pill = part(&ws, cx, "note-comments", "Box/Alpha.md").expect("its number");
        assert_eq!(pill.size.height, px(22.), "{size:?}");
        assert!(
            pill.right() < whole.right() && pill.bottom() < whole.bottom(),
            "{size:?}: {pill:?} in {whole:?}"
        );
        let plain = part(&ws, cx, "note-edited", "Box/Beta.md").expect("its foot");
        assert_eq!(foot.size, plain.size, "{size:?}: the foot stays as it is");
        let foot = format!("note-edited-{}", key(&ws, cx, "Box/Alpha.md").id());
        let date = painted(cx, &foot).remove(0);
        assert!(date.1.right() < pill.left(), "{size:?}: {date:?} {pill:?}");
    }
}

#[gpui::test]
fn a_frame_reads_nothing_for_the_numbers(cx: &mut TestAppContext) {
    let (ws, cx) = commented(cx, 2);
    crate::comment_counts::DISK.set(0);
    for _ in 0..3 {
        ws.update(cx, |_, cx| cx.notify());
        draw(cx, &ws, DESK);
        cx.run_until_parked();
    }
    assert_eq!(number(&ws, cx, "Box/Alpha.md").as_deref(), Some("2"));
    assert_eq!(crate::comment_counts::DISK.get(), 0);
}

#[gpui::test]
fn a_screen_reader_hears_the_name_then_the_number(cx: &mut TestAppContext) {
    let (ws, cx) = commented(cx, 2);
    super::a11y::listen(cx, &ws, DESK);
    let names: Vec<String> = super::a11y::said(cx).into_iter().map(|n| n.name).collect();
    for name in ["Alpha, 2 comments from Delu", "Beta"] {
        assert!(names.iter().any(|n| n == name), "{name}: {names:?}");
    }
}
