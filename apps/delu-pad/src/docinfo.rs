//! 文档信息 and 属性 data for the Note sheet (`note_sheet.rs`): the `DocInfo`
//! snapshot fields (概览 times and 文档统计), the front-matter `properties()` list
//! and `format_size`. The sheet's renders live in `note_sheet.rs`; this module is
//! the pure helpers it and the tests share. 访问记录 / 操作记录 / 隐私设置 and the
//! owner / interaction stats are cloud-only.

/// 字数, 字符数 and the text they run over: `delu_doc::doc_stats`, which `delu info` counts with too.
pub use delu_doc::doc_stats::{char_count, doc_text, word_count};

#[derive(Clone, Debug, PartialEq)]
pub struct DocInfo {
    pub created: u64,
    pub modified: u64,
    pub words: usize,
    pub chars: usize,
    pub size: u64,
    /// Where the file is, and whether it was opened on its own (本机文件) rather than inside a folder.
    pub path: Option<std::path::PathBuf>,
    /// `path` as a person reads it (`Workspace::shown_path`).
    pub shown: String,
    pub local: bool,
    /// The top-level folder it lives in (none for a file opened on its own).
    pub place: String,
}

pub fn format_size(n: u64) -> String {
    const K: f64 = 1024.;
    let f = n as f64;
    if f < K {
        format!("{n} B")
    } else if f < K * K {
        format!("{:.2} KB", f / K)
    } else if f < K * K * K {
        format!("{:.2} MB", f / K / K)
    } else {
        format!("{:.2} GB", f / K / K / K)
    }
}

/// The key and value of every top-level front-matter line, in order, for the Properties
/// sheet. Keys are enumerated by line (the one thing `delu_md` does not list), but each
/// value is read by `delu_md` itself, so comments, quoted commas and flow lists read as
/// written there: `- cities  # old` is `cities`, `tags: [a, b] # note` is `a, b` (X03-10).
/// A list's items join as "a, b"; a key with no readable value (a block scalar, an empty
/// list) shows empty. A repeated key keeps its first value, as `delu_md` reads it.
pub(crate) fn properties(front: &str) -> Vec<(String, String)> {
    // `delu_md` reads a whole note (fences at the top); `front_matter_of` gives that, and
    // a bare block is wrapped so both shapes read the same.
    let trimmed = front.trim_start_matches('\u{feff}');
    let wrapped;
    let src = if trimmed.starts_with("---") {
        front
    } else if front.is_empty() {
        return Vec::new();
    } else {
        wrapped = format!("---\n{front}---\n");
        &wrapped
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for line in src.lines() {
        let t = line.trim();
        if t.is_empty() || t == "---" || t == "..." || t.starts_with('#') {
            continue;
        }
        // A top-level key line only: items and nested lines belong to the key above.
        if line.starts_with([' ', '\t']) || t.starts_with("- ") {
            continue;
        }
        let Some((k, _)) = t.split_once(':') else {
            continue;
        };
        let key = k.trim().trim_matches(['"', '\'']).to_owned();
        if key.is_empty() || out.iter().any(|(seen, _)| seen == &key) {
            continue;
        }
        let value = match delu_md::frontmatter_get_list(src, &key) {
            Some(items) => items.join(", "),
            None => delu_md::frontmatter_get(src, &key).unwrap_or_default(),
        };
        out.push((key, value));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{format_size, properties};

    #[test]
    fn properties_list_keys_and_values_as_written() {
        let front = "---\ntitle: \"My Post\"\nstatus: draft\ntags:\n  - cities\n  - housing\nlinks: [a, b]\n# note\n---\n";
        assert_eq!(
            properties(front),
            [
                ("title".to_owned(), "My Post".to_owned()),
                ("status".to_owned(), "draft".to_owned()),
                ("tags".to_owned(), "cities, housing".to_owned()),
                ("links".to_owned(), "a, b".to_owned()),
            ]
        );
        assert!(properties("").is_empty());
    }

    #[test]
    fn properties_read_comments_and_quoted_commas_as_delud_md_does() {
        // X03-10: the hand-rolled reader showed `cities  # old`, `b] # note` and split
        // a quoted comma; delu_md's readers do not.
        let front = "---\ntags:\n  - cities  # old\n  - \"housing, big\"  # note\nlinks: [a, b] # note\nstatus: draft # mine\naliases: Solo\nempty:\n---\n";
        assert_eq!(
            properties(front),
            [
                ("tags".to_owned(), "cities, housing, big".to_owned()),
                ("links".to_owned(), "a, b".to_owned()),
                ("status".to_owned(), "draft".to_owned()),
                ("aliases".to_owned(), "Solo".to_owned()),
                ("empty".to_owned(), String::new()),
            ]
        );
    }

    #[test]
    fn sizes_read_as_the_finder_says() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1_898_000), "1.81 MB");
    }
}
