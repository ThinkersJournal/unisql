// SPDX-License-Identifier: MIT OR Apache-2.0
//! The table-factor reader: a table function with plain arguments is read; every other option on a table or
//! a table function is refused by name. These run without a database (the `generate_series` cases in
//! `unisql-differential` need real engines).

use unisql::{Error, Options, ReadError, translate};

#[test]
fn a_table_function_with_plain_arguments_is_read() {
    let mut failures = Vec::new();
    for (source, target, sql, want) in [
        (
            "postgres",
            "postgres",
            "SELECT g FROM generate_series(1, 5) AS g",
            r#"SELECT "g" FROM GENERATE_SERIES(1, 5) AS "g""#,
        ),
        (
            "postgres",
            "postgres",
            "SELECT g FROM generate_series(1, 5)",
            r#"SELECT "g" FROM GENERATE_SERIES(1, 5)"#,
        ),
        (
            "postgres",
            "postgres",
            "SELECT a FROM t",
            r#"SELECT "a" FROM "t""#,
        ),
    ] {
        match translate(sql, source, target, &Options::default()) {
            Ok(t) if t.sql == want => {}
            other => failures.push(format!(
                "{source}->{target}: {sql}: want `{want}`, got {other:?}"
            )),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_table_function_is_expanded_for_a_target_without_one() {
    // MySQL has no `generate_series`: the call becomes a recursive query, and the arguments are carried over.
    for target in ["mysql", "sqlite"] {
        let t = translate(
            "SELECT g FROM generate_series(1, 5) AS g",
            "postgres",
            target,
            &Options::default(),
        )
        .unwrap_or_else(|e| panic!("{target}: {e:?}"));
        assert!(
            t.sql.contains("WITH RECURSIVE")
                && t.sql.contains("< 5")
                && t.sql.contains("SELECT 1 UNION ALL"),
            "{target}: {}",
            t.sql
        );
    }
}

#[test]
fn options_on_a_table_or_a_table_function_are_refused_by_name() {
    let mut failures = Vec::new();
    for (source, sql, want) in [
        // a table function: ordinality, a named argument, a schema-qualified name, a sample
        (
            "postgres",
            "SELECT * FROM generate_series(1, 3) WITH ORDINALITY AS g(n, o)",
            "table_option",
        ),
        (
            "postgres",
            "SELECT * FROM generate_series(start => 1, stop => 3)",
            "table_function_arg",
        ),
        (
            "postgres",
            "SELECT * FROM pg_catalog.generate_series(1, 3) AS g",
            "table_option",
        ),
        (
            "postgres",
            "SELECT * FROM generate_series(1, 3) TABLESAMPLE BERNOULLI (10)",
            "table_option",
        ),
        // a table: ordinality, a sample, partitions, an index directive that is not MySQL's
        (
            "postgres",
            "SELECT a FROM t WITH ORDINALITY",
            "table_option",
        ),
        (
            "postgres",
            "SELECT a FROM t TABLESAMPLE BERNOULLI (10)",
            "table_option",
        ),
        ("mysql", "SELECT a FROM t PARTITION (p0)", "table_option"),
        ("sqlite", "SELECT a FROM t INDEXED BY i", "table_option"),
    ] {
        match translate(sql, source, "postgres", &Options::default()) {
            Err(Error::Read(ReadError::NotInIr { construct, .. })) if construct == want => {}
            other => failures.push(format!("{source}: {sql}: want `{want}`, got {other:?}")),
        }
    }
    // Every case is tried, so a break names each refusal it breaks, not only the first.
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_mysql_index_hint_is_dropped_only_with_its_allowance() {
    // Read as a MySQL optimizer hint (not refused as a table option), then reported as a dropped hint.
    let e = translate(
        "SELECT a FROM t USE INDEX (i)",
        "mysql",
        "postgres",
        &Options::default(),
    )
    .expect_err("a dropped hint needs its allowance");
    assert!(
        format!("{e:?}").contains(r#"construct: "index_hint""#),
        "{e:?}"
    );
}
