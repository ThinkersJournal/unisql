// SPDX-License-Identifier: MIT OR Apache-2.0
//! Syntax the parser reads and the IR cannot express is refused, never dropped.

use unisql::{Error, Options, ReadError, translate};

#[test]
fn unexpressible_syntax_is_refused() {
    for (source, sql, want) in [
        ("postgres", "SELECT a FROM ONLY t", "table_option"),
        ("sqlite", "SELECT a FROM t INDEXED BY i", "table_option"),
        ("sqlite", "SELECT a FROM t NOT INDEXED", "table_option"),
        (
            "postgres",
            "SELECT a FROM t JOIN u USING (a) AS j",
            "join_using_alias",
        ),
        (
            "postgres",
            "INSERT INTO t (a) OVERRIDING SYSTEM VALUE VALUES (1)",
            "insert_option",
        ),
        (
            "postgres",
            "INSERT INTO t (a) VALUES (1) ON CONFLICT (a) WHERE a > 0 DO NOTHING",
            "on_conflict_predicate",
        ),
    ] {
        match translate(sql, source, "postgres", &Options::default()) {
            Err(Error::Read(ReadError::NotInIr { construct, .. })) => {
                assert_eq!(construct, want, "{sql}");
            }
            other => panic!("{sql}: {other:?}"),
        }
    }
}
