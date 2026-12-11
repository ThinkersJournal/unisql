// SPDX-License-Identifier: MIT OR Apache-2.0
//! Defects the MySQL-source corpus (`unisql-differential/corpus/mysql`) found: each statement was
//! translated to text that meant something else, or that the target engine rejects.

use unisql::{Allowance, Error, Options, ReadError, translate};

fn all() -> Options {
    Allowance::ALL
        .iter()
        .fold(Options::default(), |o, a| o.with(*a))
}

fn not_in_ir(sql: &str, source: &str, want: &str) {
    match translate(sql, source, "postgres", &all()) {
        Err(Error::Read(ReadError::NotInIr { construct, .. })) => assert_eq!(construct, want),
        other => panic!("{sql}: {other:?}"),
    }
}

#[test]
fn update_low_priority_is_not_read_as_a_table_named_low_priority() {
    let t = translate(
        "UPDATE LOW_PRIORITY users SET score = 0 WHERE id = ?",
        "mysql",
        "postgres",
        &all(),
    )
    .unwrap();
    assert!(t.sql.starts_with("UPDATE \"users\" SET"), "{}", t.sql);
    not_in_ir(
        "UPDATE IGNORE users SET score = 0 WHERE id = ?",
        "mysql",
        "update_option",
    );
    // An ordinary UPDATE still reads.
    let t = translate(
        "UPDATE users SET score = 0 WHERE id = ?",
        "mysql",
        "postgres",
        &all(),
    );
    assert!(t.is_ok(), "{t:?}");
}

#[test]
fn scheduling_modifiers_on_data_changes_need_the_hint_allowance() {
    for sql in [
        "INSERT LOW_PRIORITY INTO kv (k, v) VALUES (?, 1)",
        "INSERT HIGH_PRIORITY INTO kv (k, v) VALUES (?, 1)",
        "UPDATE /* x */ low_priority kv SET v = 1",
        "UPDATE LOW_PRIORITY kv AS a SET v = 1",
        "DELETE LOW_PRIORITY QUICK FROM kv WHERE k = ?",
        "DELETE\nQUICK FROM kv WHERE k = ?",
    ] {
        let t = translate(sql, "mysql", "postgres", &all());
        assert!(t.is_ok(), "{sql}: {t:?}");
        let strict = translate(sql, "mysql", "postgres", &Options::default());
        assert!(strict.is_err(), "{sql}: {strict:?}");
    }
    // These change what the statement does.
    for sql in [
        "INSERT DELAYED INTO kv (k, v) VALUES (?, 1)",
        "UPDATE LOW_PRIORITY IGNORE kv SET v = 1",
        "DELETE QUICK IGNORE FROM kv WHERE k = ?",
    ] {
        let t = translate(sql, "mysql", "postgres", &all());
        assert!(t.is_err(), "{sql}: {t:?}");
    }
}

#[test]
fn default_in_values_is_not_a_column_named_default() {
    for (source, sql) in [
        ("mysql", "INSERT INTO kv (k, v) VALUES (?, DEFAULT)"),
        ("postgres", "INSERT INTO kv (k, v) VALUES ($1, DEFAULT)"),
    ] {
        let t = translate(sql, source, "postgres", &all()).unwrap();
        assert!(t.sql.ends_with(", DEFAULT)"), "{}", t.sql);
    }
    // Anywhere but a whole item of an inserted row it is still not read.
    not_in_ir("UPDATE kv SET v = DEFAULT", "mysql", "default_value");
    not_in_ir(
        "INSERT INTO kv (k, v) VALUES (?, COALESCE(DEFAULT, 1))",
        "mysql",
        "default_value",
    );
}

#[test]
fn sqlite_group_concat_distinct_takes_no_separator() {
    let ok = translate(
        "SELECT GROUP_CONCAT(DISTINCT status) FROM orders",
        "mysql",
        "sqlite",
        &all(),
    )
    .unwrap();
    assert_eq!(
        ok.sql,
        r#"SELECT GROUP_CONCAT(DISTINCT "status") FROM "orders""#
    );
    let refused = translate(
        "SELECT GROUP_CONCAT(DISTINCT status SEPARATOR ';') FROM orders",
        "mysql",
        "sqlite",
        &all(),
    );
    assert!(
        matches!(&refused, Err(Error::Untranslatable(u)) if u.construct == "fn:string_agg"),
        "{refused:?}"
    );
}
