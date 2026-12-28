// SPDX-License-Identifier: MIT OR Apache-2.0
//! `CREATE TABLE` translation, checked by behaviour: the PostgreSQL definition and each translation
//! are created on the real engines, and every probe statement must be accepted or rejected alike and
//! leave the same number of rows.

use mysql::prelude::Queryable;
use postgres::{Client, NoTls};
use unisql::{Allowance, Options, translate};

struct Case {
    ddl: &'static str,
    /// `@` stands for the table name.
    probes: &'static [&'static str],
    targets: &'static [&'static str],
}

const ALL: &[&str] = &["mysql", "mariadb", "sqlite"];

const CASES: &[Case] = &[
    Case {
        ddl: "CREATE TABLE ct_int (id integer PRIMARY KEY, s smallint, b bigint NOT NULL)",
        probes: &[
            "INSERT INTO @ VALUES (1, 32767, 9223372036854775807)",
            "INSERT INTO @ VALUES (2, 32768, 1)",
            "INSERT INTO @ VALUES (2147483648, 1, 1)",
            "INSERT INTO @ VALUES (1, 1, 1)",
            "INSERT INTO @ VALUES (3, NULL, NULL)",
            "INSERT INTO @ (b) VALUES (5)",
            "INSERT INTO @ VALUES (NULL, 1, 1)",
        ],
        targets: ALL,
    },
    Case {
        ddl: "CREATE TABLE ct_text (code varchar(3) PRIMARY KEY, note text, tag varchar(5) UNIQUE DEFAULT 'x''y')",
        probes: &[
            "INSERT INTO @ (code) VALUES ('ab')",
            "INSERT INTO @ (code, tag) VALUES ('AB', 'T')",
            "INSERT INTO @ (code, tag) VALUES ('ab ', 't')",
            "INSERT INTO @ (code, tag) VALUES ('abcd', 'u')",
            "INSERT INTO @ (code, tag) VALUES ('c', NULL)",
            "INSERT INTO @ (code, tag) VALUES ('d', NULL)",
            "INSERT INTO @ (code) VALUES ('e')",
        ],
        targets: ALL,
    },
    Case {
        ddl: "CREATE TABLE ct_misc (a integer, b integer, flag boolean NOT NULL DEFAULT false, f double precision, r bytea, UNIQUE (a, b))",
        probes: &[
            "INSERT INTO @ (a, b) VALUES (1, 2)",
            "INSERT INTO @ (a, b) VALUES (1, 2)",
            "INSERT INTO @ (a, b) VALUES (1, NULL)",
            "INSERT INTO @ (a, b) VALUES (1, NULL)",
            "INSERT INTO @ (a, flag) VALUES (3, NULL)",
            "INSERT INTO @ (a, f) VALUES (4, 1.5)",
        ],
        targets: ALL,
    },
    Case {
        ddl: "CREATE TABLE ct_bin (k bytea PRIMARY KEY CHECK (octet_length(k) <= 4), v bytea CHECK (OCTET_LENGTH(v) <= 2))",
        probes: &[
            "INSERT INTO @ VALUES (<abcd>, <ab>)",
            "INSERT INTO @ VALUES (<abcde>, <a>)",
            "INSERT INTO @ VALUES (<abcd >, <a>)",
            "INSERT INTO @ VALUES (<abcd>, <a>)",
            "INSERT INTO @ VALUES (<ABCD>, NULL)",
            "INSERT INTO @ VALUES (<ab>, <abc>)",
            "INSERT INTO @ VALUES (<ab>, <a>)",
            "INSERT INTO @ VALUES (<ab >, <a>)",
            "INSERT INTO @ VALUES (NULL, <a>)",
        ],
        targets: ALL,
    },
    Case {
        ddl: "CREATE TABLE ct_dt (d date PRIMARY KEY, t timestamp)",
        probes: &[
            "INSERT INTO @ VALUES ('2024-02-29', '2026-12-31 23:59:59')",
            "INSERT INTO @ VALUES ('0001-01-01', '9999-12-31 00:00:00')",
            "INSERT INTO @ VALUES ('2026-02-29', NULL)",
            "INSERT INTO @ VALUES ('2026-04-31', NULL)",
            "INSERT INTO @ VALUES ('2026-13-01', NULL)",
            "INSERT INTO @ VALUES ('0000-01-01', NULL)",
            "INSERT INTO @ VALUES ('now ', '2026-01-01 25:00:00')",
            "INSERT INTO @ VALUES ('2026-01-01', '2026-02-30 00:00:00')",
            "INSERT INTO @ VALUES ('2026-01-02', 'abc')",
            "INSERT INTO @ VALUES ('2460000', NULL)",
            "INSERT INTO @ VALUES ('2024-02-29', NULL)",
            "INSERT INTO @ VALUES ('2026-01-03', NULL)",
        ],
        targets: &["sqlite"],
    },
    Case {
        ddl: "CREATE TABLE ct_exact (d date, n numeric(5, 2))",
        probes: &[
            "INSERT INTO @ VALUES ('2024-02-29', 999.99)",
            "INSERT INTO @ VALUES ('2023-02-29', 1)",
            "INSERT INTO @ VALUES (NULL, 1000)",
            "INSERT INTO @ VALUES ('0000-00-00', 1)",
            "INSERT INTO @ VALUES ('2024-00-10', 1)",
            "INSERT INTO @ VALUES ('2024-10-00', 1)",
            "INSERT INTO @ VALUES ('0000-01-01', 1)",
        ],
        targets: &["mysql", "mariadb"],
    },
    Case {
        ddl: "CREATE TABLE ct_ts (t timestamp PRIMARY KEY, u timestamp without time zone)",
        probes: &[
            "INSERT INTO @ VALUES ('2024-02-29 23:59:59.000001', NULL)",
            "INSERT INTO @ VALUES ('2024-02-29 23:59:59.000002', '9999-12-31 00:00:00')",
            "INSERT INTO @ VALUES ('2024-02-29 23:59:59.000001', NULL)",
            "INSERT INTO @ VALUES ('2023-02-29 00:00:00', NULL)",
            "INSERT INTO @ VALUES ('2024-01-01 24:00:01', NULL)",
            "INSERT INTO @ VALUES ('0000-00-00 00:00:00', NULL)",
            "INSERT INTO @ VALUES ('2024-00-10 00:00:00', NULL)",
            "INSERT INTO @ VALUES ('0001-01-01 00:00:00', '0000-01-01 00:00:00')",
        ],
        targets: &["mysql", "mariadb"],
    },
    Case {
        ddl: "CREATE TABLE ct_id (id bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, v integer)",
        probes: &[
            "INSERT INTO @ (v) VALUES (1)",
            "INSERT INTO @ (v) VALUES (2)",
            "INSERT INTO @ (id, v) VALUES (1, 3)",
        ],
        targets: ALL,
    },
    Case {
        ddl: "CREATE TABLE ct_serial (id serial PRIMARY KEY, v integer)",
        probes: &[
            "INSERT INTO @ (v) VALUES (1)",
            "INSERT INTO @ (v) VALUES (2)",
        ],
        targets: ALL,
    },
    Case {
        ddl: "CREATE TABLE ct_check (n integer CHECK (n > 0 AND n <= 10), m bigint, s varchar(5) CHECK (s IN ('a', 'b''c')), u text CHECK (u <> ''), CHECK (m BETWEEN -2 AND 2))",
        probes: &[
            "INSERT INTO @ VALUES (1, -2, 'a', 'x')",
            "INSERT INTO @ VALUES (0, 0, 'a', 'x')",
            "INSERT INTO @ VALUES (11, 0, 'a', 'x')",
            "INSERT INTO @ VALUES (10, 3, 'a', 'x')",
            "INSERT INTO @ VALUES (10, 2, 'b''c', ' ')",
            "INSERT INTO @ VALUES (1, 0, 'A', 'x')",
            "INSERT INTO @ VALUES (1, 0, 'a ', 'x')",
            "INSERT INTO @ VALUES (1, 0, 'a', '')",
            "INSERT INTO @ VALUES (NULL, NULL, NULL, NULL)",
            "UPDATE @ SET n = 0 WHERE n = 1",
        ],
        targets: ALL,
    },
    Case {
        ddl: "CREATE TABLE ct_uuid (v uuid UNIQUE)",
        probes: &[
            "INSERT INTO @ (v) VALUES ('a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11')",
            "INSERT INTO @ (v) VALUES ('a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11')",
            "INSERT INTO @ (v) VALUES ('a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11 ')",
            "INSERT INTO @ (v) VALUES ('a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11  ')",
            "INSERT INTO @ (v) VALUES (' a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11')",
            "INSERT INTO @ (v) VALUES ('a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a1')",
            "INSERT INTO @ (v) VALUES ('a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11a')",
            "INSERT INTO @ (v) VALUES ('a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a1g')",
            "INSERT INTO @ (v) VALUES ('a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11
')",
            "INSERT INTO @ (v) VALUES ('')",
            "INSERT INTO @ (v) VALUES ('a0eebc99_9c0b_4ef8_bb6d_6bb9bd380a11')",
            "INSERT INTO @ (v) VALUES ('A0EEBC99-9C0B-4EF8-BB6D-6BB9BD380A11')",
            "INSERT INTO @ (v) VALUES ('a0eebc999c0b4ef8bb6d6bb9bd380a11')",
            "INSERT INTO @ (v) VALUES ('{a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11}')",
            "INSERT INTO @ (v) VALUES (NULL)",
        ],
        targets: ALL,
    },
    Case {
        ddl: "CREATE TABLE ct_json (j json)",
        probes: &[
            "INSERT INTO @ VALUES ('{\"a\": [1, 2.5e+2, null]}')",
            "INSERT INTO @ VALUES (' true ')",
            "INSERT INTO @ VALUES ('\"x\"')",
            "INSERT INTO @ VALUES ('01')",
            "INSERT INTO @ VALUES ('1.')",
            "INSERT INTO @ VALUES ('[1,]')",
            "INSERT INTO @ VALUES ('{a:1}')",
            "INSERT INTO @ VALUES ('')",
            "INSERT INTO @ VALUES ('1 2')",
            "INSERT INTO @ VALUES ('NaN')",
            "INSERT INTO @ VALUES (NULL)",
        ],
        targets: &["mysql", "sqlite"],
    },
    // `jsonb` takes the same documents as `json` on these probes; what differs (`\u0000`, a lone surrogate on
    // SQLite, what is stored) is measured in `jsonb_columns.rs`.
    Case {
        ddl: "CREATE TABLE ct_jsonb (j jsonb)",
        probes: &[
            "INSERT INTO @ VALUES ('{\"a\": [1, 2.5e+2, null]}')",
            "INSERT INTO @ VALUES ('{\"b\":1,\"a\":2,\"a\":3, \"c\" : 1.50}')",
            "INSERT INTO @ VALUES (' true ')",
            "INSERT INTO @ VALUES ('\"x\"')",
            "INSERT INTO @ VALUES ('01')",
            "INSERT INTO @ VALUES ('1.')",
            "INSERT INTO @ VALUES ('[1,]')",
            "INSERT INTO @ VALUES ('{a:1}')",
            "INSERT INTO @ VALUES ('')",
            "INSERT INTO @ VALUES ('1 2')",
            "INSERT INTO @ VALUES ('NaN')",
            "INSERT INTO @ VALUES (NULL)",
        ],
        targets: &["mysql", "sqlite"],
    },
    // The parent `ct_parent` is created from `PARENT` first.
    Case {
        ddl: "CREATE TABLE ct_child (id integer PRIMARY KEY, p integer REFERENCES ct_parent (id), a varchar(3), b bytea CHECK (octet_length(b) <= 2), FOREIGN KEY (a, b) REFERENCES ct_parent (a, b))",
        probes: &[
            "INSERT INTO @ (id, p) VALUES (1, 1)",
            "INSERT INTO @ (id, p) VALUES (2, 9)",
            "INSERT INTO @ (id, p) VALUES (3, NULL)",
            "INSERT INTO @ VALUES (4, 1, 'k', <v>)",
            "INSERT INTO @ VALUES (5, 1, 'K', <v>)",
            "INSERT INTO @ VALUES (6, 1, 'k', <w>)",
            "INSERT INTO @ VALUES (7, 1, 'z', NULL)",
            "DELETE FROM ct_parent WHERE id = 1",
            "UPDATE ct_parent SET id = 5 WHERE id = 1",
            "DELETE FROM ct_parent WHERE id = 2",
        ],
        targets: ALL,
    },
];

const PARENT: &str = "CREATE TABLE ct_parent (id integer PRIMARY KEY, a varchar(3), b bytea CHECK (octet_length(b) <= 2), UNIQUE (a, b))";

fn env(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.into())
}

/// Run `ddl` then the probes; each `bool` is "accepted", the last value the row count.
fn behaviour(
    table: &str,
    ddl: &str,
    probes: &[impl AsRef<str>],
    run: &mut dyn FnMut(&str) -> Result<(), String>,
    count: &mut dyn FnMut(&str) -> i64,
) -> (Vec<bool>, i64) {
    run(&format!("DROP TABLE IF EXISTS {table}")).expect("drop");
    run(ddl).unwrap_or_else(|e| panic!("{ddl}: {e}"));
    let accepted = probes
        .iter()
        .map(|p| run(&p.as_ref().replace('@', table)).is_ok())
        .collect();
    let rows = count(&format!("SELECT COUNT(*) FROM {table}"));
    run(&format!("DROP TABLE {table}")).expect("drop");
    (accepted, rows)
}

#[test]
fn create_table_behaves_alike() {
    let pg_url = env(
        "UNISQL_PG_URL",
        "postgres://postgres:unisql@127.0.0.1:55432/postgres",
    );
    let pg = std::cell::RefCell::new(Client::connect(&pg_url, NoTls).expect("PostgreSQL"));
    let conn = |v: &str, port: u16| {
        let url = env(v, &format!("mysql://root:unisql@127.0.0.1:{port}/uni"));
        mysql::Conn::new(mysql::Opts::from_url(&url).expect("url")).expect("MySQL/MariaDB")
    };
    let my = std::cell::RefCell::new(conn("UNISQL_MYSQL_URL", 53306));
    let maria = std::cell::RefCell::new(conn("UNISQL_MARIADB_URL", 53307));
    let lite = rusqlite::Connection::open_in_memory().expect("SQLite");
    let mut opts = Options::default();
    opts.allow
        .insert(Allowance::IdentityCounterFollowsExplicitValues);
    opts.allow.insert(Allowance::ForeignKeysEnabledByConnection);
    opts.allow.insert(Allowance::TimestampInputFormsDiffer);
    opts.allow.insert(Allowance::UuidLowercaseTextOnly);
    opts.allow.insert(Allowance::DateTimeCanonicalTextOnly);
    opts.allow.insert(Allowance::JsonInputLimitsDiffer);
    opts.allow.insert(Allowance::JsonbStoredAsWritten);
    lite.execute_batch("PRAGMA foreign_keys = ON")
        .expect("pragma");
    // Parents of `ct_child`, left in place for the whole run (child dropped first on a rerun).
    let setup = |target: &str, run: &mut dyn FnMut(&str) -> Result<(), String>, row: &str| {
        let parent = translate(PARENT, "postgres", target, &opts)
            .map_or_else(|_| PARENT.to_string(), |o| o.sql);
        let parent = if target == "postgres" {
            PARENT
        } else {
            &parent
        };
        for q in [
            "DROP TABLE IF EXISTS ct_child",
            "DROP TABLE IF EXISTS ct_parent",
            parent,
            row,
            "INSERT INTO ct_parent (id) VALUES (2)",
        ] {
            run(q).unwrap_or_else(|e| panic!("{target} {q}: {e}"));
        }
    };
    let row = "INSERT INTO ct_parent VALUES (1, 'k', 'v')";
    setup(
        "postgres",
        &mut |q| pg.borrow_mut().batch_execute(q).map_err(|e| e.to_string()),
        row,
    );
    setup(
        "mysql",
        &mut |q| my.borrow_mut().query_drop(q).map_err(|e| e.to_string()),
        row,
    );
    setup(
        "mariadb",
        &mut |q| maria.borrow_mut().query_drop(q).map_err(|e| e.to_string()),
        row,
    );
    setup(
        "sqlite",
        &mut |q| lite.execute_batch(q).map_err(|e| e.to_string()),
        "INSERT INTO ct_parent VALUES (1, 'k', CAST('v' AS BLOB))",
    );
    let mut failures = Vec::new();
    for case in CASES {
        let table = case.ddl.split_whitespace().nth(2).expect("name");
        // `<x>` is a binary value: a plain string, except on a SQLite `STRICT` table.
        let probes = |open: &str, close: &str| -> Vec<String> {
            case.probes
                .iter()
                .map(|p| {
                    if p.contains("(<") || p.contains(" <") {
                        p.replace('<', open).replace('>', close)
                    } else {
                        p.to_string()
                    }
                })
                .collect()
        };
        let (plain, blob) = (probes("'", "'"), probes("CAST('", "' AS BLOB)"));
        let source = behaviour(
            table,
            case.ddl,
            &plain,
            &mut |q| pg.borrow_mut().batch_execute(q).map_err(|e| e.to_string()),
            &mut |q| pg.borrow_mut().query_one(q, &[]).expect("count").get(0),
        );
        for target in case.targets {
            let out = match translate(case.ddl, "postgres", target, &opts) {
                Ok(o) => o.sql,
                Err(e) => {
                    failures.push(format!("{table} {target}: {e}"));
                    continue;
                }
            };
            let got = if *target == "sqlite" {
                behaviour(
                    table,
                    &out,
                    &blob,
                    &mut |q| lite.execute_batch(q).map_err(|e| e.to_string()),
                    &mut |q| lite.query_row(q, [], |r| r.get(0)).expect("count"),
                )
            } else {
                let c = if *target == "mysql" { &my } else { &maria };
                behaviour(
                    table,
                    &out,
                    &plain,
                    &mut |q| c.borrow_mut().query_drop(q).map_err(|e| e.to_string()),
                    &mut |q| c.borrow_mut().query_first(q).expect("count").expect("row"),
                )
            };
            let want = source.clone();
            if got != want {
                failures.push(format!("{table} {target}: {got:?} != {want:?}\n  {out}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// SQLite `STRICT` tables to PostgreSQL, on probes outside the allowance's stated differences.
#[test]
fn create_table_from_sqlite_behaves_alike() {
    let pg_url = env(
        "UNISQL_PG_URL",
        "postgres://postgres:unisql@127.0.0.1:55432/postgres",
    );
    let pg = std::cell::RefCell::new(Client::connect(&pg_url, NoTls).expect("PostgreSQL"));
    let lite = rusqlite::Connection::open_in_memory().expect("SQLite");
    let mut opts = Options::default();
    opts.allow.insert(Allowance::StrictTableCoercionsDiffer);
    let cases: &[(&str, &[&str])] = &[
        (
            "CREATE TABLE ct_lite (a INT, b INTEGER NOT NULL DEFAULT 7, f REAL, t TEXT UNIQUE DEFAULT 'x''y', r BLOB) STRICT",
            &[
                "INSERT INTO @ (a) VALUES (9223372036854775807)",
                "INSERT INTO @ (a) VALUES (9223372036854775808.5)",
                "INSERT INTO @ (a, t) VALUES (1, 'X''Y')",
                "INSERT INTO @ (a, t) VALUES (2, 'x''y ')",
                "INSERT INTO @ (a) VALUES (3)",
                "INSERT INTO @ (b, t) VALUES (NULL, 'n')",
                "INSERT INTO @ (a, t) VALUES ('abc', 'q')",
                "INSERT INTO @ (f, t) VALUES (1.5, NULL)",
                "INSERT INTO @ (f, t) VALUES ('abc', NULL)",
            ],
        ),
        (
            "CREATE TABLE ct_lkey (k TEXT, n INTEGER, v BLOB, PRIMARY KEY (k, n)) STRICT",
            &[
                "INSERT INTO @ (k, n) VALUES ('a', 1)",
                "INSERT INTO @ (k, n) VALUES ('A', 1)",
                "INSERT INTO @ (k, n) VALUES ('a', 1)",
                "INSERT INTO @ (k, n) VALUES (NULL, 2)",
                "INSERT INTO @ (k, n) VALUES ('b', NULL)",
            ],
        ),
        (
            "CREATE TABLE ct_ltext (k TEXT PRIMARY KEY) STRICT",
            &[
                "INSERT INTO @ VALUES ('a')",
                "INSERT INTO @ VALUES ('a')",
                "INSERT INTO @ VALUES (NULL)",
            ],
        ),
    ];
    for (ddl, probes) in cases {
        let table = ddl.split_whitespace().nth(2).expect("name");
        let out = translate(ddl, "sqlite", "postgres", &opts).expect(ddl).sql;
        let source = behaviour(
            table,
            ddl,
            probes,
            &mut |q| lite.execute_batch(q).map_err(|e| e.to_string()),
            &mut |q| lite.query_row(q, [], |r| r.get(0)).expect("count"),
        );
        let got = behaviour(
            table,
            &out,
            probes,
            &mut |q| pg.borrow_mut().batch_execute(q).map_err(|e| e.to_string()),
            &mut |q| pg.borrow_mut().query_one(q, &[]).expect("count").get(0),
        );
        assert_eq!(got, source, "{out}");
    }
    // A rowid key needs its own allowance (the list below refuses it without).
    let mut identity = opts.clone();
    identity
        .allow
        .insert(Allowance::IdentityCounterIgnoresExplicitValues);
    for ddl in [
        "CREATE TABLE ct_lrow (id INTEGER PRIMARY KEY, v INTEGER) STRICT",
        "CREATE TABLE ct_lrow (id INTEGER, v INTEGER, PRIMARY KEY (id)) STRICT",
    ] {
        let out = translate(ddl, "sqlite", "postgres", &identity)
            .expect(ddl)
            .sql;
        let probes = [
            "INSERT INTO @ (v) VALUES (1)",
            "INSERT INTO @ (v) VALUES (2)",
            "INSERT INTO @ (id, v) VALUES (1, 3)",
            "INSERT INTO @ (id, v) VALUES (9, 4)",
        ];
        let source = behaviour(
            "ct_lrow",
            ddl,
            &probes,
            &mut |q| lite.execute_batch(q).map_err(|e| e.to_string()),
            &mut |q| lite.query_row(q, [], |r| r.get(0)).expect("count"),
        );
        let got = behaviour(
            "ct_lrow",
            &out,
            &probes,
            &mut |q| pg.borrow_mut().batch_execute(q).map_err(|e| e.to_string()),
            &mut |q| pg.borrow_mut().query_one(q, &[]).expect("count").get(0),
        );
        assert_eq!(got, source, "{out}");
    }
    for ddl in [
        "CREATE TABLE t (a INTEGER)",
        "CREATE TABLE t (a ANY) STRICT",
        "CREATE TABLE t (a INTEGER PRIMARY KEY) STRICT",
        "CREATE TABLE t (a INTEGER, PRIMARY KEY (a)) STRICT",
        "CREATE TABLE t (a INTEGER PRIMARY KEY AUTOINCREMENT) STRICT",
        "CREATE TABLE t (a TEXT) STRICT, WITHOUT ROWID",
        "CREATE TABLE t (a TEXT REFERENCES u (id)) STRICT",
        "CREATE TABLE t (a INTEGER CHECK (a > 0)) STRICT",
        "CREATE TABLE t (a TEXT COLLATE NOCASE) STRICT",
    ] {
        assert!(
            translate(ddl, "sqlite", "postgres", &opts).is_err(),
            "{ddl}"
        );
    }
    assert!(translate("CREATE TABLE t (a TEXT) STRICT", "sqlite", "mysql", &opts).is_err());
}

/// MySQL / MariaDB tables to PostgreSQL, on probes outside the allowance's stated differences.
#[test]
fn create_table_from_mysql_behaves_alike() {
    let pg_url = env(
        "UNISQL_PG_URL",
        "postgres://postgres:unisql@127.0.0.1:55432/postgres",
    );
    let pg = std::cell::RefCell::new(Client::connect(&pg_url, NoTls).expect("PostgreSQL"));
    let mut opts = Options::default();
    opts.allow.insert(Allowance::MysqlColumnCoercionsDiffer);
    let probes: &[&str] = &[
        "INSERT INTO @ (id, code) VALUES (1, 'ab')",
        "INSERT INTO @ (id, code) VALUES (2, 'AB')",
        "INSERT INTO @ (id, code) VALUES (3, 'ab ')",
        "INSERT INTO @ (id, code) VALUES (1, 'z')",
        "INSERT INTO @ (id, code) VALUES (4, 'abcd')",
        "INSERT INTO @ (id, code) VALUES (5, NULL)",
        "INSERT INTO @ (id, s) VALUES (6, 32767)",
        "INSERT INTO @ (id, s) VALUES (7, 32768)",
        "INSERT INTO @ (id, d) VALUES (8, 999.994)",
        "INSERT INTO @ (id, d) VALUES (9, 999.995)",
        "INSERT INTO @ (id, k) VALUES (10, 'ab')",
        "INSERT INTO @ (id, k) VALUES (11, 'abc')",
        "INSERT INTO @ (id, k) VALUES (12, 'ab')",
        "INSERT INTO @ (id, f, big) VALUES (13, 1.5, 9223372036854775807)",
        "INSERT INTO @ (id) VALUES (NULL)",
    ];
    for (source, var, port, collation) in [
        ("mysql", "UNISQL_MYSQL_URL", 53306, "utf8mb4_0900_bin"),
        ("mariadb", "UNISQL_MARIADB_URL", 53307, "utf8mb4_nopad_bin"),
    ] {
        let url = env(var, &format!("mysql://root:unisql@127.0.0.1:{port}/uni"));
        let my = std::cell::RefCell::new(
            mysql::Conn::new(mysql::Opts::from_url(&url).expect("url")).expect(source),
        );
        let ddl = format!(
            "CREATE TABLE ct_my (id INT PRIMARY KEY, s SMALLINT, big BIGINT, f DOUBLE, d DECIMAL(5, 2), \
             code VARCHAR(3) CHARACTER SET utf8mb4 COLLATE {collation} UNIQUE DEFAULT 'q', \
             k VARBINARY(2), r LONGBLOB, UNIQUE (k)) ENGINE = InnoDB"
        );
        let out = translate(&ddl, source, "postgres", &opts).expect(&ddl).sql;
        let want = behaviour(
            "ct_my",
            &ddl,
            probes,
            &mut |q| my.borrow_mut().query_drop(q).map_err(|e| e.to_string()),
            &mut |q| my.borrow_mut().query_first(q).expect("count").expect("row"),
        );
        let got = behaviour(
            "ct_my",
            &out,
            probes,
            &mut |q| pg.borrow_mut().batch_execute(q).map_err(|e| e.to_string()),
            &mut |q| pg.borrow_mut().query_one(q, &[]).expect("count").get(0),
        );
        assert_eq!(got, want, "{source}: {out}");

        let parent = "CREATE TABLE ct_myp (id INT PRIMARY KEY, day DATE UNIQUE)";
        let child = "CREATE TABLE ct_myc (id INT PRIMARY KEY, p INT, day DATE,                      FOREIGN KEY (p) REFERENCES ct_myp (id), FOREIGN KEY (day) REFERENCES ct_myp (day))";
        let [parent_pg, child_pg] =
            [parent, child].map(|d| translate(d, source, "postgres", &opts).expect(d).sql);
        let probes = [
            "INSERT INTO ct_myp VALUES (1, '2024-02-29')",
            "INSERT INTO ct_myp VALUES (2, '2023-02-29')",
            "INSERT INTO ct_myp VALUES (3, '2024-13-01')",
            "INSERT INTO @ VALUES (1, 1, '2024-02-29')",
            "INSERT INTO @ VALUES (2, 9, NULL)",
            "INSERT INTO @ VALUES (3, NULL, '2000-01-01')",
            "INSERT INTO @ VALUES (4, NULL, NULL)",
            "DELETE FROM ct_myp WHERE id = 1",
            "UPDATE ct_myp SET id = 5 WHERE id = 1",
        ];
        let mut run_my = |q: &str| my.borrow_mut().query_drop(q).map_err(|e| e.to_string());
        let mut run_pg = |q: &str| pg.borrow_mut().batch_execute(q).map_err(|e| e.to_string());
        for run in [
            &mut run_my as &mut dyn FnMut(&str) -> Result<(), String>,
            &mut run_pg,
        ] {
            run("DROP TABLE IF EXISTS ct_myc").expect("drop");
            run("DROP TABLE IF EXISTS ct_myp").expect("drop");
        }
        run_my(parent).expect(parent);
        run_pg(&parent_pg).expect(&parent_pg);
        let want = behaviour("ct_myc", child, &probes, &mut run_my, &mut |q| {
            my.borrow_mut().query_first(q).expect("count").expect("row")
        });
        let got = behaviour("ct_myc", &child_pg, &probes, &mut run_pg, &mut |q| {
            pg.borrow_mut().query_one(q, &[]).expect("count").get(0)
        });
        assert_eq!(got, want, "{source}: {child_pg}");
        assert_eq!(
            want.0,
            [true, false, false, true, false, false, true, false, false],
            "{source}"
        );
        run_my("DROP TABLE ct_myp").expect("drop");
        run_pg("DROP TABLE ct_myp").expect("drop");

        // `AUTO_INCREMENT` needs its own allowance (the list below refuses it without).
        let mut identity = opts.clone();
        identity
            .allow
            .insert(Allowance::IdentityCounterIgnoresExplicitValues);
        let ddl = "CREATE TABLE ct_mya (id BIGINT AUTO_INCREMENT PRIMARY KEY, v INT)";
        let out = translate(ddl, source, "postgres", &identity)
            .expect(ddl)
            .sql;
        let probes = [
            "INSERT INTO @ (v) VALUES (1)",
            "INSERT INTO @ (v) VALUES (2)",
            "INSERT INTO @ (id, v) VALUES (1, 3)",
            "INSERT INTO @ (id, v) VALUES (9, 4)",
        ];
        let want = behaviour("ct_mya", ddl, &probes, &mut run_my, &mut |q| {
            my.borrow_mut().query_first(q).expect("count").expect("row")
        });
        let got = behaviour("ct_mya", &out, &probes, &mut run_pg, &mut |q| {
            pg.borrow_mut().query_one(q, &[]).expect("count").get(0)
        });
        assert_eq!(got, want, "{source}: {out}");
        for ddl in [
            "CREATE TABLE t (a INT AUTO_INCREMENT UNIQUE)",
            "CREATE TABLE t (a DOUBLE AUTO_INCREMENT PRIMARY KEY)",
        ] {
            assert!(
                translate(ddl, source, "postgres", &identity).is_err(),
                "{ddl}"
            );
        }

        for ddl in [
            "CREATE TABLE t (a VARCHAR(3))",
            "CREATE TABLE t (a VARCHAR(3) COLLATE utf8mb4_bin)",
            "CREATE TABLE t (a INT UNSIGNED)",
            "CREATE TABLE t (a BOOLEAN)",
            "CREATE TABLE t (a DECIMAL)",
            "CREATE TABLE t (a INT AUTO_INCREMENT PRIMARY KEY)",
            "CREATE TABLE t (a INT REFERENCES u (id))",
            "CREATE TABLE t (a INT, FOREIGN KEY (a) REFERENCES u (id) ON DELETE CASCADE)",
            "CREATE TABLE t (a INT, FOREIGN KEY (a) REFERENCES t (a))",
            "CREATE TABLE t (a INT CHECK (a > 0))",
            "CREATE TABLE t (a INT, KEY (a))",
            "CREATE TABLE t (a INT) ENGINE = MyISAM",
        ] {
            assert!(
                translate(ddl, source, "postgres", &opts).is_err(),
                "{source}: {ddl}"
            );
        }
    }
}

/// MySQL and MariaDB cannot make `LONGTEXT` or `LONGBLOB` a key or give it a literal default, so a PostgreSQL
/// `text` or `bytea` column that is one is refused, with every allowance granted (the refusal is not a missing
/// allowance). Found by a mutation run: `||` to `&&` in the `long` test of the MySQL `create_table` survived.
#[test]
fn mysql_refuses_a_long_column_as_a_key_or_with_a_default() {
    let mut all = Options::default();
    for a in Allowance::ALL {
        all.allow.insert(*a);
    }
    for target in ["mysql", "mariadb"] {
        for sql in [
            "CREATE TABLE t (a text PRIMARY KEY)",
            "CREATE TABLE t (a text UNIQUE)",
            "CREATE TABLE t (a text DEFAULT 'x')",
            "CREATE TABLE t (a bytea PRIMARY KEY)",
        ] {
            let err = translate(sql, "postgres", target, &all).unwrap_err();
            assert!(
                format!("{err:?}").contains("create_table.long_column_key_or_default"),
                "{target}: {sql}: {err:?}"
            );
        }
    }
}

#[test]
fn create_table_refuses_what_it_does_not_keep() {
    for sql in [
        "CREATE TEMPORARY TABLE t (a integer)",
        "CREATE TABLE t (a integer REFERENCES u)",
        "CREATE TABLE t (a integer REFERENCES u (id) ON DELETE CASCADE)",
        "CREATE TABLE t (a integer REFERENCES s.u (id))",
        "CREATE TABLE t (a integer CHECK (a > 0 OR a < -1))",
        "CREATE TABLE t (a integer CHECK (a > 1.5))",
        "CREATE TABLE t (a text CHECK (a > 'b'))",
        "CREATE TABLE t (a integer, b integer CHECK (b < a))",
        "CREATE TABLE t (a integer, b integer, CHECK (a > 0 AND b > 0))",
        "CREATE TABLE t (a integer CONSTRAINT c CHECK (a > 0))",
        "CREATE TABLE t (a integer, FOREIGN KEY (a) REFERENCES u (id) ON UPDATE SET NULL)",
        "CREATE TABLE t (a integer, FOREIGN KEY (a) REFERENCES u (id) DEFERRABLE)",
        "CREATE TABLE t (a integer, FOREIGN KEY (a) REFERENCES u (id) MATCH FULL)",
        "CREATE TABLE t (a integer, FOREIGN KEY (b) REFERENCES u (id))",
        "CREATE TABLE t (a timestamptz)",
        "CREATE TABLE t (a json PRIMARY KEY)",
        "CREATE TABLE t (a json UNIQUE)",
        "CREATE TABLE t (a json DEFAULT '1')",
        "CREATE TABLE t (a timestamp(3))",
        "CREATE TABLE t (a bytea CHECK (octet_length(a) < 4))",
        "CREATE TABLE t (a bytea CHECK (octet_length(a) <= 0))",
        "CREATE TABLE t (a bytea, b bytea CHECK (octet_length(a) <= 4))",
        "CREATE TABLE t (a text CHECK (octet_length(a) <= 4))",
        "CREATE TABLE t (a integer DEFAULT 1 + 1)",
        "CREATE TABLE t (a bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY)",
        "CREATE TABLE t AS SELECT 1",
        "CREATE TABLE s.t (a integer)",
    ] {
        for target in ALL {
            assert!(
                translate(sql, "postgres", target, &Options::default()).is_err(),
                "{target}: {sql}"
            );
        }
    }
    let mut json = Options::default();
    json.allow.insert(Allowance::JsonInputLimitsDiffer);
    // MariaDB's `JSON_VALID` accepts text that is not JSON.
    assert!(translate("CREATE TABLE t (a json)", "postgres", "mariadb", &json).is_err());
    // `jsonb` is kept as written, so it needs its own allowance besides the one `json` needs; MariaDB is refused
    // as for `json`, and a `jsonb` key or default is refused as for `json`.
    let mut jsonb = json.clone();
    jsonb.allow.insert(Allowance::JsonbStoredAsWritten);
    for target in ["mysql", "sqlite"] {
        let sql = "CREATE TABLE t (a jsonb)";
        assert!(
            translate(sql, "postgres", target, &json).is_err(),
            "{target}: needs jsonb_stored_as_written"
        );
        let err = translate(sql, "postgres", target, &Options::default())
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("json_input_limits_differ") || err.contains("jsonb_stored_as_written"),
            "{target}: {err}"
        );
        assert!(
            translate(sql, "postgres", target, &jsonb).is_ok(),
            "{target}"
        );
        for refused in [
            "CREATE TABLE t (a jsonb PRIMARY KEY)",
            "CREATE TABLE t (a jsonb UNIQUE)",
            "CREATE TABLE t (a jsonb DEFAULT '1')",
        ] {
            assert!(
                translate(refused, "postgres", target, &jsonb).is_err(),
                "{target}: {refused}"
            );
        }
    }
    assert!(translate("CREATE TABLE t (a jsonb)", "postgres", "mariadb", &jsonb).is_err());
    assert!(
        translate(
            "CREATE TABLE t (a integer)",
            "mysql",
            "sqlite",
            &Options::default()
        )
        .is_err()
    );
}
