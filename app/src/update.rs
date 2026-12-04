//! Self-update: removed from Delu Pad.
//!
//! The fork's updater read a manifest from Quiet's download server, fetched signed
//! packages with `curl` and swapped the app bundle. Delu Pad makes no network call of
//! its own for updates: the code, the Settings row, the sidebar pill, the menu item and
//! the self-test are gone, along with the quiet.md endpoints and the release signing key.
//!
//! TODO(release feed): when Delu has its own release feed (docs/VERSIONING.md section 9
//! to 11, the release workflow that publishes signed packages), bring an updater back as
//! an explicit opt-in: a Settings switch that is off by default, one HTTPS host from
//! `cicd/network-allowlist.txt`, a signature check, and a row for it in docs/network.md.
//! Until then new versions come from the release page, and nothing here touches the network.

/// `a` is a later version than `b` (dotted numbers; a missing part is 0; a
/// `-rc.1` suffix comes before the release it leads up to, and two candidates
/// of the same release do not replace each other). Used by the "what's new" card.
pub(crate) fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Option<(Vec<u64>, bool)> {
        let (numbers, suffix) = v.split_once('-').unwrap_or((v, ""));
        let numbers = numbers.split('.').map(|p| p.parse().ok()).collect::<Option<Vec<u64>>>()?;
        Some((numbers, suffix.is_empty()))
    };
    let (Some((mut a, a_released)), Some((mut b, b_released))) = (parts(a), parts(b)) else { return false };
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    (a, a_released) > (b, b_released)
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
        // A release candidate comes before the release it leads up to, and after the one before it.
        assert!(!newer("0.1.15-rc.1", "0.1.15-rc.1"));
        assert!(newer("0.1.15-rc.1", "0.1.14"));
        assert!(!newer("0.1.15-rc.2", "0.1.15-rc.1"));
        assert!(newer("0.1.15", "0.1.15-rc.1"));
    }
}
