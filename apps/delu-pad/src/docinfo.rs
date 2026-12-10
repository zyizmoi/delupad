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

/// The key and value of every top-level line of a note's front matter, in order, for the Properties
/// sheet. A list's items (a block list under its key) join as "a, b". Nothing is changed or guessed:
/// a value is the text as written, minus its quotes. Comments and blank lines are left out.
pub(crate) fn properties(front: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in front.lines() {
        let t = line.trim();
        if t.is_empty() || t == "---" || t == "..." || t.starts_with('#') {
            continue;
        }
        let indented = line.starts_with([' ', '\t']) || t.starts_with("- ");
        if indented {
            let item = t.trim_start_matches('-').trim().trim_matches(['"', '\'']);
            if let Some(last) = out.last_mut()
                && !item.is_empty()
            {
                if !last.1.is_empty() {
                    last.1.push_str(", ");
                }
                last.1.push_str(item);
            }
        } else if let Some((k, v)) = t.split_once(':') {
            let v = v.trim().trim_start_matches('[').trim_end_matches(']');
            out.push((
                k.trim().trim_matches(['"', '\'']).to_owned(),
                v.trim().trim_matches(['"', '\'']).to_owned(),
            ));
        }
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
    fn sizes_read_as_the_finder_says() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1_898_000), "1.81 MB");
    }
}
