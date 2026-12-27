// SPDX-License-Identifier: MIT OR Apache-2.0
//! A PostgreSQL `jsonb` column translated to MySQL or SQLite is text checked as JSON, so it keeps a
//! document as it was written; PostgreSQL normalizes it on store and refuses `\u0000`. This file runs
//! both on the real engines, so the sentence in the allowance that names the difference is measured.

use unisql::{Allowance, Options, translate};
use unisql_differential::{Cell, Engines};

const DDL: &str = "CREATE TABLE jb (j jsonb)";
const WRITTEN: &str = r#"{"b":1,"a":2,"a":3, "c" : 1.50}"#;

fn opts() -> Options {
    let mut o = Options::default();
    o.allow.insert(Allowance::JsonInputLimitsDiffer);
    o
}

fn text(rows: &[Vec<Cell>]) -> Vec<String> {
    rows.iter()
        .map(|r| match &r[0] {
            Cell::Text(t) => t.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

fn read_back(e: &mut Engines, target: &str, insert: &str, select: &str) -> Vec<String> {
    let (_, post) = match target {
        "postgres" => e.run_pg(insert, &[], Some(select)),
        "sqlite" => e.run_sqlite(insert, &[], Some(select)),
        _ => e.run_mysql(insert, &[], Some(select)),
    }
    .unwrap_or_else(|m| panic!("{target}: {insert}: {m}"));
    text(&post)
}

fn check(target: &str, mut e: Engines) {
    let insert = format!("INSERT INTO jb VALUES ('{WRITTEN}')");
    let from_pg = read_back(&mut e, "postgres", &insert, "SELECT j::text FROM jb");
    let kept = read_back(&mut e, target, &insert, "SELECT j FROM jb");
    assert_eq!(
        kept,
        vec![WRITTEN.to_string()],
        "{target} keeps the text as written"
    );
    assert_eq!(
        from_pg,
        vec![r#"{"a": 3, "b": 1, "c": 1.50}"#.to_string()],
        "PostgreSQL normalizes: sorted keys, the last duplicate, spacing"
    );
    let nul = "INSERT INTO jb VALUES ('\"\\u0000\"')";
    assert!(
        e.run_pg(nul, &[], None).is_err(),
        "PostgreSQL jsonb refuses \\u0000"
    );
    let run = match target {
        "sqlite" => e.run_sqlite(nul, &[], None),
        _ => e.run_mysql(nul, &[], None),
    };
    assert!(run.is_ok(), "{target} accepts \\u0000: {run:?}");
}

fn open(target: &str) -> Engines {
    let out = translate(DDL, "postgres", target, &opts())
        .unwrap_or_else(|m| panic!("jsonb to {target}: {m}"))
        .sql;
    if target == "sqlite" {
        Engines::open_with(DDL, &out, true)
    } else {
        Engines::open_mysql(DDL, &out, false)
    }
    .unwrap_or_else(|m| panic!("{target}: {m}"))
}

#[test]
fn jsonb_is_stored_as_written_to_mysql() {
    check("mysql", open("mysql"));
}

#[test]
fn jsonb_is_stored_as_written_to_sqlite() {
    check("sqlite", open("sqlite"));
}
