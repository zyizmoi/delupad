//! Self-update: removed from Delupad.
//!
//! The fork's updater read a manifest from Delupad's download server, fetched signed
//! packages with `curl` and swapped the app bundle. Delupad makes no network call of
//! its own for updates: the code, the Settings row, the sidebar pill, the menu item and
//! the self-test are gone, along with the delu endpoints and the release signing key.
//!
//! TODO(release feed): when Delu has its own release feed (docs/spec/VERSIONING.md section 9
//! to 11, the release workflow that publishes signed packages), bring an updater back as
//! an explicit opt-in: a Settings switch that is off by default, one HTTPS host from
//! `cicd/network-allowlist.txt`, a signature check, and a row for it in docs/architecture/network.md.
//! Until then new versions come from the release page, and nothing here touches the network.

/// `a` is a later version than `b`, by SemVer 2.0.0 precedence (semver.org §11), via the
/// `semver` crate (already in the tree through `rustc_version`; MIT/Apache-2.0 passes
/// `cargo deny`): numeric core first, then dot-separated pre-release identifiers compared
/// numerically or lexically (numbers below words, a longer list above its own prefix), a
/// release above every pre-release of it, build metadata after `+` ignored. That gives the
/// channel order in docs/spec/VERSIONING.md §7 (`-alpha.N` < `-beta.N` < `-rc.N` < release,
/// `-nightly.YYYYMMDD` between beta and rc of the same core, and a pre-release of the next
/// core above the last stable). Anything that is not strict SemVer (a short core like `0.2`,
/// a leading zero like `0.2.0-beta.01`) is never newer, in either direction. Used by the
/// "what's new" card; nothing here touches the network.
pub(crate) fn newer(a: &str, b: &str) -> bool {
    // `cmp_precedence`, not `Ord`: the crate's `Ord` breaks ties on build metadata, and
    // §11 says build metadata never counts for precedence.
    match (semver::Version::parse(a), semver::Version::parse(b)) {
        (Ok(a), Ok(b)) => a.cmp_precedence(&b) == std::cmp::Ordering::Greater,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn versions_follow_semver_precedence() {
        // SemVer 2.0.0 §11, in the channel order of VERSIONING.md §7. Every pair is
        // checked both ways below.
        let ascending = [
            "0.2.0-alpha",
            "0.2.0-alpha.1",
            "0.2.0-alpha.3",
            "0.2.0-alpha.beta",
            "0.2.0-beta",
            "0.2.0-beta.1",
            "0.2.0-beta.2",
            "0.2.0-beta.9",
            "0.2.0-beta.10",
            "0.2.0-beta.11",
            "0.2.0-nightly.20261204",
            "0.2.0-nightly.20261205",
            "0.2.0-rc.1",
            "0.2.0-rc.2",
            "0.2.0",
            // A pre-release of the next core sits above the last stable.
            "0.2.1-beta.1",
            "0.2.1",
        ];
        for (i, lo) in ascending.iter().enumerate() {
            for hi in &ascending[i + 1..] {
                assert!(newer(hi, lo), "{hi} should be newer than {lo}");
                assert!(!newer(lo, hi), "{lo} should not be newer than {hi}");
            }
            assert!(!newer(lo, lo), "{lo} is not newer than itself");
        }
        // Core numbers compare numerically, never lexically.
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(newer("0.1.15-rc.1", "0.1.14"));
    }

    #[test]
    fn invalid_versions_are_never_newer() {
        for bad in [
            "0.2",
            "0.1.3.0",
            "0.2.0-beta.01",
            "0.2.0-",
            "0.2.0-beta..1",
            "v0.2.0",
            "0.1.x",
            "",
        ] {
            assert!(
                !newer(bad, "0.2.0"),
                "{bad:?} is not SemVer, so never newer"
            );
            assert!(
                !newer("0.2.0", bad),
                "0.2.0 is not newer than unparsable {bad:?}"
            );
        }
        // Build metadata never counts for precedence.
        assert!(!newer("0.2.0+build2", "0.2.0+build1"));
        assert!(!newer("0.2.0+build1", "0.2.0+build2"));
        assert!(newer("0.2.0", "0.2.0-beta.1+build5"));
    }
}
