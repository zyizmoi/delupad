//! Counts with their noun: "1 note", "2 notes".

/// `n` and the singular noun when `n` is 1, otherwise `n` and the plural.
pub(crate) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// `count` for nouns that add an "s".
pub(crate) fn counted(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

/// The connection chip's parts: "1 connection", "2 tensions", "3 proposed".
pub(crate) fn chip_parts(n: usize, t: usize, p: usize) -> Vec<String> {
    let mut parts = vec![if n + p == 0 {
        "Connections".to_string()
    } else {
        counted(n, "connection")
    }];
    if t > 0 {
        parts.push(counted(t, "tension"));
    }
    if p > 0 {
        parts.push(format!("{p} proposed"));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_is_singular() {
        assert_eq!(counted(1, "connection"), "1 connection");
        assert_eq!(counted(0, "note"), "0 notes");
        assert_eq!(counted(2, "tension"), "2 tensions");
        assert_eq!(count(1, "item", "items"), "1 item");
    }

    #[test]
    fn chip_reads_right() {
        assert_eq!(chip_parts(1, 1, 0), ["1 connection", "1 tension"]);
        assert_eq!(
            chip_parts(3, 2, 1),
            ["3 connections", "2 tensions", "1 proposed"]
        );
        assert_eq!(chip_parts(0, 0, 0), ["Connections"]);
    }
}
