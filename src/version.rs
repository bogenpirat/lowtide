//! Semantic versions (`major.minor.patch[-pre][+build]`).
//!
//! Shared by `build.rs`, which checks the version the pipeline bakes in, and
//! the updater, which compares that version with the tags of GitHub releases.
//! Build metadata is accepted and ignored, as semver precedence demands, so a
//! development build `1.2.0+abc1234` counts as equal to release 1.2.0.

use std::cmp::Ordering;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// Pre-release identifiers after `-`, e.g. `dev` or `beta.1`.
    pub pre: Option<String>,
}

impl Version {
    /// `1.2.3`, `1.2.3-beta.1`, `1.2.3+abc`; a leading `v` is allowed.
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.strip_prefix('v').unwrap_or(text);
        let (rest, build) = match text.split_once('+') {
            Some((rest, build)) => (rest, Some(build)),
            None => (text, None),
        };
        if let Some(build) = build
            && !valid_identifiers(build, false)
        {
            return None;
        }
        let (core, pre) = match rest.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (rest, None),
        };
        if let Some(pre) = pre
            && !valid_identifiers(pre, true)
        {
            return None;
        }
        let mut parts = core.split('.');
        let (Some(major), Some(minor), Some(patch), None) = (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        Some(Version {
            major: numeric(major)?,
            minor: numeric(minor)?,
            patch: numeric(patch)?,
            pre: pre.map(str::to_string),
        })
    }

    /// Only the tags the release workflow creates: `vX.Y.Z`.
    pub fn parse_release_tag(tag: &str) -> Option<Version> {
        let core = tag.strip_prefix('v')?;
        if core.contains(['-', '+']) {
            return None;
        }
        Version::parse(core)
    }
}

/// A number without leading zeros.
fn numeric(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) || (text.len() > 1 && text.starts_with('0')) {
        return None;
    }
    text.parse().ok()
}

/// Dot-separated `[0-9A-Za-z-]` identifiers; numeric pre-release ones have no leading zeros.
fn valid_identifiers(text: &str, pre_release: bool) -> bool {
    text.split('.').all(|id| {
        !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !(pre_release && id.len() > 1 && id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit()))
    })
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                // A pre-release comes before its release.
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(a), Some(b)) => compare_pre(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Identifier by identifier: numbers numerically and below text, text in ASCII order,
/// and a shorter list first when all shared identifiers are equal.
fn compare_pre(a: &str, b: &str) -> Ordering {
    let mut left = a.split('.');
    let mut right = b.split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre {
            write!(f, "-{pre}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap_or_else(|| panic!("{text} should parse"))
    }

    #[test]
    fn parses_core_pre_release_and_build() {
        assert_eq!(v("1.2.3"), Version { major: 1, minor: 2, patch: 3, pre: None });
        assert_eq!(v("v0.10.0"), Version { major: 0, minor: 10, patch: 0, pre: None });
        assert_eq!(v("0.0.0-dev").pre.as_deref(), Some("dev"));
        assert_eq!(v("1.2.3-beta.1+abc1234").pre.as_deref(), Some("beta.1"));
    }

    #[test]
    fn rejects_malformed_versions() {
        for bad in ["", "1", "1.2", "1.2.3.4", "01.2.3", "1.02.3", "1.2.x", "1.2.3-", "1.2.3+", "1.2.3-01", "banana", " 1.2.3"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn release_tags_are_strict() {
        assert_eq!(Version::parse_release_tag("v1.2.3"), Some(v("1.2.3")));
        for bad in ["1.2.3", "v1.2.3-rc.1", "v1.2.3+abc", "latest-build", "v1.2"] {
            assert_eq!(Version::parse_release_tag(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn orders_by_semver_precedence() {
        let ordered = ["0.0.0-dev", "0.1.0", "0.9.0", "0.10.0", "1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0", "1.0.1", "1.1.0", "2.0.0"];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn build_metadata_does_not_count() {
        assert_eq!(v("1.2.0+abc1234"), v("1.2.0"));
        assert!(v("1.2.0+abc1234") < v("1.2.1"));
    }

    #[test]
    fn displays_without_build_metadata() {
        assert_eq!(v("v1.2.3-rc.1+abc").to_string(), "1.2.3-rc.1");
    }
}
