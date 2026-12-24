//! The judge from outside: pulldown-cmark's reading of a file, as a tree. Delupad's own reader
//! forgives a missing blank line and any indent, so it cannot say what other apps read.
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Node {
    pub name: String,
    pub kids: Vec<Node>,
}
fn leaf(name: impl Into<String>) -> Node {
    Node {
        name: name.into(),
        kids: vec![],
    }
}

fn inline(n: &Node) -> bool {
    let k = &n.name;
    k.starts_with("t:")
        || k.starts_with("c:")
        || k.starts_with("a:")
        || k.starts_with("img:")
        || k.starts_with("math:")
        || k.starts_with("ih:")
        || k.starts_with("fn:")
        || matches!(
            k.as_str(),
            "em" | "strong" | "del" | "soft" | "hard" | "task:true" | "task:false"
        )
}

fn tidy(mut n: Node) -> Option<Node> {
    let mut kids: Vec<Node> = vec![];
    for k in std::mem::take(&mut n.kids) {
        if k.name == "meta" {
            continue;
        }
        if let Some(k) = tidy(k) {
            match kids.last_mut() {
                Some(last) if last.name.starts_with("t:") && k.name.starts_with("t:") => {
                    last.name.push_str(&k.name[2..])
                }
                _ => kids.push(k),
            }
        }
    }
    // inline runs outside a paragraph (tight items) are paragraphs
    let holds_blocks =
        matches!(n.name.as_str(), "root" | "li" | "quote") || n.name.starts_with("fndef:");
    if holds_blocks {
        let mut out = vec![];
        let mut run = vec![];
        for k in kids {
            if inline(&k) {
                run.push(k);
            } else {
                out.extend(paragraphs(std::mem::take(&mut run)));
                if k.name == "p" {
                    out.extend(paragraphs(k.kids));
                } else {
                    out.push(k);
                }
            }
        }
        out.extend(paragraphs(run));
        // adjacent lists of a kind are one here (a marker change splits them)
        let mut merged: Vec<Node> = vec![];
        for k in out {
            match merged.last_mut() {
                Some(last)
                    if (k.name == "ul" || k.name.starts_with("ol"))
                        && last.name.split(':').next() == k.name.split(':').next() =>
                {
                    last.kids.extend(k.kids)
                }
                _ => merged.push(k),
            }
        }
        n.kids = merged;
    } else {
        n.kids = kids;
    }
    if n.name.starts_with("t:") && n.name.len() == 2 {
        return None;
    }
    Some(n)
}

/// A line break between words is a new paragraph to Delupad.
fn paragraphs(run: Vec<Node>) -> Vec<Node> {
    let mut out = vec![];
    let mut cur: Vec<Node> = vec![];
    let mut flush = |cur: &mut Vec<Node>| {
        let mut c = std::mem::take(cur);
        if let Some(f) = c.first_mut()
            && f.name.starts_with("t:")
        {
            f.name = format!("t:{}", f.name[2..].trim_start());
        }
        if let Some(l) = c.last_mut()
            && l.name.starts_with("t:")
        {
            l.name = format!("t:{}", l.name[2..].trim_end());
        }
        c.retain(|n| n.name != "t:");
        let blank = c.iter().all(|n| {
            n.name == "hard"
                || (n.name.starts_with("t:")
                    && n.name[2..]
                        .trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{a0}')
                        .is_empty())
        });
        if !blank {
            out.push(Node {
                name: "p".into(),
                kids: c,
            });
        }
    };
    for n in run {
        if n.name == "soft" {
            flush(&mut cur);
        } else {
            cur.push(n);
        }
    }
    flush(&mut cur);
    out
}

pub fn tree(src: &str) -> Node {
    let src = src
        .strip_prefix('\u{feff}')
        .unwrap_or(src)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let o = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut stack = vec![leaf("root")];
    // (pulldown gives no soft break after a to-do's box when its words are on the next line)
    let mut boxed: Option<usize> = None;
    for (e, range) in Parser::new_ext(&src, o).into_offset_iter() {
        if let Some(end) = boxed
            && !matches!(e, Event::End(_))
        {
            let start = range.start;
            // (only words of the same item: a next item's, or a list's, are no line of this one)
            let inner = matches!(
                e,
                Event::Text(_)
                    | Event::Code(_)
                    | Event::Start(
                        Tag::Emphasis
                            | Tag::Strong
                            | Tag::Strikethrough
                            | Tag::Link { .. }
                            | Tag::Image { .. }
                    )
                    | Event::InlineHtml(_)
                    | Event::InlineMath(_)
            );
            if !matches!(e, Event::Start(Tag::Paragraph)) {
                boxed = None;
            }
            if inner
                && start >= end
                && src
                    .get(end.saturating_sub(1)..start)
                    .is_some_and(|g| g.contains('\n'))
            {
                stack.last_mut().expect("root").kids.push(leaf("soft"));
            }
        }
        if matches!(e, Event::TaskListMarker(_)) {
            boxed = Some(range.end);
        }
        match e {
            Event::Start(t) => {
                let name = match t {
                    Tag::Paragraph => "p".to_string(),
                    Tag::Heading { level, .. } => format!("h{}", level as u8),
                    Tag::BlockQuote(_) => "quote".into(),
                    Tag::CodeBlock(CodeBlockKind::Fenced(l)) => format!("pre:{l}"),
                    Tag::CodeBlock(CodeBlockKind::Indented) => "pre:".into(),
                    Tag::HtmlBlock => "html".into(),
                    Tag::List(Some(s)) => format!("ol:{s}"),
                    Tag::List(None) => "ul".into(),
                    Tag::Item => "li".into(),
                    Tag::FootnoteDefinition(l) => format!("fndef:{l}"),
                    Tag::Table(_) => "table".into(),
                    Tag::TableHead => "thead".into(),
                    Tag::TableRow => "tr".into(),
                    Tag::TableCell => "td".into(),
                    Tag::Emphasis => "em".into(),
                    Tag::Strong => "strong".into(),
                    Tag::Strikethrough => "del".into(),
                    Tag::Link { dest_url, .. } => format!("a:{dest_url}"),
                    Tag::Image { dest_url, .. } => format!("img:{dest_url}"),
                    Tag::MetadataBlock(_) => "meta".into(),
                    _ => "other".into(),
                };
                stack.push(leaf(name));
            }
            Event::End(_) => {
                let n = stack.pop().unwrap();
                stack.last_mut().unwrap().kids.push(n);
            }
            other => {
                let n = match other {
                    Event::Text(s) => leaf(format!("t:{s}")),
                    Event::Code(s) => leaf(format!("c:{s}")),
                    Event::InlineMath(s) | Event::DisplayMath(s) => leaf(format!("math:{s}")),
                    Event::Html(s) => leaf(format!("t:{s}")),
                    Event::InlineHtml(s) => {
                        if s.starts_with("<br") {
                            leaf("hard")
                        } else {
                            leaf(format!("ih:{s}"))
                        }
                    }
                    Event::FootnoteReference(s) => leaf(format!("fn:{s}")),
                    Event::SoftBreak => leaf("soft"),
                    Event::HardBreak => leaf("hard"),
                    Event::Rule => leaf("hr"),
                    Event::TaskListMarker(c) => leaf(format!("task:{c}")),
                    _ => leaf("other"),
                };
                stack.last_mut().unwrap().kids.push(n);
            }
        }
    }
    let mut root = stack.pop().unwrap();
    plain_code(&mut root);
    tidy(root).unwrap_or_else(|| leaf("root"))
}

/// List markers and tabs inside what CommonMark takes for code are spelling, not meaning.
fn plain_code(n: &mut Node) {
    if n.name.starts_with("pre:") {
        for k in &mut n.kids {
            let t = k
                .name
                .replace('\t', "    ")
                .replace("[X]", "[x]")
                .replace("* ", "- ")
                .replace("+ ", "- ")
                .replace(") ", ". ");
            let t: Vec<&str> = t.split('\n').map(str::trim).collect();
            k.name = t.join("\n");
        }
    }
    n.kids.iter_mut().for_each(plain_code);
}

pub fn show(n: &Node) -> String {
    if n.kids.is_empty() {
        return n.name.clone();
    }
    format!(
        "{}({})",
        n.name,
        n.kids.iter().map(show).collect::<Vec<_>>().join(" ")
    )
}

/// Delupad's fresh writing of a note, with the blank lines CommonMark needs where Delupad does
/// not: before a numbered item not starting at 1, and before an empty item, which can't
/// interrupt a paragraph. (The expected reading; what the writer means.)
pub fn spaced(canon: &str) -> String {
    let mut out = String::new();
    let mut fence = false;
    for line in canon.split_inclusive('\n') {
        let words = line.trim_start_matches([' ', '\t', '>']);
        let lead = &line[..line.len() - words.len()];
        if words.starts_with("```") {
            fence = !fence;
        }
        let d = words.len() - words.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let numbered = d > 0 && words[d..].starts_with(['.', ')']) && &words[..d] != "1";
        let empty = matches!(words.trim_end(), "-" | "*" | "+" | "1." | "1)");
        if !fence && (numbered || empty) && !out.is_empty() {
            out.push_str(lead.trim_end_matches([' ', '\t']));
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}
