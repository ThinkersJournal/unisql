// SPDX-License-Identifier: MIT OR Apache-2.0
//! The hints a MySQL or MariaDB statement keeps when it is translated to the same dialect are accepted
//! by a real MySQL or MariaDB, and the statement means the same thing as the one that went in.
//!
//! For each statement: the translation (same dialect in and out) still contains its hint keywords; the
//! engine accepts the translation at `PREPARE`; and the source and the translation, run in a rolled-back
//! transaction, give the same rows. The control is an index hint that names an index the table does not
//! have: the engine refuses it, so it refuses the translation too only if the hint was kept. A
//! translation that dropped the hint would be accepted.

use unisql::{Options, translate};
use unisql_differential::{Engines, rows_equal};

const FIXTURE: &str = r#"
CREATE TABLE users (id integer PRIMARY KEY, name varchar(64) NOT NULL, KEY idx_name (name));
CREATE TABLE orders (id integer PRIMARY KEY, user_id integer NOT NULL, amount integer NOT NULL, KEY idx_user (user_id));
INSERT INTO users VALUES (1,'alice'),(2,'bob'),(3,'carol');
INSERT INTO orders VALUES (1,1,100),(2,1,250),(3,2,75),(4,3,500);
"#;

/// (name, statement, keywords the translation must still contain, a query read after it, for a change)
const CASES: &[(&str, &str, &[&str], Option<&str>)] = &[
    (
        "use_index",
        "SELECT id FROM users USE INDEX (PRIMARY) WHERE id > 1 ORDER BY id",
        &["USE INDEX"],
        None,
    ),
    (
        "force_index",
        "SELECT id FROM users FORCE INDEX (PRIMARY) WHERE id > 1 ORDER BY id",
        &["FORCE INDEX"],
        None,
    ),
    (
        "ignore_index",
        "SELECT id FROM users IGNORE INDEX (idx_name) WHERE name = 'bob' ORDER BY id",
        &["IGNORE INDEX"],
        None,
    ),
    (
        "two_index_hints",
        "SELECT id FROM users USE INDEX (PRIMARY) IGNORE INDEX (idx_name) ORDER BY id",
        &["USE INDEX", "IGNORE INDEX"],
        None,
    ),
    (
        "straight_join_operator",
        "SELECT u.id, o.id FROM users u STRAIGHT_JOIN orders o ON o.user_id = u.id ORDER BY u.id, o.id",
        &["STRAIGHT_JOIN"],
        None,
    ),
    (
        "select_straight_join",
        "SELECT STRAIGHT_JOIN u.id, o.id FROM users u JOIN orders o ON o.user_id = u.id ORDER BY u.id, o.id",
        &["SELECT STRAIGHT_JOIN"],
        None,
    ),
    (
        "select_modifiers",
        "SELECT HIGH_PRIORITY SQL_SMALL_RESULT SQL_BUFFER_RESULT SQL_NO_CACHE id FROM users ORDER BY id",
        &[
            "HIGH_PRIORITY",
            "SQL_SMALL_RESULT",
            "SQL_BUFFER_RESULT",
            "SQL_NO_CACHE",
        ],
        None,
    ),
    (
        "select_big_result",
        "SELECT SQL_BIG_RESULT user_id, SUM(amount) FROM orders GROUP BY user_id ORDER BY user_id",
        &["SQL_BIG_RESULT"],
        None,
    ),
    (
        "update_low_priority",
        "UPDATE LOW_PRIORITY orders SET amount = amount + 1 WHERE id > 1",
        &["UPDATE LOW_PRIORITY"],
        Some("SELECT id, amount FROM orders ORDER BY id"),
    ),
    (
        "insert_high_priority",
        "INSERT HIGH_PRIORITY INTO orders (id, user_id, amount) VALUES (9, 1, 5)",
        &["INSERT HIGH_PRIORITY"],
        Some("SELECT id, amount FROM orders ORDER BY id"),
    ),
    // `LIKE BINARY` stays a byte match: under the fixture's case-insensitive collation, a
    // translation that lost it would return `bob`.
    (
        "like_binary",
        "SELECT id FROM users WHERE name LIKE BINARY 'B%' ORDER BY id",
        &["AS BINARY"],
        None,
    ),
    (
        "like_binary_wildcard_and",
        "SELECT id FROM users WHERE (name LIKE BINARY 'b_b') AND id > 0 ORDER BY id",
        &["AS BINARY"],
        None,
    ),
    (
        "like_binary_computed",
        "SELECT id FROM users WHERE name NOT LIKE BINARY CONCAT('A', '%') ORDER BY id",
        &["AS BINARY"],
        None,
    ),
    (
        "delete_quick",
        "DELETE QUICK FROM orders WHERE id > 1",
        &["DELETE QUICK"],
        Some("SELECT id FROM orders ORDER BY id"),
    ),
];

fn run(dialect: &str, maria: bool) {
    let mut e = Engines::open_mysql("", FIXTURE, maria)
        .unwrap_or_else(|m| panic!("cannot open {dialect}: {m}"));
    let mut failed = Vec::new();
    for (name, sql, keywords, after) in CASES {
        let out = match translate(sql, dialect, dialect, &Options::default()) {
            Ok(t) => t.sql,
            Err(err) => {
                failed.push(format!("{name}: {dialect} to {dialect} refused: {err:?}"));
                continue;
            }
        };
        let upper = out.to_uppercase();
        if let Some(k) = keywords.iter().find(|k| !upper.contains(**k)) {
            failed.push(format!("{name}: the translation lost `{k}`: {out}"));
            continue;
        }
        if let Err(m) = e.prepares(dialect, &out) {
            failed.push(format!("{name}: the engine refuses `{out}`: {m}"));
            continue;
        }
        let want = e.run_mysql(sql, &[], *after);
        let got = e.run_mysql(&out, &[], *after);
        match (want, got) {
            (Ok((wr, wp)), Ok((gr, gp))) => {
                let ordered = true;
                if !rows_equal(&wr, &gr, ordered) || !rows_equal(&wp, &gp, ordered) {
                    failed.push(format!(
                        "{name}: rows differ for `{out}`\n  source: {wr:?} {wp:?}\n  output: {gr:?} {gp:?}"
                    ));
                }
            }
            (w, g) => failed.push(format!(
                "{name}: the engine did not run both: source {:?}, output {:?}",
                w.err(),
                g.err()
            )),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

fn control(dialect: &str, maria: bool) {
    let mut e = Engines::open_mysql("", FIXTURE, maria)
        .unwrap_or_else(|m| panic!("cannot open {dialect}: {m}"));
    let sql = "SELECT id FROM users USE INDEX (no_such_index) ORDER BY id";
    let source = e
        .prepares(dialect, sql)
        .expect_err("the engine must refuse a hint that names a missing index");
    let out = translate(sql, dialect, dialect, &Options::default())
        .unwrap_or_else(|err| panic!("{dialect} to {dialect} refused: {err:?}"))
        .sql;
    let kept = e.prepares(dialect, &out).expect_err(&format!(
        "the translation `{out}` was accepted: the hint was not kept"
    ));
    assert_eq!(
        source, kept,
        "the engine refused the source and the translation for different reasons"
    );
}

#[test]
fn mysql_to_mysql_kept_hints_are_accepted_and_mean_the_same() {
    run("mysql", false);
}

#[test]
fn mariadb_to_mariadb_kept_hints_are_accepted_and_mean_the_same() {
    run("mariadb", true);
}

#[test]
fn mysql_refuses_a_kept_hint_that_names_a_missing_index() {
    control("mysql", false);
}

#[test]
fn mariadb_refuses_a_kept_hint_that_names_a_missing_index() {
    control("mariadb", true);
}
