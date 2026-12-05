//! Behaviour tests: kinds, ids, frontmatter, links, tags, titles.

use delu_md::{
    BlockKind, LinkKind, frontmatter_get, frontmatter_get_list, frontmatter_set, links, parse,
    tags, title, word_count,
};

fn kinds(src: &str) -> Vec<BlockKind> {
    parse(src).blocks().iter().map(|b| b.kind.clone()).collect()
}

#[test]
fn block_kinds_and_text() {
    let src = "# H1\n\nSome *em* and **strong** and `code`.\n\n> q\n\n```rust extra\nx\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\n<div>h</div>\n\n$$\nx\n$$\n\n[^1]: note\n";
    let doc = parse(src);
    let k: Vec<_> = doc.blocks().iter().map(|b| b.kind.clone()).collect();
    assert_eq!(k[0], BlockKind::Heading { level: 1 });
    assert_eq!(k[1], BlockKind::Paragraph);
    assert_eq!(doc.blocks()[1].text, "Some em and strong and code.");
    assert_eq!(k[2], BlockKind::Quote);
    assert_eq!(
        k[3],
        BlockKind::CodeBlock {
            lang: Some("rust".into())
        }
    );
    assert_eq!(doc.blocks()[3].text, "x");
    assert_eq!(k[4], BlockKind::Table);
    assert_eq!(doc.blocks()[4].text, "a\tb\n1\t2");
    assert_eq!(k[5], BlockKind::ThematicBreak);
    assert_eq!(k[6], BlockKind::Html);
    assert_eq!(k[7], BlockKind::Math);
    assert_eq!(doc.blocks()[7].text.trim(), "x");
    assert_eq!(k[8], BlockKind::Footnote { label: "1".into() });
}

#[test]
fn lists_and_tasks() {
    let src = "- [ ] a\n- [x] b\n  - nested\n  - [X] deep\n- plain\n";
    let doc = parse(src);
    let BlockKind::List { ordered, items } = &doc.blocks()[0].kind else {
        panic!("not a list")
    };
    assert!(!ordered);
    let view: Vec<_> = items
        .iter()
        .map(|i| (i.text.as_str(), i.task, i.depth))
        .collect();
    assert_eq!(
        view,
        [
            ("a", Some(false), 0),
            ("b", Some(true), 0),
            ("nested", None, 1),
            ("deep", Some(true), 1),
            ("plain", None, 0)
        ]
    );
    assert_eq!(
        &src[items[1].range.clone()],
        "- [x] b\n  - nested\n  - [X] deep"
    );
    assert!(matches!(
        &kinds("1. a\n2. b")[0],
        BlockKind::List { ordered: true, .. }
    ));
}

#[test]
fn callouts() {
    let doc = parse(
        "> [!Warning]- Folded **title**\n> body\n\n> [!tip]+\n\n> [!note] T\n\n> not [!a] callout\n",
    );
    let c: Vec<_> = doc.blocks().iter().map(|b| b.kind.clone()).collect();
    assert_eq!(
        c[0],
        BlockKind::Callout {
            kind: "warning".into(),
            title: "Folded **title**".into(),
            folded: Some(true)
        }
    );
    assert_eq!(doc.blocks()[0].text, "body");
    assert_eq!(
        c[1],
        BlockKind::Callout {
            kind: "tip".into(),
            title: String::new(),
            folded: Some(false)
        }
    );
    assert_eq!(
        c[2],
        BlockKind::Callout {
            kind: "note".into(),
            title: "T".into(),
            folded: None
        }
    );
    assert_eq!(c[3], BlockKind::Quote);
}

#[test]
fn block_ids() {
    let src = "Para ^abc-123\n\n## Head ^h\n\n> q\n\n^qid\n\ntext^no and ^mid text\n";
    let doc = parse(src);
    let ids: Vec<_> = doc
        .blocks()
        .iter()
        .map(|b| b.id.as_ref().map(ToString::to_string))
        .collect();
    assert_eq!(
        ids,
        [
            Some("abc-123".into()),
            Some("h".into()),
            Some("qid".into()),
            None,
            None
        ]
    );
    assert_eq!(doc.blocks()[0].text, "Para");
    assert_eq!(doc.blocks()[1].text, "Head");
    assert!(doc.blocks()[3].is_id_line);
}

#[test]
fn ensure_block_id_layouts() {
    let id = delu_md::BlockId::new("x1").unwrap();
    let src = "> q\n# next\n";
    let doc = parse(src);
    let (out, _) = doc.ensure_block_id(src, 0, &id).unwrap();
    assert_eq!(out, "> q\n\n^x1\n\n# next\n");
    let src = "intro\n\n> q";
    let (out, _) = parse(src).ensure_block_id(src, 1, &id).unwrap();
    assert_eq!(out, "intro\n\n> q\n\n^x1");
}

#[test]
fn frontmatter_block_is_found() {
    let src = "---\ntitle: A\n---\n\nbody\n";
    let doc = parse(src);
    let fm = doc.frontmatter().unwrap();
    assert_eq!(&src[fm.range.clone()], "---\ntitle: A\n---");
    assert_eq!(fm.raw, "title: A\n");
    assert_eq!(doc.blocks().len(), 1);
    assert!(parse("---\nnot closed\n").frontmatter().is_none());
    assert!(parse("text\n---\nx\n---\n").frontmatter().is_none());
}

#[test]
fn a_bom_before_the_opening_fence_keeps_front_matter_out_of_the_body() {
    let src = "\u{feff}---\nrelated: \"[[Front]]\"\n---\nBody [[After]]\n";
    let found = links(src);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(&src[found[0].range.clone()], "[[After]]");
    let doc = parse(src);
    let fm = doc.frontmatter().expect("front matter after a BOM");
    assert_eq!(&src[fm.range.clone()], "---\nrelated: \"[[Front]]\"\n---");
}

#[test]
fn frontmatter_get_values() {
    let src = "---\n# c\ntitle: \"Quoted: x\"  # note\nsingle: 'it''s'\nplain: hello world # c\nempty:\nlist:\n  - a\nblock: |\n  text\nnum: 42\n---\n";
    assert_eq!(frontmatter_get(src, "title").as_deref(), Some("Quoted: x"));
    assert_eq!(frontmatter_get(src, "single").as_deref(), Some("it's"));
    assert_eq!(
        frontmatter_get(src, "plain").as_deref(),
        Some("hello world")
    );
    assert_eq!(frontmatter_get(src, "empty"), None);
    assert_eq!(frontmatter_get(src, "list"), None);
    assert_eq!(frontmatter_get(src, "block"), None);
    assert_eq!(frontmatter_get(src, "num").as_deref(), Some("42"));
    assert_eq!(frontmatter_get(src, "missing"), None);
    assert_eq!(frontmatter_get("no frontmatter", "title"), None);
}

#[test]
fn frontmatter_set_edits_one_line() {
    let src = "---\n# keep me\ntitle: Old  # why\nz: 1\ntags: [a]\n---\n\nBody\n";
    let out = frontmatter_set(src, "title", "New");
    assert_eq!(
        out,
        "---\n# keep me\ntitle: New  # why\nz: 1\ntags: [a]\n---\n\nBody\n"
    );
    let out = frontmatter_set(src, "id", "01ABC");
    assert_eq!(
        out,
        "---\n# keep me\ntitle: Old  # why\nz: 1\ntags: [a]\nid: 01ABC\n---\n\nBody\n"
    );
    // from an empty value with a block list: continuation lines go too
    let src = "---\na: 1\nl:\n  - x\n  - y\nb: 2\n---\n";
    assert_eq!(
        frontmatter_set(src, "l", "v"),
        "---\na: 1\nl: v\nb: 2\n---\n"
    );
    assert_eq!(
        frontmatter_set("---\nk:\n---\n", "k", "v"),
        "---\nk: v\n---\n"
    );
    assert_eq!(
        frontmatter_set("---\nk: # c\n---\n", "k", "v"),
        "---\nk: v # c\n---\n"
    );
}

#[test]
fn frontmatter_set_keeps_a_bom_before_created_frontmatter() {
    for (src, want) in [
        ("\u{feff}# Hi\n", "\u{feff}---\nid: 1\n---\n# Hi\n"),
        (
            "\u{feff}# Hi\r\n",
            "\u{feff}---\r\nid: 1\r\n---\r\n# Hi\r\n",
        ),
        ("\u{feff}", "\u{feff}---\nid: 1\n---\n"),
    ] {
        let out = frontmatter_set(src, "id", "1");
        assert_eq!(out, want);
        assert_eq!(out.matches('\u{feff}').count(), 1);
    }
}

#[test]
fn frontmatter_set_creates_and_quotes() {
    assert_eq!(
        frontmatter_set("# Hi\n", "id", "1"),
        "---\nid: 1\n---\n# Hi\n"
    );
    assert_eq!(
        frontmatter_set("# Hi\r\n", "id", "1"),
        "---\r\nid: 1\r\n---\r\n# Hi\r\n"
    );
    assert_eq!(frontmatter_set("", "a", "b"), "---\na: b\n---\n");
    assert_eq!(
        frontmatter_set("---\r\na: 1\r\n---\r\n", "b", "2"),
        "---\r\na: 1\r\nb: 2\r\n---\r\n"
    );
    for v in [
        "plain",
        "a: b",
        "with #hash",
        "",
        " lead",
        "trail ",
        "line\nbreak",
        "\"q\"",
        "- dash",
        "null",
        "[x]",
        "back\\slash",
        "日本語 🎉",
        "x:",
    ] {
        let out = frontmatter_set("---\nk: old\n---\n", "k", v);
        assert_eq!(
            frontmatter_get(&out, "k").as_deref(),
            Some(v),
            "value {v:?} -> {out:?}"
        );
    }
}

#[test]
fn links_all_forms() {
    let src = "[[A]] [[B#H]] [[C#^id1]] [[D|alias]] ![[E.png]] [[#Self]] [x](F%20G.md#Sec) [web](https://a.b/c.md) [i](p.png) `[[no]]`";
    let l = links(src);
    let view: Vec<_> = l
        .iter()
        .map(|x| {
            (
                x.target.as_str(),
                x.heading.as_deref(),
                x.block.as_deref(),
                x.alias.as_deref(),
                x.embed,
                x.kind,
            )
        })
        .collect();
    assert_eq!(
        view,
        [
            ("A", None, None, None, false, LinkKind::Wiki),
            ("B", Some("H"), None, None, false, LinkKind::Wiki),
            ("C", None, Some("id1"), None, false, LinkKind::Wiki),
            ("D", None, None, Some("alias"), false, LinkKind::Wiki),
            ("E.png", None, None, None, true, LinkKind::Wiki),
            ("", Some("Self"), None, None, false, LinkKind::Wiki),
            ("F G", Some("Sec"), None, None, false, LinkKind::Markdown),
        ]
    );
    assert_eq!(&src[l[0].range.clone()], "[[A]]");
    assert_eq!(&src[l[4].range.clone()], "![[E.png]]");
    assert_eq!(&src[l[6].range.clone()], "[x](F%20G.md#Sec)");
}

#[test]
fn links_skip_frontmatter_and_code() {
    let src = "---\nlink: \"[[fm]]\"\n---\n```\n[[code]]\n```\n[[real]]\n";
    let l = links(src);
    assert_eq!(l.len(), 1);
    assert_eq!(&src[l[0].range.clone()], "[[real]]");
}

fn names(src: &str) -> Vec<String> {
    tags(src).into_iter().map(|t| t.name).collect()
}

#[test]
fn inline_tags() {
    let src = "A #one and #two/three, (#four) `#code` https://x.io/#anchor #2024 a#b C#\n\n# Head #nope\n\n```\n#fence\n```\n\n[[Note#Heading]] #end\n";
    assert_eq!(names(src), ["one", "two/three", "four", "end"]);
    let t = tags("x #tag");
    assert_eq!(&"x #tag"[t[0].range.clone()], "#tag");
    assert!(!t[0].in_frontmatter);
}

#[test]
fn frontmatter_tags_all_forms() {
    assert_eq!(
        names("---\ntags: [a, \"b c\", d]\n---\n"),
        ["a", "b c", "d"]
    );
    assert_eq!(
        names("---\ntags:\n  - a\n  - 'b/c'  # x\n  - #d\n---\n"),
        ["a", "b/c", "d"]
    );
    assert_eq!(names("---\ntags: x, y z\n---\n"), ["x", "y", "z"]);
    assert_eq!(names("---\ntags:\n---\n"), Vec::<String>::new());
    let src = "---\ntags: [alpha]\n---\nbody #beta\n";
    let t = tags(src);
    assert!(t[0].in_frontmatter && &src[t[0].range.clone()] == "alpha");
    assert!(!t[1].in_frontmatter);
}

#[test]
fn title_priority() {
    assert_eq!(title("# One\n\n# Two\n", "stem"), "One");
    assert_eq!(title("---\ntitle: FM\n---\ntext\n## sub\n", "stem"), "FM");
    assert_eq!(title("---\ntitle: FM\n---\n# H1 wins\n", "stem"), "H1 wins");
    assert_eq!(title("", "stem"), "stem");
    assert_eq!(title("# **Bold** title ^id\n", "s"), "Bold title");
}

#[test]
fn words() {
    assert_eq!(word_count(""), 0);
    assert_eq!(word_count("  \n\t "), 0);
    assert_eq!(word_count("one two\nthree"), 3);
    assert_eq!(word_count("don't well-known 3.14"), 4);
    assert_eq!(word_count("## - * 🎉"), 0);
    assert_eq!(word_count("日本語"), 3);
}

fn owned(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn fm(body: &str) -> String {
    format!("---\n{body}\n---\n")
}

#[test]
fn frontmatter_list_flow_block_and_scalar_forms() {
    let src = "---\ntags: [a, \"b c\", 'd''e', f#g]  # why\naliases:\n  - One\n  - \"Two: 2\"  # c\n  - 'Three'\nsolo: Only one\nnum: 42\nempty:\nblock: |\n  text\n---\nBody\n";
    assert_eq!(
        frontmatter_get_list(src, "tags"),
        Some(owned(&["a", "b c", "d'e", "f#g"]))
    );
    assert_eq!(
        frontmatter_get_list(src, "aliases"),
        Some(owned(&["One", "Two: 2", "Three"]))
    );
    assert_eq!(
        frontmatter_get_list(src, "solo"),
        Some(owned(&["Only one"]))
    );
    assert_eq!(frontmatter_get_list(src, "num"), Some(owned(&["42"])));
    assert_eq!(frontmatter_get_list(src, "empty"), None);
    assert_eq!(frontmatter_get_list(src, "block"), None);
    assert_eq!(frontmatter_get_list(src, "missing"), None);
}

#[test]
fn frontmatter_list_crlf_comments_and_multiline_flow() {
    let src = "---\r\naliases:\r\n  - One\r\n\r\n  # kept\r\n  - \"Two: 2\"  # c\r\ntags: [x, \"y z\"] # c\r\nflow: [a,\r\n  b, # c\r\n  \"c\"\r\n  ]\r\n---\r\n\r\nBody\r\n";
    assert_eq!(
        frontmatter_get_list(src, "aliases"),
        Some(owned(&["One", "Two: 2"]))
    );
    assert_eq!(
        frontmatter_get_list(src, "tags"),
        Some(owned(&["x", "y z"]))
    );
    assert_eq!(
        frontmatter_get_list(src, "flow"),
        Some(owned(&["a", "b", "c"]))
    );
}

#[test]
fn frontmatter_list_empty_and_quoted_values() {
    assert_eq!(frontmatter_get_list(&fm("k: []"), "k"), Some(Vec::new()));
    assert_eq!(
        frontmatter_get_list(&fm("k: [ ]  # c"), "k"),
        Some(Vec::new())
    );
    assert_eq!(frontmatter_get_list(&fm("k: ''"), "k"), Some(owned(&[""])));
    assert_eq!(
        frontmatter_get_list(&fm("k: [\"a \\\"q\\\"\", 'x\\y', 日本語, 🎉]"), "k"),
        Some(owned(&["a \"q\"", "x\\y", "日本語", "🎉"]))
    );
    assert_eq!(
        frontmatter_get_list(&fm("k:\n  - \"a\"\n  - -\n  -"), "k"),
        Some(owned(&["a", "-"]))
    );
}

#[test]
fn frontmatter_list_none_outside_frontmatter() {
    assert_eq!(frontmatter_get_list("k: [a]\n", "k"), None, "no fence");
    assert_eq!(frontmatter_get_list("---\nk: [a]\n", "k"), None, "unclosed");
    assert_eq!(
        frontmatter_get_list("---\na: 1\n---\nk: [x]\n", "k"),
        None,
        "in body"
    );
    assert_eq!(frontmatter_get_list("", "k"), None);
}

#[test]
fn frontmatter_list_none_for_malformed_values() {
    for body in [
        "k: [a",
        "k: [a] junk",
        "k: [a,,b]",
        "k: [\"a\" b]",
        "k: [#a]",
        "k: \"open",
        "k:",
        "k: # only a comment",
        "k:\n  x: 1",
        "k:\n  - \"c\" d",
    ] {
        assert_eq!(frontmatter_get_list(&fm(body), "k"), None, "{body:?}");
    }
}
