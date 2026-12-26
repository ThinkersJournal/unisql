// SPDX-License-Identifier: MIT OR Apache-2.0
//! Syntax the parser reads and the IR cannot express is refused, never dropped.

use unisql::{Error, Options, ReadError, translate};

#[test]
fn unexpressible_syntax_is_refused() {
    let mut failures = Vec::new();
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
        (
            "postgres",
            "SELECT 1 UNION BY NAME SELECT 2",
            "set_quantifier",
        ),
        ("mysql", "UPDATE t ON CLUSTER c SET a = 1", "update_option"),
        (
            "mysql",
            "DELETE FROM t ON CLUSTER c WHERE a = 1",
            "delete_option",
        ),
        (
            "sqlite",
            "CREATE TABLE t (a INTEGER) STRICT, WITHOUT ROWID",
            "create_table.clause",
        ),
    ] {
        match translate(sql, source, "postgres", &Options::default()) {
            Err(Error::Read(ReadError::NotInIr { construct, .. })) if construct == want => {}
            other => failures.push(format!("{source}: {sql}: want `{want}`, got {other:?}")),
        }
    }
    // Every case is tried, so a break names each refusal it breaks, not only the first.
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Probe result at today's sqlparser (0.64), not a refusal rule: `SETTINGS` (a ClickHouse clause) is a
/// syntax error in all four source dialects, so it never reaches a refusal. This pins that, so a parser
/// that starts accepting it is noticed (and the test then moves to `unexpressible_syntax_is_refused`).
#[test]
fn settings_clause_is_a_syntax_error_in_every_source() {
    for source in ["postgres", "sqlite", "mysql", "mariadb"] {
        for sql in [
            "SELECT a FROM t SETTINGS max_threads = 1",
            "UPDATE t SET a = 1 SETTINGS x = 1",
        ] {
            match translate(sql, source, "postgres", &Options::default()) {
                Err(Error::Read(ReadError::Syntax(_))) => {}
                other => panic!("{source}: {sql}: {other:?}"),
            }
        }
    }
}
