//! Self-update: removed from Delu Pad.
//!
//! The fork's updater read a manifest from Delu Pad's download server, fetched signed
//! packages with `curl` and swapped the app bundle. Delu Pad makes no network call of
//! its own for updates: the code, the Settings row, the sidebar pill, the menu item and
//! the self-test are gone, along with the delu endpoints and the release signing key.
//!
//! TODO(release feed): when Delu has its own release feed (docs/spec/VERSIONING.md section 9
//! to 11, the release workflow that publishes signed packages), bring an updater back as
//! an explicit opt-in: a Settings switch that is off by default, one HTTPS host from
//! `cicd/network-allowlist.txt`, a signature check, and a row for it in docs/architecture/network.md.
//! Until then new versions come from the release page, and nothing here touches the network.

/// `a` is a later version than `b`, by SemVer precedence: dotted numbers (a missing part is 0), then
/// the pre-release part. A release is later than any pre-release of it; pre-release identifiers
/// compare one by one, numbers by value and below words (`-beta.2` is later than `-beta.1`, and
/// `-beta.10` than `-beta.2`; `-rc.1` is later than `-beta.9`; a longer list is later than its own prefix).
/// Build metadata after `+` is ignored. Used by the "what's new" card.
pub(crate) fn newer(a: &str, b: &str) -> bool {
    use std::cmp::Ordering;
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Id {
        Num(u64),
        Word(String),
    }
    // numbers, then the pre-release identifiers (None for a release)
    let parts = |v: &str| -> Option<(Vec<u64>, Option<Vec<Id>>)> {
        let v = v.split_once('+').map_or(v, |(core, _)| core);
        let (numbers, pre) = match v.split_once('-') {
            Some((n, p)) => (n, Some(p)),
            None => (v, None),
        };
        let numbers = numbers
            .split('.')
            .map(|p| p.parse().ok())
            .collect::<Option<Vec<u64>>>()?;
        let pre = match pre {
            None => None,
            Some(p) => Some(
                p.split('.')
                    .map(|id| match id {
                        "" => None,
                        n if n.bytes().all(|c| c.is_ascii_digit()) => n.parse().ok().map(Id::Num),
                        w if w.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') => {
                            Some(Id::Word(w.to_owned()))
                        }
                        _ => None,
                    })
                    .collect::<Option<Vec<Id>>>()?,
            ),
        };
        Some((numbers, pre))
    };
    let (Some((mut a, a_pre)), Some((mut b, b_pre))) = (parts(a), parts(b)) else {
        return false;
    };
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    let pre = match (&a_pre, &b_pre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => x.cmp(y),
    };
    a.cmp(&b).then(pre) == Ordering::Greater
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn versions_compare_numerically() {
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("0.2", "0.1.9"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(!newer("0.1.3", "0.1.3"));
        assert!(!newer("0.1.3.0", "0.1.3"));
        assert!(!newer("0.1.2", "0.1.3"));
        assert!(!newer("0.1.x", "0.1.3"));
        // A release candidate comes before the release it leads up to, and
        // after the one before it.
        assert!(!newer("0.1.15-rc.1", "0.1.15-rc.1"));
        assert!(newer("0.1.15-rc.1", "0.1.14"));
        assert!(newer("0.1.15-rc.2", "0.1.15-rc.1"));
        assert!(!newer("0.1.15-rc.1", "0.1.15-rc.2"));
        assert!(newer("0.1.15", "0.1.15-rc.1"));
        assert!(!newer("0.1.15-rc.1", "0.1.15"));
    }

    #[test]
    fn numbered_prereleases_are_ordered() {
        // SemVer 2.0 precedence, item 11.
        let ascending = [
            "0.2.0-alpha",
            "0.2.0-alpha.1",
            "0.2.0-alpha.beta",
            "0.2.0-beta",
            "0.2.0-beta.1",
            "0.2.0-beta.2",
            "0.2.0-beta.10",
            "0.2.0-beta.11",
            "0.2.0-nightly.20261204",
            "0.2.0-nightly.20261205",
            "0.2.0-rc.1",
            "0.2.0",
        ];
        for (i, lo) in ascending.iter().enumerate() {
            for hi in &ascending[i + 1..] {
                assert!(newer(hi, lo), "{hi} should be newer than {lo}");
                assert!(!newer(lo, hi), "{lo} should not be newer than {hi}");
            }
            assert!(!newer(lo, lo), "{lo} is not newer than itself");
        }
        // The last stable is below every pre-release of the next version, and a nightly of 0.1.1 is above 0.1.0.
        assert!(newer("0.1.1-nightly.20261204", "0.1.0"));
        assert!(!newer("0.1.0-nightly.20261204", "0.1.0"));
        assert!(newer("0.1.0", "0.1.0-beta.99"));
        // Build metadata never counts.
        assert!(!newer(
            "0.1.0-nightly.20261204+abc1234",
            "0.1.0-nightly.20261204+def5678"
        ));
        assert!(newer(
            "0.1.0-nightly.20261205+abc1234",
            "0.1.0-nightly.20261204+def5678"
        ));
        // Not a version: never newer, in either direction.
        assert!(!newer("0.1.0-", "0.1.0-beta.1") && !newer("0.1.0-beta.1", "0.1.0-"));
        assert!(!newer("0.1.0-beta..1", "0.1.0") && !newer("0.1.0", "0.1.0-be ta"));
    }
}
