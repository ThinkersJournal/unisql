// SPDX-License-Identifier: MIT OR Apache-2.0
//! A `VALUES` query: the uses whose meaning differs between engines are refused.

use unisql::{Options, translate};

fn ok(sql: &str, source: &str) -> bool {
    translate(sql, source, "sqlite", &Options::default()).is_ok()
}

#[test]
fn refusals() {
    // The control: the plain forms are read.
    assert!(ok("VALUES (1, 'a'), (NULL, 'b')", "postgres"));
    assert!(ok("VALUES ROW(1), ROW(2)", "mysql"));
    for sql in [
        "VALUES (1), (2) ORDER BY 1",
        "VALUES (1), (2) LIMIT 1",
        "SELECT 1 UNION VALUES (2) ORDER BY 1",
        "SELECT * FROM (VALUES (1)) AS t",
        "WITH t AS (VALUES (1)) SELECT * FROM t",
        "VALUES (1), ('a')",
        "VALUES (1, 2), (3)",
        "VALUES ROW(1, 2)",
    ] {
        assert!(!ok(sql, "postgres"), "{sql}");
    }
}
