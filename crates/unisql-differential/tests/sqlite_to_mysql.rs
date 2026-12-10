// SPDX-License-Identifier: MIT OR Apache-2.0
//! SQLite -> MySQL and MariaDB differential suite. The statements are written in SQLite and run on
//! a real SQLite; the translation runs on a real server over an equivalent table.
//!
//! Needs the same servers as the other MySQL suites; fails loudly if one is unreachable.

use std::fmt::Write as _;

use unisql::Allowance;
use unisql_differential::{Case, Dir, Engines, Expect, run_case_dir};

const LITE: &str = "CREATE TABLE users (id integer PRIMARY KEY, joined text NOT NULL);
INSERT INTO users VALUES (1,'2024-02-29');
CREATE TABLE events (id integer PRIMARY KEY, d date, ts timestamp, txt text);
INSERT INTO events VALUES (1,'2024-01-31','2024-01-31 23:59:59','2024-02-29 00:00:00'),
(2,'1000-01-01','2024-02-29 13:14:15','2023-12-31'),(3,NULL,NULL,NULL);";

const MYSQL: &str = "CREATE TABLE users (id integer PRIMARY KEY, joined varchar(32) NOT NULL);
INSERT INTO users VALUES (1,'2024-02-29');
CREATE TABLE events (id integer PRIMARY KEY, d date, ts datetime, txt varchar(32));
INSERT INTO events VALUES (1,'2024-01-31','2024-01-31 23:59:59','2024-02-29 00:00:00'),
(2,'1000-01-01','2024-02-29 13:14:15','2023-12-31'),(3,NULL,NULL,NULL);";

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

fn column(name: &'static str, sql: &'static str) -> Case {
    let mut x = c(name, sql);
    x.allow = vec![Allowance::DateOperandIsCanonical];
    x
}

fn text(name: &'static str, sql: &'static str) -> Case {
    let mut x = c(name, sql);
    x.schema = Some(unisql::Schema::new().with_column("events", "txt", unisql::Column::text()));
    x
}

fn cases() -> Vec<Case> {
    vec![
        column(
            "date_column",
            "SELECT id, date(d), date(ts), date(txt), date(d, '+1 month'), date(ts, 'start of month', '-1 day'), date(txt, 'weekday 0') FROM events",
        ),
        column(
            "datetime_column",
            "SELECT id, datetime(d), datetime(ts), datetime(txt), datetime(ts, '+1 second'), datetime(txt, '+1 year') FROM events",
        ),
        column(
            "time_column",
            "SELECT id, time(d), time(ts), time(txt), time(ts, '+90 minutes') FROM events",
        ),
        column(
            "unixepoch_column",
            "SELECT id, unixepoch(d), unixepoch(ts), unixepoch(txt), unixepoch(ts, '+1 day') FROM events",
        ),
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
        c(
            "datetime_literal",
            "SELECT id, datetime('2024-02-29'), datetime('2024-02-29 23:59:59'), datetime('2024-02-29T07:05'), datetime('1000-01-01') FROM users",
        ),
        // 'start of day' is the only form of 'now' that does not change while the case runs.
        c(
            "datetime_now",
            "SELECT id, datetime('now', 'start of day'), datetime('NOW', 'start of day', '-7 days') FROM users",
        ),
        c(
            "datetime_time_modifier",
            "SELECT id, datetime('2024-02-28 23:00:00', '+1 hour'), datetime('2024-01-01', '-1 second'), datetime('2024-01-01 12:00', '+90 minutes'), datetime('2024-01-01', '+36 hours'), datetime('2024-01-01', '+01:30'), datetime('2024-01-01', '-00:00:45') FROM users",
        ),
        c(
            "datetime_date_modifiers",
            "SELECT id, datetime('2024-01-31 13:14:15', '+1 month'), datetime('2024-02-29 13:14:15', '+1 year'), datetime('2024-02-29 13:14:15', '-1 day'), datetime('2024-01-29 13:14:15', 'weekday 0') FROM users",
        ),
        c(
            "datetime_start_of_modifier",
            "SELECT id, datetime('2024-02-29 13:14:15', 'start of day'), datetime('2024-02-29 13:14:15', 'start of month'), datetime('2024-02-29 13:14:15', 'start of year') FROM users",
        ),
        c(
            "datetime_chained_modifiers",
            "SELECT id, datetime('2024-01-31 23:30:00', '+1 hour', '+1 month', 'start of month'), datetime('2024-02-15 10:00:00', 'start of month', '-1 second', '+1 month') FROM users",
        ),
        c(
            "likely_hints",
            "SELECT id, likely(id), unlikely(id + 1) * 2 FROM users WHERE likely(id > 0)",
        ),
        c(
            "iif_if",
            "SELECT id, iif(d IS NULL, 'none', 'some'), if(id > 1, id, 0), iif(NULL, 1, 2), iif(txt, 1, 0) FROM events",
        ),
        c(
            "total_rows",
            "SELECT total(id), total(DISTINCT id) FROM events",
        ),
        c(
            "total_no_rows",
            "SELECT total(id) FROM events WHERE id > 100",
        ),
        c(
            "unicode_literal",
            "SELECT id, unicode('A'), unicode('') FROM users",
        ),
        c("hex_literal", "SELECT id, hex('Az'), hex('') FROM users"),
        text(
            "unicode_text",
            "SELECT id, unicode(txt), unicode(''), unicode(' '), unicode('é'), unicode('😀x') FROM events",
        ),
        text(
            "hex_text",
            "SELECT id, hex(txt), hex(''), hex(' a '), hex('é😀') FROM events",
        ),
        c(
            "char_literals",
            "SELECT id, char(65), char(72, 105, 233, 128512), char(32) FROM users",
        ),
        text(
            "concat_text",
            "SELECT id, concat(txt, '-', txt), concat(txt), concat('', 'é😀 ') FROM events",
        ),
        refused(
            "refuse_concat_number",
            "SELECT concat(id, 'x') FROM users",
            "fn:concat",
        ),
        refused(
            "refuse_unicode_number",
            "SELECT unicode(65) FROM users",
            "fn:unicode.operand",
        ),
        refused(
            "refuse_hex_number",
            "SELECT hex(255) FROM users",
            "fn:hex.operand",
        ),
        refused(
            "refuse_char_column",
            "SELECT char(id) FROM users",
            "fn:char.args",
        ),
        refused(
            "refuse_char_zero",
            "SELECT char(0) FROM users",
            "fn:char.args",
        ),
        refused(
            "refuse_datetime_operand",
            "SELECT datetime('yesterday') FROM users",
            "fn:datetime.operand",
        ),
        refused(
            "refuse_datetime_modifier",
            "SELECT datetime('2024-01-01', 'subsec') FROM users",
            "fn:datetime.modifier",
        ),
        c(
            "time_literal",
            "SELECT id, time('2024-02-29'), time('2024-02-29 23:59:59'), time('2024-02-29T07:05'), time('now', 'start of day') FROM users",
        ),
        c(
            "time_modifiers",
            "SELECT id, time('2024-02-28 23:00:00', '+1 hour'), time('2024-01-01', '-1 second'), time('2024-01-01 12:00', '+90 minutes'), time('2024-01-01', '-00:00:45'), time('2024-01-31 13:14:15', '+1 month'), time('2024-02-29 13:14:15', 'start of day') FROM users",
        ),
        c(
            "time_chained_modifiers",
            "SELECT id, time('2024-01-31 23:30:00', '+1 hour', '+1 month', '+5 minutes') FROM users",
        ),
        refused(
            "refuse_time_operand",
            "SELECT time('yesterday') FROM users",
            "fn:time.operand",
        ),
        refused(
            "refuse_time_modifier",
            "SELECT time('2024-01-01', 'subsec') FROM users",
            "fn:time.modifier",
        ),
        c(
            "unixepoch_literal",
            "SELECT id, unixepoch('1970-01-01'), unixepoch('2024-02-29 23:59:59'), unixepoch('1969-12-31 23:59:59'), unixepoch('1000-01-01'), unixepoch('9999-12-31 23:59:59'), unixepoch('now', 'start of day') FROM users",
        ),
        c(
            "unixepoch_modifiers",
            "SELECT id, unixepoch('2024-01-31 10:11:12', '+1 month', '-30 seconds'), unixepoch('2024-01-01', '+01:30'), unixepoch('2024-02-15', 'start of year', 'weekday 0', '+36 hours') FROM users",
        ),
        refused(
            "refuse_unixepoch_operand",
            "SELECT unixepoch('yesterday') FROM users",
            "fn:unixepoch.operand",
        ),
        refused(
            "refuse_unixepoch_modifier",
            "SELECT unixepoch('2024-01-01', 'subsec') FROM users",
            "fn:unixepoch.modifier",
        ),
        column(
            "julianday_column",
            "SELECT id, julianday(d), julianday(ts), julianday(txt), julianday(ts, '+1 second'), julianday(txt) - julianday(d) FROM events",
        ),
        c(
            "julianday_literal",
            "SELECT id, julianday('2000-01-01 12:00:00'), julianday('2024-02-29 23:59:59'), julianday('1969-12-31 00:00:01'), julianday('1000-01-01'), julianday('9999-12-31 23:59:59'), julianday('now', 'start of day') FROM users",
        ),
        c(
            "julianday_modifiers",
            "SELECT id, julianday('2024-01-31 10:11:12', '+1 month', '-30 seconds'), julianday('2024-02-15', 'start of year', 'weekday 0', '+36 hours'), julianday('2024-03-01') - julianday('2024-02-01') FROM users",
        ),
        refused(
            "refuse_julianday_operand",
            "SELECT julianday('yesterday') FROM users",
            "fn:julianday.operand",
        ),
        refused(
            "refuse_julianday_modifier",
            "SELECT julianday('2024-01-01', 'subsec') FROM users",
            "fn:julianday.modifier",
        ),
        column(
            "strftime_column",
            "SELECT id, strftime('%Y/%m/%d', d), strftime('%H:%M:%S', ts), strftime('%j', txt), strftime('%s', ts), strftime('%w', d), strftime('%Y-%m', ts, '+1 month') FROM events",
        ),
        c(
            "strftime_literal",
            "SELECT id, strftime('%Y-%m-%dT%H:%M:%S', '2024-02-29 23:59:59'), strftime('%d.%m.%Y, %H_%M', '2024-01-05 07:08'), strftime('%j', '2024-12-31'), strftime('%s', '1969-12-31 23:59:59'), strftime('%w', '2024-01-28'), strftime('%w', '2024-02-03'), strftime('%Y %j', 'now', 'start of year') FROM users",
        ),
        c(
            "strftime_modifiers",
            "SELECT id, strftime('%Y-%m-%d %H:%M', '2024-01-31 23:30:00', '+1 hour', '+1 month', 'start of month'), strftime('%s', '2024-02-15', 'weekday 0', '+36 hours') FROM users",
        ),
        refused(
            "refuse_strftime_format",
            "SELECT strftime('%f', '2024-01-01') FROM users",
            "fn:strftime.format",
        ),
        refused(
            "refuse_strftime_operand",
            "SELECT strftime('%Y', 'yesterday') FROM users",
            "fn:strftime.operand",
        ),
        refused(
            "refuse_strftime_modifier",
            "SELECT strftime('%Y', '2024-01-01', 'subsec') FROM users",
            "fn:strftime.modifier",
        ),
        refused(
            "refuse_date_operand",
            "SELECT date('yesterday') FROM users",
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
