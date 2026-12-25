// SPDX-License-Identifier: MIT OR Apache-2.0
//! The row rules the README states for the checked-in matrix files, read back from the files
//! (no engine needed): ten columns; `config` ends `schema=none`; `enabled` is yes or no; a `no` has
//! reason `missing` or `wrong`; a `yes` has no reason and a `tier=`; a conditional row's note starts
//! `allowance=`; and the strict leaf of an allowance leaf is `no/wrong`, except under a named collation.

use std::collections::BTreeMap;
use std::path::Path;

type Row = BTreeMap<String, String>;

fn files() -> Vec<(String, Vec<Row>)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut out = Vec::new();
    for dir in std::fs::read_dir(crates).unwrap() {
        for f in std::fs::read_dir(dir.unwrap().path()).into_iter().flatten() {
            let f = f.unwrap().path();
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            if !(name.starts_with("matrix-") && name.ends_with(".tsv")) {
                continue;
            }
            let text = std::fs::read_to_string(&f).unwrap().replace("\r\n", "\n");
            let mut lines = text.lines();
            let header: Vec<&str> = lines.next().unwrap().split('\t').collect();
            let rows = lines
                .filter(|l| !l.is_empty())
                .map(|l| {
                    let cols: Vec<&str> = l.split('\t').collect();
                    assert_eq!(cols.len(), header.len(), "{name}: {l}");
                    header
                        .iter()
                        .map(|h| h.to_string())
                        .zip(cols.iter().map(|c| c.to_string()))
                        .collect()
                })
                .collect();
            out.push((name, rows));
        }
    }
    out
}

#[test]
fn every_row_follows_the_documented_rules() {
    let files = files();
    let total: usize = files.iter().map(|(_, r)| r.len()).sum();
    assert!(
        total > 1000,
        "only {total} rows read from {} files",
        files.len()
    );
    for (name, rows) in &files {
        for r in rows {
            let ctx = format!("{name}: {}", r["subject"]);
            assert!(
                r["config"].ends_with("schema=none"),
                "{ctx}: config {}",
                r["config"]
            );
            match r["enabled"].as_str() {
                "yes" => {
                    assert!(r["reason"].is_empty(), "{ctx}: a yes row has a reason");
                    assert!(
                        ["tier=native", "tier=emulated", "tier=conditional"]
                            .iter()
                            .any(|t| r["metadata"].contains(t)),
                        "{ctx}: no tier in {}",
                        r["metadata"]
                    );
                }
                "no" => assert!(
                    ["missing", "wrong"].contains(&r["reason"].as_str()),
                    "{ctx}: reason {}",
                    r["reason"]
                ),
                other => panic!("{ctx}: enabled={other}"),
            }
            if r["metadata"].contains("tier=conditional") {
                assert_eq!(r["enabled"], "yes", "{ctx}");
                assert!(
                    r["note"].starts_with("allowance="),
                    "{ctx}: note {}",
                    r["note"]
                );
            }
        }
    }
}

#[test]
fn the_strict_leaf_of_an_allowance_leaf_is_wrong_unless_a_collation_is_named() {
    let mut checked = 0;
    for (name, rows) in files() {
        for r in &rows {
            if !(r["metadata"].contains("tier=conditional") && r["note"].starts_with("allowance="))
            {
                continue;
            }
            let Some((base, _)) = r["subject"].rsplit_once('.') else {
                continue;
            };
            let strict: Vec<&Row> = rows.iter().filter(|s| s["subject"] == base).collect();
            assert!(!strict.is_empty(), "{name}: no strict leaf `{base}`");
            for s in strict {
                checked += 1;
                let wrong = s["enabled"] == "no" && s["reason"] == "wrong";
                let collated = s["enabled"] == "yes" && s["config"].contains("collation=");
                assert!(
                    wrong || collated,
                    "{name}: `{base}` is {} {}",
                    s["enabled"],
                    s["reason"]
                );
            }
        }
    }
    assert!(checked > 100, "only {checked} strict leaves checked");
}

/// The check can fail: a row with a bare `yes` and no `collation=` would be caught.
#[test]
fn the_collation_exception_is_narrow() {
    let collated = files()
        .iter()
        .flat_map(|(_, r)| r.clone())
        .filter(|r| r["enabled"] == "yes" && r["config"].contains("collation="))
        .count();
    assert!(
        collated > 0,
        "no collation rows: the exception test would be vacuous"
    );
}
