// SPDX-License-Identifier: MIT OR Apache-2.0
//! SQLite -> MySQL and MariaDB differential suite. The statements are written in SQLite and run on
//! a real SQLite; the translation runs on a real server over an equivalent table.
//!
//! Needs the same servers as the other MySQL suites; fails loudly if one is unreachable.

use std::fmt::Write as _;

use unisql_differential::{Case, Dir, Engines, Expect, run_case_dir};

const LITE: &str = "CREATE TABLE users (id integer PRIMARY KEY, joined text NOT NULL);
INSERT INTO users VALUES (1,'2024-02-29');";

const MYSQL: &str = "CREATE TABLE users (id integer PRIMARY KEY, joined varchar(32) NOT NULL);
INSERT INTO users VALUES (1,'2024-02-29');";

fn c(name: &'static str, sql: &'static str) -> Case {
    Case {
        name,
        sql,
        params: vec![],
        allow: vec![],
        ordered: false,
        after: None,
        hold: None,
        schema: None,
        expect: Expect::Same,
    }
}

fn refused(name: &'static str, sql: &'static str, leaf: &'static str) -> Case {
    let mut x = c(name, sql);
    x.expect = Expect::Refused(leaf);
    x
}

fn cases() -> Vec<Case> {
    vec![
        c(
            "date_literal",
            "SELECT id, date('2024-02-29'), date('2024-02-29 23:59:59'), date('2024-02-29T00:00'), date('1000-01-01') FROM users",
        ),
        c(
            "date_now",
            "SELECT id, date('now'), date('NOW', '-7 days') FROM users",
        ),
        c(
            "date_day_modifier",
            "SELECT id, date('2024-02-28', '+1 day'), date('2024-03-01', '-1 days'), date('2023-12-31 23:59:59', '+60 days') FROM users",
        ),
        c(
            "date_month_modifier",
            "SELECT id, date('2024-01-31', '+1 month'), date('2023-01-31', '+1 months'), date('2024-03-31', '-1 month'), date('2024-02-29', '+1 year'), date('2024-02-29', '-4 years'), date('2023-11-30', '+3 months'), date('2024-05-15', '-17 months') FROM users",
        ),
        c(
            "date_start_of_modifier",
            "SELECT id, date('2024-02-29', 'start of month'), date('2024-02-29', 'start of year'), date('2024-12-31', 'start of year'), date('2024-02-29 23:59:59', 'start of day') FROM users",
        ),
        // 2024-01-28 is a Sunday.
        c(
            "date_weekday_modifier",
            "SELECT id, date('2024-01-28', 'weekday 0'), date('2024-01-29', 'weekday 0'), date('2024-01-31', 'weekday 3'), date('2024-02-01', 'weekday 3'), date('2024-02-02', 'weekday 1'), date('2024-02-03', 'weekday 6'), date('2024-12-31', 'weekday 5') FROM users",
        ),
        c(
            "date_chained_modifiers",
            "SELECT id, date('2024-02-15', 'start of month', '+1 month', '-1 day'), date('2024-01-31', '+1 month', '+1 month'), date('2024-01-31', '+1 day', '+1 month'), date('2024-02-15', 'start of month', 'weekday 2', '+7 days') FROM users",
        ),
        refused(
            "refuse_date_column",
            "SELECT date(joined) FROM users",
            "fn:date.operand",
        ),
        refused(
            "refuse_date_zone",
            "SELECT date('2024-01-01 01:00:00+05:00') FROM users",
            "fn:date.operand",
        ),
        refused(
            "refuse_date_not_a_date",
            "SELECT date('2023-02-29') FROM users",
            "fn:date.operand",
        ),
        refused(
            "refuse_date_time_modifier",
            "SELECT date('2024-01-01', '+1 hour') FROM users",
            "fn:date.modifier",
        ),
        refused(
            "refuse_date_four_modifiers",
            "SELECT date('2024-01-01', '+1 day', '+1 day', '+1 day', '+1 day') FROM users",
            "fn:date.modifier",
        ),
    ]
}

fn run(dir: Dir, maria: bool) {
    let mut e = Engines::open_mysql_with("", LITE, MYSQL, maria, false)
        .unwrap_or_else(|m| panic!("ENGINE UNAVAILABLE (test must not be skipped): {m}"));
    // A session far from UTC, so a translation that follows the session time zone differs.
    e.run_mysql("SET time_zone = '+13:00'", &[], None)
        .expect("set time zone");
    let (litev, myv) = (e.sqlite_version(), e.mysql_version());
    let outcomes: Vec<_> = cases()
        .iter()
        .map(|c| run_case_dir(&mut e, c, dir))
        .collect();

    let mut log = String::new();
    writeln!(
        log,
        "sqlite {litev} -> {} {myv}; cases={}",
        dir.target(),
        outcomes.len()
    )
    .unwrap();
    for o in &outcomes {
        writeln!(
            log,
            "{} {:<28} {}",
            if o.passed { "PASS" } else { "FAIL" },
            o.name,
            o.detail.lines().next().unwrap_or("")
        )
        .unwrap();
        if let Some(t) = &o.translated {
            writeln!(log, "       -> {t}").unwrap();
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let _ = std::fs::write(
        root.join(format!(
            "../../docs/DIFFERENTIAL-sqlite-{}.txt",
            dir.target()
        )),
        &log,
    );
    let version = myv.split('-').next().unwrap_or("").to_string();
    let _ = std::fs::write(
        root.join(format!(
            "../unisql-dialect-mysql/matrix-{}-from-sqlite.tsv",
            dir.target()
        )),
        unisql_differential::matrix_tsv(&outcomes, dir.target(), &version, "sqlite", &[]),
    );
    println!("{log}");
    let failed: Vec<_> = outcomes.iter().filter(|o| !o.passed).collect();
    if !failed.is_empty() {
        for o in &failed {
            println!("---- FAILED {}\n{}", o.name, o.detail);
        }
        panic!(
            "{} of {} differential cases failed",
            failed.len(),
            outcomes.len()
        );
    }
}

#[test]
fn sqlite_to_mysql_differential() {
    run(Dir::SqliteToMysql, false);
}

#[test]
fn sqlite_to_mariadb_differential() {
    run(Dir::SqliteToMariadb, true);
}
