//! The README banner once kept showing `0.3.0-alpha` long after the crates moved on.
//! Every user-facing document that names the release must name the current one.

use std::path::{Path, PathBuf};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Documents that state which release they describe.
const DOCUMENTS: &[&str] = &[
    "README.md",
    "docs/assets/banner.svg",
    "CONTRIBUTING.md",
    "ROADMAP.md",
    "docs/GETTING_STARTED.md",
    "docs/SPECIFICATION.md",
    "docs/VISION.md",
    "docs/GOOD_FIRST_ISSUES.md",
    "docs/AGENT_GUIDE.md",
    "scripts/install.sh",
];

/// The roadmap names future milestones on purpose, so only these may mention other alphas.
const MAY_NAME_OTHER_RELEASES: &[&str] = &["ROADMAP.md"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `X.Y.Z-alpha` or `X.Y.Z-alpha.N` written in `text`.
fn alpha_versions(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(offset) = text[from..].find("-alpha") {
        let at = from + offset;
        let mut start = at;
        while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
            start -= 1;
        }
        let mut end = at + "-alpha".len();
        if end + 1 < bytes.len() && bytes[end] == b'.' && bytes[end + 1].is_ascii_digit() {
            end += 1;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
        }
        if start < at && bytes[start].is_ascii_digit() {
            found.push(text[start..end].to_string());
        }
        from = at + "-alpha".len();
    }
    found
}

#[test]
fn documents_name_the_current_release() {
    for document in DOCUMENTS {
        let text = std::fs::read_to_string(root().join(document))
            .unwrap_or_else(|err| panic!("cannot read {document}: {err}"));
        assert!(
            text.contains(VERSION),
            "{document} does not mention the current version {VERSION}"
        );
        if MAY_NAME_OTHER_RELEASES.contains(document) {
            continue;
        }
        for version in alpha_versions(&text) {
            assert_eq!(
                version, VERSION,
                "{document} still names {version}; the crates are at {VERSION}"
            );
        }
    }
}

#[test]
fn alpha_versions_are_read_whole() {
    assert_eq!(
        alpha_versions("old 0.3.0-alpha, now `0.4.0-alpha.2` and 0.4.0-alpha.10; -alpha alone"),
        vec!["0.3.0-alpha", "0.4.0-alpha.2", "0.4.0-alpha.10"]
    );
}
