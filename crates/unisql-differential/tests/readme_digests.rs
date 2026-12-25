// SPDX-License-Identifier: MIT OR Apache-2.0
//! Every image digest the README names for the differential engines is the digest the CI workflow
//! runs, so the README cannot say one engine build while CI runs another.

use std::collections::BTreeSet;
use std::path::Path;

fn digests(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = text;
    while let Some(i) = rest.find("sha256:") {
        let hex: String = rest[i + 7..]
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .collect();
        if hex.len() == 64 {
            found.insert(hex);
        }
        rest = &rest[i + 7..];
    }
    found
}

#[test]
fn the_readme_digests_are_the_ones_ci_runs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let readme = digests(&std::fs::read_to_string(root.join("README.md")).unwrap());
    let mut ci = BTreeSet::new();
    for f in std::fs::read_dir(root.join(".github/workflows")).unwrap() {
        let f = f.unwrap().path();
        if f.extension().is_some_and(|e| e == "yml" || e == "yaml") {
            ci.extend(digests(&std::fs::read_to_string(f).unwrap()));
        }
    }
    assert!(readme.len() >= 2, "README names {} digests", readme.len());
    let missing: Vec<_> = readme.difference(&ci).collect();
    assert!(
        missing.is_empty(),
        "README digests CI does not run: {missing:?}"
    );
}

/// The comparison can fail: a digest CI does not run is reported.
#[test]
fn the_comparison_can_fail() {
    let a = digests(&format!("sha256:{}", "a".repeat(64)));
    let b = digests(&format!("sha256:{}", "b".repeat(64)));
    assert_eq!(a.difference(&b).count(), 1);
}
