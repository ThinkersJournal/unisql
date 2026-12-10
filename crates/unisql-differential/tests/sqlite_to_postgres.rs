// SPDX-License-Identifier: MIT OR Apache-2.0
//! SQLite -> PostgreSQL differential suite. The statements are written in SQLite and run on a real
//! SQLite at its **default** settings (case-insensitive LIKE); the translation runs on a real
//! PostgreSQL over an equivalent schema (integer 0/1 flags, as SQLite stores them).
//!
//! Needs the same PostgreSQL as the other suite; fails loudly if it is unreachable.

use std::fmt::Write as _;

use unisql::Allowance as A;
use unisql_differential::{Case, Dir, Engines, Expect, Param, run_case_dir};

const PG: &str = r#"
CREATE TABLE users (id integer PRIMARY KEY, name text NOT NULL, email text, age integer,
                    active integer NOT NULL, score double precision, city text);
CREATE TABLE orders (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES users(id),
                     amount integer NOT NULL, status text NOT NULL);
CREATE TABLE kv (key text PRIMARY KEY, value text, n integer);
INSERT INTO users VALUES
 (1,'alice','alice@example.com',30,1,9.5,'Oslo'),
 (2,'Bob','bob@example.com',25,0,7.25,'Bergen'),
 (3,'carol',NULL,41,1,NULL,'Oslo'),
 (4,'dave','Dave@Example.com',NULL,1,3.0,NULL),
 (5,'Eve_X','eve@example.com',25,0,8.0,'Bergen'),
 (6,'frank%','f@x.org',60,1,1.5,'Trondheim');
INSERT INTO orders VALUES (1,1,100,'paid'),(2,1,250,'paid'),(3,2,75,'open'),(4,3,0,'void'),(5,3,500,'paid'),(6,5,30,'open');
INSERT INTO kv VALUES ('a','1',1),('b',NULL,2),('c','x',NULL),('Cap','z',3);
"#;

const LITE: &str = r#"
CREATE TABLE users (id integer PRIMARY KEY, name text NOT NULL, email text, age integer,
                    active integer NOT NULL, score real, city text);
CREATE TABLE orders (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES users(id),
                     amount integer NOT NULL, status text NOT NULL);
CREATE TABLE kv (key text PRIMARY KEY, value text, n integer);
INSERT INTO users VALUES
 (1,'alice','alice@example.com',30,1,9.5,'Oslo'),
 (2,'Bob','bob@example.com',25,0,7.25,'Bergen'),
 (3,'carol',NULL,41,1,NULL,'Oslo'),
 (4,'dave','Dave@Example.com',NULL,1,3.0,NULL),
 (5,'Eve_X','eve@example.com',25,0,8.0,'Bergen'),
 (6,'frank%','f@x.org',60,1,1.5,'Trondheim');
INSERT INTO orders VALUES (1,1,100,'paid'),(2,1,250,'paid'),(3,2,75,'open'),(4,3,0,'void'),(5,3,500,'paid'),(6,5,30,'open');
INSERT INTO kv VALUES ('a','1',1),('b',NULL,2),('c','x',NULL),('Cap','z',3);
"#;

const COLL: &[A] = &[A::TextCollation];

fn c(name: &'static str, sql: &'static str, allow: &[A]) -> Case {
    Case {
        name,
        sql,
        params: vec![],
        allow: allow.to_vec(),
        ordered: false,
        after: None,
        hold: None,
        schema: None,
        expect: Expect::Same,
    }
}
fn ord(mut x: Case) -> Case {
    x.ordered = true;
    x
}
fn p(mut x: Case, params: Vec<Param>) -> Case {
    x.params = params;
    x
}
fn after(mut x: Case, q: &'static str) -> Case {
    x.after = Some(q);
    x
}
fn exp(mut x: Case, e: Expect) -> Case {
    x.expect = e;
    x
}

fn kv_schema() -> unisql::Schema {
    let mut s = unisql::Schema::new()
        .with_column("kv", "key", unisql::Column::text())
        .with_column("kv", "value", unisql::Column::text())
        .with_column("kv", "n", unisql::Column::numeric())
        .with_unique_key("kv", &["key"]);
    s.mark_columns_complete(vec!["kv".to_string()]);
    s
}

fn cases() -> Vec<Case> {
    let like = [A::LikeCaseSensitivityIsConnectionSetting];
    let kvs = "SELECT key, value, n FROM kv ORDER BY key";
    vec![
        c(
            "hex_literal_compare",
            "SELECT id, X'41' = X'41', x'41' = x'42', X'4142' = x'4142' FROM users",
            &[],
        ),
        c(
            "date_day_modifier",
            "SELECT id, date('2024-02-28', '+1 day'), date('2024-03-01', '-1 days'), date('2023-12-31 23:59:59', '+60 days') FROM users",
            &[A::LenientCast],
        ),
        c(
            "date_zone_offset",
            "SELECT id, date('2024-01-01 01:00:00+05:00', '+0 days'), date('2024-01-01 23:00:00-05:00', '+1 day'), date('2024-01-01T23:30Z', '+0 days'), date('2024-01-01 00:30:00 +01:00', 'start of month'), date('2024-01-01 23:59:59.5', '+0 days'), date('2024-01-01 23:59:59.9999999', '+0 days'), date('2024-01-02 04:59:59.9999999+05:00', '+0 days') FROM users",
            &[A::LenientCast],
        ),
        c(
            "date_month_modifier",
            "SELECT id, date('2024-01-31', '+1 month'), date('2023-01-31', '+1 months'), date('2024-03-31', '-1 month'), date('2024-02-29', '+1 year'), date('2024-02-29', '-4 years'), date('2023-11-30 23:59:59', '+3 months'), date('2024-05-15', '-17 months') FROM users",
            &[A::LenientCast],
        ),
        c(
            "date_start_of_modifier",
            "SELECT id, date('2024-02-29', 'start of month'), date('2024-02-29 23:59:59', 'start of year'), date('2023-01-01', 'start of month'), date('2024-02-29 23:59:59', 'start of day') FROM users",
            &[A::LenientCast],
        ),
        c(
            "date_chained_modifiers",
            "SELECT id, date('2024-02-15', 'start of month', '+1 month', '-1 day'), date('2024-01-31', '+1 month', '+1 month'), date('2024-01-31', '+1 day', '+1 month'), date('2024-03-31', '-1 month', 'start of month'), date('2023-12-31 23:59:59', '+1 year', 'start of year', '-1 days') FROM users",
            &[A::LenientCast],
        ),
        c(
            "date_time_modifiers",
            "SELECT id, date('2024-02-28 23:30:00', '+1 hour'), date('2024-03-01', '-1 seconds'), date('2024-01-31', '+36 hours', '+1 month'), date('2024-12-31 23:00', '+01:00'), date('2024-01-01 00:10', '-00:11'), date(1709251199, 'unixepoch', '+1 second') FROM users",
            &[A::LenientCast],
        ),
        // 2024-01-28 is a Sunday, so the seven dates after it cover every starting weekday.
        c(
            "date_weekday_modifier",
            "SELECT id, date('2024-01-28', 'weekday 0'), date('2024-01-29', 'weekday 0'), date('2024-01-31', 'weekday 3'), date('2024-02-01', 'weekday 3'), date('2024-02-02', 'weekday 1'), date('2024-02-03 23:59:59', 'weekday 6'), date('2024-12-31', 'weekday 5'), date('2024-02-15', 'start of month', 'weekday 2', '+7 days') FROM users",
            &[A::LenientCast],
        ),
        exp(
            c(
                "refuse_date_weekday_modifier",
                "SELECT date('2024-01-31', 'weekday 7') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:date.modifier"),
        ),
        c(
            "date_operand_spacing",
            "SELECT id, CAST(date('2024-02-09 ') AS TEXT), CAST(date('2024-02-09  12:00:00') AS TEXT), CAST(date('2024-02-09T') AS TEXT), CAST(date('2024-02-09 T 12:00') AS TEXT), CAST(date('2024-02-09\t12:00 \n') AS TEXT), CAST(date('2024-02-09 12:00:00+05:00  ') AS TEXT) FROM users",
            &[A::LenientCast],
        ),
        c(
            "datetime_operand_spacing",
            "SELECT id, datetime('2024-02-09 '), datetime('2024-02-09  12:00:00'), time('12:30 '), unixepoch('2024-02-09\t\t12:00'), strftime('%Y-%m-%d %H:%M', '2024-02-09TT12:00  '), date('2024-02-09 ', '+1 day') FROM users",
            &[A::LenientCast],
        ),
        exp(
            c(
                "refuse_date_numeric_operand",
                "SELECT date(2460000.5) FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:date.operand"),
        ),
        exp(
            c(
                "refuse_date_numeric_text_operand",
                "SELECT date('2460000.5', '+1 day') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:date.operand"),
        ),
        exp(
            c(
                "refuse_datetime_numeric_operand",
                "SELECT datetime(-1) FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:date.operand"),
        ),
        exp(
            c(
                "refuse_julianday_numeric_operand",
                "SELECT julianday(2460000) FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:date.operand"),
        ),
        c(
            "datetime_plain",
            "SELECT id, datetime('2024-02-29'), datetime('2024-02-29 23:59:59.999'), datetime('2024-01-01 01:00:00+05:00'), datetime('2024-01-01T23:30Z') FROM users",
            &[A::LenientCast],
        ),
        c(
            "unixepoch_modifier_operand",
            "SELECT id, datetime(0, 'unixepoch'), datetime(1700000000, 'unixepoch'), datetime(-1, 'unixepoch'), datetime(1.9996, 'unixepoch'), datetime('1700000000', 'unixepoch', '+1 day'), date(1709251199, 'unixepoch'), date(1709251199, 'unixepoch', '+1 day'), time(86399, 'unixepoch'), unixepoch(1700000000, 'unixepoch'), strftime('%Y-%m-%d %H:%M', 1700000000, 'unixepoch') FROM users",
            &[A::LenientCast],
        ),
        p(
            c(
                "unixepoch_modifier_param",
                "SELECT id, datetime(?, 'unixepoch') FROM users",
                &[A::LenientCast],
            ),
            vec![Param::Real(1700000000.5)],
        ),
        exp(
            c(
                "refuse_unixepoch_modifier_late",
                "SELECT datetime(0, '+1 day', 'unixepoch') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:datetime.modifier"),
        ),
        c(
            "datetime_time_modifiers",
            "SELECT id, datetime('2024-02-28 23:30:15', '+1 hour'), datetime('2024-03-01', '-1 seconds'), datetime('2023-12-31 23:59:00', '+90 minutes'), datetime('2024-01-01 12:00:00', '-36 hours', '+5 seconds') FROM users",
            &[A::LenientCast],
        ),
        c(
            "datetime_clock_offsets",
            "SELECT id, datetime('2024-02-28 23:30:15', '+01:30'), datetime('2024-03-01', '-00:00:01'), datetime('2024-01-01 12:00:00', '-23:59:59'), time('23:00', '+02:15'), unixepoch('2024-01-01', '+00:01'), strftime('%H:%M', '2024-01-01 00:00', '-00:30') FROM users",
            &[A::LenientCast],
        ),
        exp(
            c(
                "refuse_clock_offset_out_of_range",
                "SELECT datetime('2024-01-31', '+01:60') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:datetime.modifier"),
        ),
        c(
            "subsec_modifier",
            "SELECT id, datetime('2024-02-29 23:59:59.999', 'subsec'), datetime('2024-02-29 23:59:59.9996', 'subsec'), datetime('2024-01-01 00:00:00.0004', 'subsec'), datetime('2024-01-01 00:00:00.0005', 'subsec'), datetime('2024-01-01', 'subsecond', '+1 second'), time('12:34:56.789', 'subsec'), time('2024-01-01 23:59:59.5', '+00:00:01', 'subsec'), unixepoch('2024-01-01 00:00:00.125', 'subsec'), unixepoch('1969-12-31 23:59:59.25', 'subsec'), datetime(1700000000.1236, 'unixepoch', 'subsec') FROM users",
            &[A::LenientCast],
        ),
        exp(
            c(
                "refuse_strftime_subsec",
                "SELECT strftime('%Y', '2024-01-01', 'subsec') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:strftime.modifier"),
        ),
        c(
            "datetime_date_modifiers",
            "SELECT id, datetime('2024-01-31 10:11:12', '+1 month'), datetime('2024-02-29 10:11:12', '+1 year'), datetime('2024-03-31 23:00:00', '-1 month', '+1 day'), datetime('2024-02-29 10:11:12', 'start of month'), datetime('2024-01-31 10:11:12', 'weekday 0'), datetime('2024-05-15 05:00:00', 'start of day', '-1 days') FROM users",
            &[A::LenientCast],
        ),
        exp(
            c(
                "refuse_datetime_modifier",
                "SELECT datetime('2024-01-31', 'localtime') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:datetime.modifier"),
        ),
        c(
            "time_modifiers",
            "SELECT id, time('2024-02-29 23:59:59.999'), time('12:30'), time('2024-01-01 01:00:00+05:00'), time('23:30:15', '+1 hour'), time('00:00', '-1 seconds'), datetime('12:30'), date('12:30', '+1 day') FROM users",
            &[A::LenientCast],
        ),
        exp(
            c(
                "refuse_time_modifier",
                "SELECT time('12:30', 'localtime') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:time.modifier"),
        ),
        c(
            "unixepoch_modifiers",
            "SELECT id, unixepoch('1970-01-01'), unixepoch('2024-02-29 23:59:59.999'), unixepoch('1969-12-31 23:59:59.5'), unixepoch('2024-01-01 01:00:00+05:00'), unixepoch('2024-01-31 10:11:12', '+1 month', '-30 seconds'), unixepoch('12:30') FROM users",
            &[A::LenientCast],
        ),
        exp(
            c(
                "refuse_unixepoch_modifier",
                "SELECT unixepoch('2024-01-31', 'localtime') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:unixepoch.modifier"),
        ),
        c(
            "julianday_modifiers",
            "SELECT id, julianday('2000-01-01 12:00'), julianday('1970-01-01'), julianday('2024-02-29 23:59:59.999'), julianday('2024-02-29 23:59:59.9996'), julianday('1969-07-20 20:17:40+02:00'), julianday('2024-01-31', '+1 month', '-30 seconds'), julianday(1700000000, 'unixepoch'), julianday('2024-03-01') - julianday('2024-02-01') FROM users",
            &[A::LenientCast],
        ),
        exp(
            c(
                "refuse_julianday_modifier",
                "SELECT julianday('2024-01-31', 'localtime') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:julianday.modifier"),
        ),
        // ---- placeholders in every SQLite form
        p(
            c(
                "ph_question",
                "SELECT id, name FROM users WHERE id = ?",
                &[],
            ),
            vec![Param::Int(3)],
        ),
        p(
            c(
                "ph_numbered_reorder",
                "SELECT id FROM users WHERE id = ?2 OR id = ?1 OR id = ?2",
                &[],
            ),
            vec![Param::Int(1), Param::Int(3)],
        ),
        p(
            c(
                "ph_named",
                "SELECT id FROM users WHERE id = :a OR id = :b OR id = :a",
                &[],
            ),
            vec![Param::Int(2), Param::Int(4)],
        ),
        p(
            c(
                "ph_mixed_anon",
                "SELECT id FROM users WHERE age > ? AND city = ?",
                COLL,
            ),
            vec![Param::Int(26), Param::Text("Oslo")],
        ),
        // (`age > ?` has an untyped operand, so it carries the collation allowance)
        // ---- plain exact
        c(
            "select_where",
            "SELECT id FROM users WHERE city = 'Oslo' AND active = 1",
            &[],
        ),
        c(
            "is_null",
            "SELECT id FROM users WHERE age IS NULL OR city IS NULL",
            &[],
        ),
        c(
            "is_true",
            "SELECT id FROM users WHERE (age > 30) IS TRUE",
            &[],
        ),
        c(
            "is_not_true",
            "SELECT id FROM users WHERE (age > 30) IS NOT TRUE",
            &[],
        ),
        c(
            "is_false",
            "SELECT id FROM users WHERE (age > 30) IS FALSE",
            &[],
        ),
        c(
            "is_not_false",
            "SELECT id FROM users WHERE (age > 30) IS NOT FALSE",
            &[],
        ),
        c(
            "bitwise_ops",
            "SELECT id, id & 3, id | 4 FROM users",
            &[A::BitwiseNonNegativeIntegers],
        ),
        c(
            "instr",
            "SELECT id, instr(name, 'a'), instr(name, 'zzz'), instr(name, '') FROM users",
            &[],
        ),
        c(
            "in_between",
            "SELECT id FROM users WHERE id IN (1,3,5) AND age BETWEEN 25 AND 41",
            COLL,
        ),
        c(
            "arith_case",
            "SELECT id, age * 2 + 1, CASE WHEN age >= 40 THEN 'senior' ELSE 'adult' END FROM users WHERE age IS NOT NULL",
            COLL,
        ),
        c(
            "aggregates",
            "SELECT count(*), sum(amount), min(amount), max(amount) FROM orders",
            COLL,
        ),
        c(
            "group_having",
            "SELECT user_id, count(*), sum(amount) FROM orders GROUP BY user_id HAVING sum(amount) > 100",
            COLL,
        ),
        c(
            "join",
            "SELECT u.name, o.amount FROM users u JOIN orders o ON o.user_id = u.id WHERE o.status = 'paid'",
            &[],
        ),
        c(
            "left_join",
            "SELECT u.id, o.id FROM users u LEFT JOIN orders o ON o.user_id = u.id",
            &[],
        ),
        c(
            "subquery_in",
            "SELECT name FROM users WHERE id IN (SELECT user_id FROM orders WHERE amount > 100)",
            COLL,
        ),
        c("values_query", "VALUES (1, 'a'), (2, 'b'), (3, NULL)", &[]),
        c(
            "values_cte",
            "WITH v(n, label) AS (VALUES (1, 'one'), (2, 'two')) SELECT u.name, v.label FROM users u JOIN v ON v.n = u.id",
            &[],
        ),
        c(
            "values_union",
            "SELECT id FROM users WHERE id = 1 UNION ALL VALUES (7), (8)",
            &[],
        ),
        c(
            "values_in",
            "SELECT id FROM users WHERE id IN (VALUES (1), (3))",
            &[],
        ),
        c(
            "values_recursive_anchor",
            "WITH RECURSIVE t(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM t WHERE n < 5) SELECT n FROM t",
            &[],
        ),
        c(
            "cte",
            "WITH big AS (SELECT user_id, sum(amount) AS t FROM orders GROUP BY user_id) SELECT u.name, big.t FROM users u JOIN big ON big.user_id = u.id",
            &[],
        ),
        ord(c(
            "with_recursive",
            "WITH RECURSIVE t(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM t WHERE n < 5) SELECT n FROM t ORDER BY n",
            COLL,
        )),
        ord(c(
            "window_rank",
            "SELECT id, rank() OVER (PARTITION BY city ORDER BY age) FROM users ORDER BY id",
            COLL,
        )),
        c(
            "agg_filter",
            "SELECT count(*) FILTER (WHERE status = 'paid'), count(*) FROM orders",
            &[],
        ),
        c(
            "set_ops",
            "SELECT id FROM users EXCEPT SELECT user_id FROM orders",
            &[],
        ),
        // ---- NULL ordering: SQLite NULLs are SMALLEST, PostgreSQL's are LARGEST
        ord(c(
            "nulls_asc_default",
            "SELECT id, age FROM users ORDER BY age, id",
            COLL,
        )),
        ord(c(
            "nulls_desc_default",
            "SELECT id, age FROM users ORDER BY age DESC, id",
            COLL,
        )),
        ord(c(
            "nulls_explicit_last",
            "SELECT id, age FROM users ORDER BY age NULLS LAST, id",
            COLL,
        )),
        // ---- LIMIT -1 means unlimited on SQLite
        ord(c(
            "limit_minus_one_offset",
            "SELECT id FROM users ORDER BY id LIMIT -1 OFFSET 4",
            COLL,
        )),
        ord(c(
            "limit_offset",
            "SELECT id FROM users ORDER BY id LIMIT 2 OFFSET 1",
            COLL,
        )),
        // ---- LIKE: case-insensitive by default on SQLite; no default escape character
        c(
            "like_ci_default",
            "SELECT name FROM users WHERE name LIKE 'BOB'",
            &like,
        ),
        c(
            "like_prefix_ci",
            "SELECT name FROM users WHERE name LIKE 'A%'",
            &like,
        ),
        c(
            "like_no_escape_backslash",
            "SELECT name FROM users WHERE name LIKE 'frank\\%'",
            &like,
        ),
        c(
            "like_custom_escape",
            "SELECT name FROM users WHERE name LIKE 'Eve!_X' ESCAPE '!'",
            &like,
        ),
        c(
            "not_like",
            "SELECT id FROM users WHERE name NOT LIKE '%A%'",
            &like,
        ),
        c(
            "like_function",
            "SELECT id, like('A%', name), like('eve!_x', name, '!'), NOT like('%a%', name) FROM users",
            &like,
        ),
        p(
            c(
                "like_function_params",
                "SELECT id FROM users WHERE like(?, name) AND id <> ?",
                &like,
            ),
            vec![Param::Text("%A%"), Param::Int(1)],
        ),
        // ---- function renames and mappings
        c(
            "ifnull_coalesce",
            "SELECT id, ifnull(city, 'none') FROM users",
            &[],
        ),
        c(
            "group_concat_sep",
            "SELECT group_concat(name, ',') FROM users WHERE id = 1",
            &[],
        ),
        c(
            "group_concat_default",
            "SELECT group_concat(name) FROM users WHERE id = 1",
            &[],
        ),
        c(
            "group_concat_ordered",
            "SELECT group_concat(name, '|' ORDER BY age, id) FROM users",
            COLL,
        ),
        c(
            "string_funcs",
            "SELECT length(name), replace(name, 'a', 'A'), trim('  x '), ltrim('  x'), lower(name), upper(name) FROM users",
            &[A::AsciiOnlyCaseFolding],
        ),
        c(
            "current_timestamp_is_utc",
            "SELECT substr(CAST(CURRENT_TIMESTAMP AS TEXT), 1, 13), substr(CAST(date(CURRENT_TIMESTAMP) AS TEXT), 1, 10), CAST(date('now') AS TEXT) FROM users WHERE id = 1",
            &[A::NowAsText, A::LenientCast],
        ),
        c(
            "current_date_text",
            "SELECT CAST(CURRENT_DATE AS TEXT) FROM users WHERE id = 1",
            &[A::DateAsText, A::LenientCast],
        ),
        c(
            "current_timestamp",
            "SELECT id FROM users WHERE CURRENT_TIMESTAMP IS NOT NULL AND id = 1",
            &[A::NowAsText],
        ),
        c(
            "int_division",
            "SELECT 7 / 2, -7 / 2, 7 % 3, -7 % 3 FROM users WHERE id = 1",
            &[A::DivisionByZeroIsNull],
        ),
        c(
            "cast_ok",
            "SELECT CAST(id AS TEXT), CAST('12' AS INTEGER) FROM users WHERE id = 1",
            &[A::LenientCast],
        ),
        // ---- DML
        after(
            p(
                c(
                    "insert_values",
                    "INSERT INTO users (id, name, active) VALUES (?, ?, 1)",
                    &[],
                ),
                vec![Param::Int(7), Param::Text("gus")],
            ),
            "SELECT id, name, active FROM users WHERE id = 7",
        ),
        c(
            "insert_returning",
            "INSERT INTO kv (key, value, n) VALUES ('d', 'w', 9) RETURNING key, n",
            &[],
        ),
        after(
            p(
                c(
                    "upsert",
                    "INSERT INTO kv (key, value, n) VALUES (?, ?, ?) ON CONFLICT (key) DO UPDATE SET value = excluded.value, n = excluded.n",
                    &[],
                ),
                vec![Param::Text("a"), Param::Text("new"), Param::Int(11)],
            ),
            kvs,
        ),
        after(
            c(
                "upsert_do_nothing",
                "INSERT INTO kv (key, value, n) VALUES ('a', 'x', 0) ON CONFLICT (key) DO NOTHING",
                &[],
            ),
            kvs,
        ),
        after(
            c(
                "upsert_or_ignore_duplicate",
                "INSERT OR IGNORE INTO kv (key, value, n) VALUES ('a', 'x', 0)",
                &[A::IgnoreCoversOnlyUniqueConflicts],
            ),
            kvs,
        ),
        after(
            c(
                "upsert_or_ignore_new",
                "INSERT OR IGNORE INTO kv (key, value, n) VALUES ('z', 'x', 0)",
                &[A::IgnoreCoversOnlyUniqueConflicts],
            ),
            kvs,
        ),
        exp(
            c(
                "gate_insert_or_ignore",
                "INSERT OR IGNORE INTO kv (key, value, n) VALUES ('a', 'x', 0)",
                &[],
            ),
            Expect::NeedsAllowance(A::IgnoreCoversOnlyUniqueConflicts),
        ),
        c(
            "update_returning",
            "UPDATE users SET age = age + 1 WHERE city = 'Oslo' RETURNING id, age",
            &[],
        ),
        after(
            c("delete_where", "DELETE FROM orders WHERE amount < 100", &[]),
            "SELECT id FROM orders ORDER BY id",
        ),
        // ---- the allowance gate, source side
        exp(
            c(
                "gate_like_source",
                "SELECT name FROM users WHERE name LIKE 'a%'",
                &[],
            ),
            Expect::NeedsAllowance(A::LikeCaseSensitivityIsConnectionSetting),
        ),
        exp(
            c("gate_current_date", "SELECT CURRENT_DATE", &[]),
            Expect::NeedsAllowance(A::DateAsText),
        ),
        exp(
            c("gate_current_timestamp", "SELECT CURRENT_TIMESTAMP", &[]),
            Expect::NeedsAllowance(A::NowAsText),
        ),
        exp(
            c("gate_division", "SELECT 1 / 2", &[]),
            Expect::NeedsAllowance(A::DivisionByZeroIsNull),
        ),
        // ---- known divergences: the allowance is needed because the engines disagree
        exp(
            c(
                "diverge_division_by_zero",
                "SELECT 1 / 0",
                &[A::DivisionByZeroIsNull],
            ),
            Expect::Diverges,
        ),
        exp(
            c(
                "diverge_bad_cast",
                "SELECT CAST('abc' AS INTEGER)",
                &[A::LenientCast],
            ),
            Expect::Diverges,
        ),
        // ---- refusals: SQLite-only functions have no verified PostgreSQL mapping
        exp(
            c(
                "refuse_temporal_arithmetic",
                "SELECT CURRENT_DATE - 1",
                &[A::DateAsText],
            ),
            Expect::Refused("temporal_arithmetic"),
        ),
        exp(
            c("refuse_scalar_min", "SELECT min(id, 3) FROM users", COLL),
            Expect::Refused("fn:min.scalar"),
        ),
        exp(
            c("refuse_scalar_max", "SELECT max(id, 3, 5) FROM users", COLL),
            Expect::Refused("fn:max.scalar"),
        ),
        exp(
            c(
                "upper_needs_allowance",
                "SELECT upper(name) FROM users",
                &[],
            ),
            Expect::NeedsAllowance(A::AsciiOnlyCaseFolding),
        ),
        exp(
            c(
                "lower_needs_allowance",
                "SELECT lower(name) FROM users",
                &[],
            ),
            Expect::NeedsAllowance(A::AsciiOnlyCaseFolding),
        ),
        Case {
            schema: Some(kv_schema()),
            ..exp(
                c("refuse_upper_non_text", "SELECT upper(n) FROM kv", &[]),
                Expect::Refused("fn:upper.non_text"),
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..exp(
                c("refuse_lower_non_text", "SELECT lower(n) FROM kv", &[]),
                Expect::Refused("fn:lower.non_text"),
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..c(
                "concat_text",
                "SELECT key, concat(value, '-', key), concat(value), concat('', 'é😀 ') FROM kv",
                &[],
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..exp(
                c("refuse_concat_number", "SELECT concat(n, 'x') FROM kv", &[]),
                Expect::Refused("fn:concat"),
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..c(
                "likely_hints",
                "SELECT key, likely(n), unlikely(n + 1) * 2 FROM kv WHERE likely(n IS NOT NULL)",
                &[],
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..c(
                "total_rows",
                "SELECT total(n), total(DISTINCT n) FROM kv",
                &[],
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..c(
                "total_no_rows",
                "SELECT total(n) FROM kv WHERE key = 'no such key'",
                &[],
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..c(
                "unicode_text",
                "SELECT key, unicode(value), unicode(''), unicode(' '), unicode('é'), unicode('😀x') FROM kv",
                &[],
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..c(
                "hex_text",
                "SELECT key, hex(value), hex(''), hex(' a '), hex('é😀') FROM kv",
                &[],
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..c(
                "quote_text",
                "SELECT key, quote(value), quote(''), quote('it''s'), quote('a\\b'), quote('é😀') FROM kv",
                &[],
            )
        },
        c(
            "quote_literal_text",
            "SELECT id, quote('o''k') FROM users",
            &[],
        ),
        c(
            "unhex_literals",
            "SELECT id, length(unhex('')), unhex('00ff') = x'00FF', unhex('C3A9') = x'C3A9', unhex('00') = x'01', length(unhex('00ff00')) FROM users",
            &[],
        ),
        c(
            "zeroblob_literals",
            "SELECT id, length(zeroblob(0)), zeroblob(1) = x'00', zeroblob(3) = x'000000', zeroblob(1) = x'0000', length(zeroblob(5)) FROM users",
            &[],
        ),
        exp(
            c("refuse_quote_number", "SELECT quote(1) FROM users", &[]),
            Expect::Refused("fn:quote.operand"),
        ),
        exp(
            c("refuse_unhex_odd", "SELECT unhex('abc') FROM users", &[]),
            Expect::Refused("fn:unhex.args"),
        ),
        Case {
            schema: Some(kv_schema()),
            ..exp(
                c("refuse_unhex_column", "SELECT unhex(value) FROM kv", &[]),
                Expect::Refused("fn:unhex.args"),
            )
        },
        exp(
            c(
                "refuse_zeroblob_column",
                "SELECT zeroblob(id) FROM users",
                &[],
            ),
            Expect::Refused("fn:zeroblob.args"),
        ),
        Case {
            schema: Some(kv_schema()),
            ..c(
                "char_literals",
                "SELECT key, char(65), char(72, 105, 233, 128512), char(32) FROM kv",
                &[],
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..exp(
                c("refuse_unicode_number", "SELECT unicode(n) FROM kv", &[]),
                Expect::Refused("fn:unicode.operand"),
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..exp(
                c("refuse_hex_number", "SELECT hex(255) FROM kv", &[]),
                Expect::Refused("fn:hex.operand"),
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..exp(
                c("refuse_char_column", "SELECT char(n) FROM kv", &[]),
                Expect::Refused("fn:char.args"),
            )
        },
        Case {
            schema: Some(kv_schema()),
            ..exp(
                c("refuse_char_zero", "SELECT char(0) FROM kv", &[]),
                Expect::Refused("fn:char.args"),
            )
        },
        c(
            "iif_if",
            "SELECT id, iif(id > 1, 'more', 'one'), if(id = 1 OR NOT (id < 3), id, 0), iif(id IS NULL, 1, 2), iif(id IN (1, 2) AND id BETWEEN 2 AND 3, 1, 0) FROM users",
            &[],
        ),
        Case {
            schema: Some(kv_schema()),
            ..c(
                "iif_null_condition",
                "SELECT key, iif(n > 0, 'positive', 'other'), iif(value LIKE 'a%', 1, 0) FROM kv",
                &[A::LikeCaseSensitivityIsConnectionSetting],
            )
        },
        exp(
            c(
                "refuse_iif_value_condition",
                "SELECT iif(id, 1, 0) FROM users",
                &[],
            ),
            Expect::Refused("fn:iif.condition"),
        ),
        exp(
            c(
                "refuse_if_and_value",
                "SELECT if(id > 0 AND id, 1, 0) FROM users",
                &[],
            ),
            Expect::Refused("fn:if.condition"),
        ),
        // No divergence case: this suite's PostgreSQL has the C locale, which folds ASCII only, as
        // SQLite does. Under en_US.utf8 (PostgreSQL 16, run by hand) upper('é') is 'É' and
        // lower('Σ') is 'σ', where SQLite returns both unchanged.
        c(
            "case_folding_ascii_and_null",
            "SELECT upper(email), lower(email), upper(city), upper(''), lower(NULL) FROM users",
            &[A::AsciiOnlyCaseFolding],
        ),
        exp(
            c("refuse_random", "SELECT random()", &[]),
            Expect::Refused("fn:random"),
        ),
        exp(
            c("refuse_typeof", "SELECT typeof(id) FROM users", &[]),
            Expect::Refused("fn:typeof"),
        ),
        c(
            "strftime_formats",
            "SELECT id, strftime('%Y-%m-%d %H:%M:%S', '2024-02-29 23:59:59.999'), strftime('%d/%m/%Y', '2024-03-05'), strftime('%Y%j', '2024-12-31'), strftime('%Y-%m-%dT%H:%M', '2024-01-01 01:00:00+05:00'), strftime('%H_%M.%S, %j', '00:00:07'), strftime('%Y-%m', '2024-01-31', '+1 month', '-1 day') FROM users",
            &[A::LenientCast],
        ),
        c(
            "strftime_epoch_weekday",
            "SELECT id, strftime('%s', '1970-01-01'), strftime('%s', '2024-02-29 23:59:59.999'), strftime('%s', '1969-12-31 23:59:59.5'), strftime('%s', '2024-01-31', '+1 day'), strftime('%w', '2024-02-25'), strftime('%w', '2024-02-29'), strftime('%w', '2024-02-29', 'weekday 0') FROM users",
            &[A::LenientCast],
        ),
        exp(
            c(
                "refuse_strftime_format",
                "SELECT strftime('%W', '2024-01-31') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:strftime.format"),
        ),
        exp(
            c(
                "refuse_strftime_modifier",
                "SELECT strftime('%Y', '2024-01-31', 'localtime') FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:strftime.modifier"),
        ),
        // ---- INSERT OR REPLACE: read as REPLACE INTO; an upsert over every column when the schema
        // states the table and its one unique key
        Case {
            schema: Some(kv_schema()),
            after: Some("SELECT key, value, n FROM kv ORDER BY key"),
            ..c(
                "or_replace_existing",
                "INSERT OR REPLACE INTO kv (key, value, n) VALUES ('a', 'rep', 9)",
                &[A::ReplaceIsUpsert],
            )
        },
        Case {
            schema: Some(kv_schema()),
            after: Some("SELECT key, value, n FROM kv ORDER BY key"),
            ..c(
                "or_replace_new",
                "INSERT OR REPLACE INTO kv (key, value, n) VALUES ('fresh', 'x', 9)",
                &[A::ReplaceIsUpsert],
            )
        },
        c(
            "substr_literal_range",
            "SELECT id, substr(name, 1), substr(name, 2, 3), substring(name, 3, 100), substr(name, 100), substr(name, 2, 0) FROM users",
            &[],
        ),
        exp(
            c(
                "refuse_substr_negative_start",
                "SELECT substr(name, -2) FROM users",
                &[],
            ),
            Expect::Refused("fn:substr.args"),
        ),
        exp(
            c(
                "refuse_substr_column_start",
                "SELECT substr(name, age) FROM users",
                &[],
            ),
            Expect::Refused("fn:substr.args"),
        ),
        // ---- not in the IR
        exp(
            c(
                "refuse_or_replace_no_schema",
                "INSERT OR REPLACE INTO kv (key, value) VALUES ('a', 'b')",
                &[],
            ),
            Expect::Refused("replace_into"),
        ),
        exp(
            c(
                "ir_glob",
                "SELECT name FROM users WHERE name GLOB 'a*'",
                &[],
            ),
            Expect::NotInIr("binary_operator"),
        ),
    ]
}

#[test]
fn sqlite_to_postgres_differential() {
    let mut e = Engines::open_with(PG, LITE, false)
        .unwrap_or_else(|m| panic!("ENGINE UNAVAILABLE (test must not be skipped): {m}"));
    // A session far from UTC, so a translation that follows the session time zone differs.
    e.pg.batch_execute("SET TIME ZONE 'Pacific/Kiritimati'")
        .expect("set time zone");
    let (pgv, litev) = (e.pg_version(), e.sqlite_version());
    let cs = cases();
    let outcomes: Vec<_> = cs
        .iter()
        .map(|c| run_case_dir(&mut e, c, Dir::SqliteToPg))
        .collect();

    let mut log = String::new();
    writeln!(
        log,
        "sqlite {litev} -> postgres {pgv}; cases={}",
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
    let matrix = unisql_differential::matrix_rows(&outcomes);
    writeln!(
        log,
        "\nMATRIX (construct, tier) from {} passing translated cases:",
        outcomes
            .iter()
            .filter(|o| o.passed && o.translated.is_some())
            .count()
    )
    .unwrap();
    for (k, t) in &matrix {
        writeln!(log, "  {k:<28} {t}").unwrap();
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    let _ = std::fs::write(dir.join("DIFFERENTIAL-sqlite-postgres.txt"), &log);
    // The PostgreSQL dialect module's matrix: how PostgreSQL gives each construct, from SQLite text.
    let v = pgv.split_whitespace().next().unwrap_or("").to_string();
    let _ = std::fs::write(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../unisql-dialect-postgres/matrix-postgres-from-sqlite.tsv"),
        unisql_differential::matrix_tsv(&outcomes, "postgres", &v, "sqlite", &[]),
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
