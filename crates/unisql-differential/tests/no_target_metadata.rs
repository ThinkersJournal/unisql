// SPDX-License-Identifier: MIT OR Apache-2.0
//! DESIGN.md 4.2: library code never queries a target database for column properties.
//! This is a text check over every tracked library source file; it cannot see a query built
//! from pieces.

use std::path::Path;
use std::process::Command;

const FORBIDDEN: &[&str] = &[
    "information_schema",
    "pg_catalog",
    "pg_attribute",
    "table_info",
    "table_xinfo",
    "show columns",
    "show full columns",
    "show fields",
    "describe table",
    "column_decltype",
    "columns_for_describe",
];

fn hits(source: &str) -> Vec<&'static str> {
    let text = source.to_lowercase();
    FORBIDDEN
        .iter()
        .copied()
        .filter(|f| text.contains(f))
        .collect()
}

#[test]
fn the_matcher_finds_a_metadata_query() {
    assert_eq!(hits("PRAGMA table_info(t)"), ["table_info"]);
    assert_eq!(hits("SHOW COLUMNS FROM t"), ["show columns"]);
    assert_eq!(
        hits("SELECT * FROM INFORMATION_SCHEMA.COLUMNS"),
        ["information_schema"]
    );
}

#[test]
fn library_sources_do_not_query_target_column_metadata() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("git")
        .args(["ls-files", "-z", "--", "crates/*/src/*.rs"])
        .current_dir(&root)
        .output()
        .expect("git ls-files runs");
    assert!(out.status.success(), "git ls-files failed");
    let list = String::from_utf8(out.stdout).expect("utf-8 paths");
    // The differential harness talks to real engines by design and is not published.
    let files: Vec<&str> = list
        .split('\0')
        .filter(|f| !f.is_empty() && !f.starts_with("crates/unisql-differential/"))
        .collect();
    assert!(
        files.contains(&"crates/unisql-core/src/print.rs"),
        "the file list is not the library sources: {files:?}"
    );
    let found: Vec<String> = files
        .iter()
        .flat_map(|f| {
            let source = std::fs::read_to_string(root.join(f)).expect("tracked file is readable");
            hits(&source).into_iter().map(move |h| format!("{f}: {h}"))
        })
        .collect();
    assert!(found.is_empty(), "see docs/DESIGN.md 4.2: {found:#?}");
}
