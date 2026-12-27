// SPDX-License-Identifier: MIT OR Apache-2.0
//! Golden: what every MySQL optimizer-hint statement translates to (or is refused with) across the tested
//! directions and the pairs that stay cross-dialect. Written before hints were kept for the same dialect, so
//! it holds that change to the same-dialect path alone. `UNISQL_BLESS=1` rewrites the file.

use std::fmt::Write as _;
use unisql::{Options, translate};

const STATEMENTS: &[(&str, &str)] = &[
    ("use_index", "SELECT a FROM t USE INDEX (i)"),
    ("force_index", "SELECT a FROM t FORCE INDEX (i)"),
    ("ignore_index", "SELECT a FROM t IGNORE INDEX (i)"),
    (
        "straight_join_operator",
        "SELECT u.id FROM u STRAIGHT_JOIN o ON o.x = u.id",
    ),
    ("select_straight_join", "SELECT STRAIGHT_JOIN a FROM t"),
    ("select_sql_no_cache", "SELECT SQL_NO_CACHE a FROM t"),
    ("update_low_priority", "UPDATE LOW_PRIORITY t SET a = 1"),
    (
        "insert_high_priority",
        "INSERT HIGH_PRIORITY INTO t (a) VALUES (1)",
    ),
];

/// The nine tested directions, the pairs between MySQL and MariaDB (different engines: gated), and the
/// same-dialect pairs of the dialects that have no such hints.
const CROSS: &[(&str, &str)] = &[
    ("postgres", "sqlite"),
    ("sqlite", "postgres"),
    ("postgres", "mysql"),
    ("postgres", "mariadb"),
    ("mysql", "postgres"),
    ("mysql", "sqlite"),
    ("mariadb", "postgres"),
    ("sqlite", "mysql"),
    ("sqlite", "mariadb"),
    ("mysql", "mariadb"),
    ("mariadb", "mysql"),
    ("postgres", "postgres"),
    ("sqlite", "sqlite"),
];

fn render(pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (name, sql) in STATEMENTS {
        for (source, target) in pairs {
            let got = match translate(sql, source, target, &Options::default()) {
                Ok(t) => format!("OK\t{}\t{:?}", t.sql, t.report),
                Err(e) => format!("ERR\t{e:?}"),
            };
            writeln!(out, "{name}\t{source}->{target}\t{got}").unwrap();
        }
    }
    out
}

#[test]
fn hint_statements_translate_as_they_did_across_the_other_pairs() {
    let got = render(CROSS);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/hint_golden.tsv");
    if std::env::var("UNISQL_BLESS").is_ok() {
        std::fs::write(path, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    assert_eq!(
        want, got,
        "a cross-dialect hint result changed; review the diff and rerun with UNISQL_BLESS=1 only if intended"
    );
}
