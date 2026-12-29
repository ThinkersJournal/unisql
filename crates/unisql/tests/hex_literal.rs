// SPDX-License-Identifier: MIT OR Apache-2.0
//! A byte literal compared with a value that is not bytes reads differently across engines:
//! MySQL takes `X'05'` as the number 5 next to a number, SQLite never equates a blob with a number
//! or with text. Such a comparison is refused instead of returning different rows.

use unisql::{Allowance, Column, ColumnClass, Options, Schema, translate};

fn options() -> Options {
    let mut o = Options::default().with_schema(
        Schema::new()
            .with_column("t", "n", Column::new(ColumnClass::Numeric))
            .with_column("t", "s", Column::new(ColumnClass::Text))
            .with_column(
                "t",
                "b",
                Column::new(ColumnClass::Other).with_declared_type("blob"),
            ),
    );
    o.allow.insert(Allowance::TextCollation);
    o
}

#[test]
fn a_byte_literal_against_a_non_byte_value_is_refused() {
    let mut passed = Vec::new();
    for (source, target) in [("mysql", "sqlite"), ("sqlite", "mysql")] {
        for predicate in [
            "n = X'05'",
            "X'05' <> n",
            "n IN (X'05')",
            "n BETWEEN X'01' AND X'09'",
            "s = X'41'",
            "unknown_column = X'41'",
        ] {
            let sql = format!("SELECT n FROM t WHERE {predicate}");
            if let Ok(t) = translate(&sql, source, target, &options()) {
                passed.push(format!("{source}->{target}: {predicate}: {}", t.sql));
            }
        }
    }
    assert!(passed.is_empty(), "{}", passed.join("\n"));
}

/// The control: comparisons that are bytes on both sides still translate.
#[test]
fn bytes_against_bytes_still_translate() {
    for predicate in ["b = X'05'", "X'41' = X'41'", "b IN (X'05', X'06')"] {
        let sql = format!("SELECT n FROM t WHERE {predicate}");
        translate(&sql, "mysql", "sqlite", &options()).expect(predicate);
    }
    // `unhex()` is mapped from SQLite, and returns bytes.
    translate(
        "SELECT n FROM t WHERE unhex('05') = X'05'",
        "sqlite",
        "postgres",
        &options(),
    )
    .expect("unhex");
}

/// Writes: a byte literal is stored only in a column the schema declares as bytes.
#[test]
fn a_byte_literal_is_stored_only_in_a_byte_column() {
    for (sql, ok) in [
        ("INSERT INTO t (b) VALUES (X'05')", true),
        ("UPDATE t SET b = X'05' WHERE n = 1", true),
        ("INSERT INTO t (n) VALUES (X'05')", false),
        ("INSERT INTO t (b, s) VALUES (X'05', X'41')", false),
        ("UPDATE t SET s = X'41' WHERE n = 1", false),
        ("SELECT concat(s, X'41') FROM t", false),
        ("SELECT X'41' FROM t", true),
        ("SELECT n FROM t WHERE n IN (SELECT X'05')", false),
    ] {
        for target in ["sqlite", "postgres"] {
            let got = translate(sql, "mysql", target, &options());
            assert_eq!(got.is_ok(), ok, "{target}: {sql}: {got:?}");
        }
    }
}

/// Within one family the engines agree, so nothing is refused.
#[test]
fn the_same_family_keeps_every_byte_literal() {
    translate(
        "SELECT n FROM t WHERE n = X'05'",
        "mysql",
        "mariadb",
        &options(),
    )
    .expect("mariadb");
}
