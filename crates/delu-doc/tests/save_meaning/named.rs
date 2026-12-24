//! The cases the reviews of an earlier writer found: each is written as before the rule.

use super::{Saved, caret, parse, save, texts};
use delu_doc::editor::core::Core;
use delu_doc::model::{Block, BlockKind};

/// The block that holds `word`.
fn holding(core: &Core, word: &str) -> Block {
    texts(core)
        .into_iter()
        .map(|(b, _)| b)
        .find(|b| (b.text.text.split(|c: char| !c.is_alphanumeric())).any(|w| w == word))
        .unwrap_or_else(|| panic!("no block holds {word:?}"))
}

/// `core` saved over `file`, the same with the rule as without.
fn saved(file: &str, core: &Core) -> String {
    let (Saved { text, refused, .. }, off) =
        (save(file, &core.doc, true), save(file, &core.doc, false));
    assert!(!refused, "{file:?}");
    assert_eq!(text, off.text, "{file:?}");
    text
}

fn indent(core: &mut Core, word: &str) {
    let b = holding(core, word);
    core.break_coalescing();
    caret(core, &b, b.text.text.len());
    core.indent();
}

#[test]
fn named_examples_from_the_reviews() {
    // Backspace, then Undo, in a quoted list.
    let src = "> Shopping\n>\n> - bread\n>     - rye\n> - milk\n";
    let mut core = Core::new(parse(src));
    let bread = holding(&core, "bread");
    core.break_coalescing();
    caret(&mut core, &bread, 0);
    core.backspace();
    let file = saved(src, &core);
    assert!(core.undo());
    assert_eq!(saved(&file, &core), src);

    // Tab, open the file again, Tab.
    let src = "Shopping\n\n- bread\n- milk\n";
    let mut core = Core::new(parse(src));
    indent(&mut core, "bread");
    let file = saved(src, &core);
    let mut core = Core::new(parse(&file));
    indent(&mut core, "milk");
    assert_eq!(saved(&file, &core), "Shopping\n- bread\n    - milk\n");

    // A quote line without its ">".
    let src = "> w1\nw4\n";
    let mut core = Core::new(parse(src));
    let w1 = holding(&core, "w1");
    let heading = BlockKind::Heading {
        level: 2,
        seq_auto: false,
    };
    core.turn_into(&[w1.id], heading);
    assert_eq!(saved(src, &core), "> ## w1\n> w4\n");

    // A to-do whose words start with "# ".
    let src = "- [ ] # of guests\n";
    let mut core = Core::new(parse(src));
    let guests = holding(&core, "guests");
    core.turn_into(&[guests.id], BlockKind::Ordered { seq: None });
    assert_eq!(saved(src, &core), "1. \\# of guests\n");
}
