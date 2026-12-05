// SPDX-License-Identifier: MIT OR Apache-2.0
//! Generates `docs/{SQLITE,POSTGRESQL,MYSQL}-STATEMENTS.md` from the `.tsv` files
//! beside this one (statement, form, example): each example is translated by UniSQL with default
//! options, and SQLite examples are also checked against the bundled SQLite. `UNISQL_BLESS=1`
//! rewrites the documents; otherwise a test fails if its document is stale.

use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::Path;

const FIXTURE: &str = "
CREATE TABLE t(a INTEGER PRIMARY KEY, b TEXT);
CREATE TABLE u(a INTEGER PRIMARY KEY, b TEXT);
CREATE TABLE k(a INTEGER CONSTRAINT ck CHECK (a>0));
CREATE TABLE n(b TEXT NOT NULL);
CREATE INDEX i ON t(b);
CREATE VIEW v AS SELECT a FROM t;
CREATE TRIGGER g AFTER INSERT ON t BEGIN SELECT 1; END;
ATTACH DATABASE ':memory:' AS aux;
";

fn sqlite_accepts(sql: &str) -> bool {
    let db = Connection::open_in_memory().expect("sqlite opens");
    db.execute_batch(FIXTURE).expect("fixture");
    // A savepoint (and so a transaction) must exist for RELEASE, ROLLBACK, COMMIT and END.
    let head = sql.split(' ').next().unwrap_or("");
    if matches!(head, "RELEASE" | "ROLLBACK" | "COMMIT" | "END") {
        db.execute_batch("SAVEPOINT sp").expect("savepoint");
    }
    // ATTACH and VACUUM INTO would create files: preparing is enough for them.
    if head == "ATTACH" || sql.contains(" INTO 'copy.db'") {
        return db.prepare(sql).is_ok();
    }
    match db.prepare(sql) {
        Ok(mut s) => s.query([]).and_then(|mut r| r.next().map(|_| ())).is_ok(),
        Err(_) => false,
    }
}

fn outcome(sql: &str, source: &str, target: &str) -> &'static str {
    match unisql::translate(sql, source, target, &unisql::Options::default()) {
        Ok(_) => "yes",
        Err(unisql::Error::Read(_)) => "not read",
        Err(_) => "refused",
    }
}

struct Doc {
    source: &'static str,
    data: &'static str,
    file: &'static str,
    /// Title and provenance; the generated notes, totals and tables follow.
    intro: String,
    targets: [&'static str; 3],
    /// Checks an example against the source engine, where one is bundled.
    accepts: Option<fn(&str) -> bool>,
}

const READING: &str = "**Read the columns narrowly.** `yes` means UniSQL returned a translation for that one example with default options (no allowances,
no schema). It does **not** mean the result was run against the target and compared; the matrix files record that. `refused` means it was
not translated (some would translate with an allowance or a schema); `not read` means UniSQL could not read the statement.";

fn check(d: Doc) {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let data = std::fs::read_to_string(here.join("tests").join(d.data))
        .expect("data file")
        .replace("\r\n", "\n");
    let mut rows = String::new();
    // statement -> (forms, forms translated per target)
    let mut sum: BTreeMap<&str, (usize, [usize; 3])> = BTreeMap::new();
    for line in data.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let [statement, form, sql] = f[..] else {
            panic!("bad line: {line}");
        };
        let got = d.targets.map(|t| outcome(sql, d.source, t));
        let entry = sum.entry(statement).or_default();
        entry.0 += 1;
        for (n, g) in entry.1.iter_mut().zip(got) {
            *n += usize::from(g == "yes");
        }
        let valid = match d.accepts {
            Some(accepts) if accepts(sql) => " yes |",
            Some(_) => " no |",
            None => "",
        };
        rows += &format!(
            "| {statement} | {form} | `{}` |{valid} {} | {} | {} |\n",
            sql.replace('|', "\\|"),
            got[0],
            got[1],
            got[2]
        );
    }
    let forms: usize = sum.values().map(|v| v.0).sum();
    let total = |i: usize| sum.values().map(|v| v.1[i]).sum::<usize>();
    let some = |i: usize| sum.values().filter(|v| v.1[i] > 0).count();
    let mut doc = format!(
        "{}

{READING}

## Totals

Statements listed: {}. Example forms: {forms}.

| target | statements with at least one form translated | forms translated |
|---|---|---|
",
        d.intro,
        sum.len()
    );
    for (i, t) in d.targets.iter().enumerate() {
        doc += &format!(
            "| {t} | {} of {} | {} of {forms} |\n",
            some(i),
            sum.len(),
            total(i)
        );
    }
    let [a, b, c] = d.targets;
    doc += &format!(
        "\n## By statement (forms translated / forms listed)\n\n| statement | {a} | {b} | {c} |\n|---|---|---|---|\n"
    );
    for (s, (n, y)) in &sum {
        doc += &format!("| {s} | {}/{n} | {}/{n} | {}/{n} |\n", y[0], y[1], y[2]);
    }
    let column = if d.accepts.is_some() { " SQLite |" } else { "" };
    let rule = if d.accepts.is_some() { "---|" } else { "" };
    doc += &format!(
        "\n## Every form\n\n| statement | form | example |{column} {a} | {b} | {c} |\n|---|---|---|{rule}---|---|---|\n"
    );
    doc += &rows;

    let path = here.join("../../docs").join(d.file);
    if std::env::var_os("UNISQL_BLESS").is_some() {
        std::fs::write(&path, &doc).expect("write document");
    }
    let have = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        have == doc,
        "docs/{} is stale: run this test with UNISQL_BLESS=1",
        d.file
    );
}

#[test]
fn sqlite_statement_document_is_current() {
    check(Doc {
        source: "sqlite",
        data: "sqlite_statements.tsv",
        file: "SQLITE-STATEMENTS.md",
        intro: format!(
            "# SQLite statements and what UniSQL translates

Generated by `crates/unisql-differential/tests/sqlite_statements.rs`; do not edit by hand.

The statement list and forms were read from <https://www.sqlite.org/lang.html> and the pages it links to on 2026-12-05. SQLite's documentation
is in the public domain. The example statements are ours. The list covers statements and their main clauses; it does **not** cover
expressions, operators, functions, types or each PRAGMA, and a form is one example, not every spelling. The `SQLite` column says whether the
bundled SQLite {} accepted the example here (`no` can be a build option or a module that is not present).",
            rusqlite::version()
        ),
        targets: ["postgres", "mysql", "mariadb"],
        accepts: Some(sqlite_accepts),
    });
}

#[test]
fn postgresql_statement_document_is_current() {
    check(Doc {
        source: "postgres",
        data: "postgres_statements.tsv",
        file: "POSTGRESQL-STATEMENTS.md",
        intro: "# PostgreSQL statements and what UniSQL translates

Generated by `crates/unisql-differential/tests/sqlite_statements.rs`; do not edit by hand.

The statement names are the 185 entries of <https://www.postgresql.org/docs/current/sql-commands.html> (PostgreSQL 19 documentation),
read on 2026-12-05. The example statements are ours. `SELECT`, `INSERT`, `UPDATE`, `DELETE`, `MERGE` and `VALUES` have one example per main
clause; **every other statement has a single basic example**, so its other clauses are not measured. Expressions, operators, functions and
types are not covered. The examples were syntax-checked once, on 2026-12-05, against PostgreSQL 16.16: all parse except `INSERT .. DO SELECT`,
`REPACK` and `WAIT`, which are newer than 16 and were not checked."
            .to_string(),
        targets: ["sqlite", "mysql", "mariadb"],
        accepts: None,
    });
}

#[test]
fn mysql_statement_document_is_current() {
    check(Doc {
        source: "mysql",
        data: "mysql_statements.tsv",
        file: "MYSQL-STATEMENTS.md",
        intro: "# MySQL statements and what UniSQL translates

Generated by `crates/unisql-differential/tests/sqlite_statements.rs`; do not edit by hand.

The statement list and the examples are ours, written from general knowledge of MySQL. They were **not** taken from the MySQL Reference
Manual, whose terms do not allow that use without Oracle's consent, so the list has not been compared with it and **may be incomplete**.
Every example was syntax-checked on 2026-12-05 against a MySQL 8.4.13 server: none was reported as a syntax error. `SELECT`, `INSERT`,
`REPLACE`, `UPDATE` and `DELETE` have one example per main clause; other statements have a single basic example. Expressions, operators,
functions and types are not covered."
            .to_string(),
        targets: ["postgres", "sqlite", "mariadb"],
        accepts: None,
    });
}
