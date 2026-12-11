// SPDX-License-Identifier: MIT OR Apache-2.0
//! PostgreSQL -> SQLite differential suite (first slice). Needs a reachable PostgreSQL
//! (`UNISQL_PG_URL`, default 127.0.0.1:55432, database created with `--locale=C`); fails loudly if not.
//!
//! The fixture schema is hand-written per engine. That is deliberate: the schema/type codec is part
//! of the portable unit and is *not* produced by statement translation (docs/MEASUREMENT.md, oracle
//! finding). Booleans are `boolean` on PostgreSQL and `integer 0/1` on SQLite.

use std::fmt::Write as _;

use unisql::Allowance as A;
use unisql_differential::Cell;
use unisql_differential::{Case, Engines, Expect, Param, rows_equal, run_case};

const PG: &str = r#"
CREATE TABLE users (id integer PRIMARY KEY, name text NOT NULL, email text, age integer,
                    active boolean NOT NULL, score double precision, city text);
CREATE TABLE orders (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES users(id),
                     amount integer NOT NULL, status text NOT NULL);
CREATE TABLE kv (key text PRIMARY KEY, value text, n integer);
CREATE TABLE docs (id integer PRIMARY KEY, data jsonb);
CREATE TABLE events (id integer PRIMARY KEY, at timestamptz NOT NULL);
CREATE TABLE fixed_ts (id integer PRIMARY KEY, at timestamptz NOT NULL);
CREATE TABLE epoch_tok (id integer PRIMARY KEY, expires_at timestamptz NOT NULL);
INSERT INTO epoch_tok VALUES (1, '2099-01-01 00:00:00+00'), (2, '2000-01-01 00:00:00+00');
CREATE TABLE json_tok (id integer PRIMARY KEY, body jsonb);
CREATE TABLE edge_ts (id integer PRIMARY KEY, at timestamptz NOT NULL);
INSERT INTO edge_ts VALUES (1, '2020-12-31 08:30:00+00'), (2, '2021-01-01 08:30:00+00'), (3, '2021-01-04 08:30:00+00'), (4, '2018-12-31 08:30:00+00'), (5, '2016-01-03 08:30:00+00'), (6, '2024-12-30 08:30:00+00'), (7, '2027-01-01 08:30:00+00'), (8, '2019-06-30 08:30:00+00');
INSERT INTO fixed_ts VALUES (1, '2020-06-15 13:45:30+00'), (2, '1999-12-31 23:59:59+00'), (3, '2024-02-29 00:00:00+00');
INSERT INTO docs VALUES (1,'{"a":"x","n":5,"t":true,"o":{"k":"deep"}}'),(2,'{"a":null,"n":7}');
INSERT INTO events VALUES (1, now() - interval '10 seconds'),(2, now() - interval '120 seconds'),(3, now() - interval '3600 seconds');
INSERT INTO users VALUES
 (1,'alice','alice@example.com',30,true,9.5,'Oslo'),
 (2,'Bob','bob@example.com',25,false,7.25,'Bergen'),
 (3,'carol',NULL,41,true,NULL,'Oslo'),
 (4,'dave','Dave@Example.com',NULL,true,3.0,NULL),
 (5,'Eve_X','eve@example.com',25,false,8.0,'Bergen'),
 (6,'frank%','f@x.org',60,true,1.5,'Trondheim');
INSERT INTO orders VALUES (1,1,100,'paid'),(2,1,250,'paid'),(3,2,75,'open'),(4,3,0,'void'),(5,3,500,'paid'),(6,5,30,'open');
INSERT INTO kv VALUES ('a','1',1),('b',NULL,2),('c','x',NULL),('Cap','z',3);
"#;

const LITE: &str = r#"
CREATE TABLE users (id integer PRIMARY KEY, name text NOT NULL, email text, age integer,
                    active integer NOT NULL, score real, city text);
CREATE TABLE orders (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES users(id),
                     amount integer NOT NULL, status text NOT NULL);
CREATE TABLE kv (key text PRIMARY KEY, value text, n integer);
CREATE TABLE docs (id integer PRIMARY KEY, data text);
CREATE TABLE events (id integer PRIMARY KEY, at text NOT NULL);
CREATE TABLE fixed_ts (id integer PRIMARY KEY, at text NOT NULL);
-- the same instants stored as unix seconds, as auth-framework's SQLite backend does
CREATE TABLE epoch_tok (id integer PRIMARY KEY, expires_at integer NOT NULL);
INSERT INTO epoch_tok VALUES (1, 4070908800), (2, 946684800);
CREATE TABLE json_tok (id integer PRIMARY KEY, body text);
CREATE TABLE edge_ts (id integer PRIMARY KEY, at text NOT NULL);
INSERT INTO edge_ts VALUES (1, '2020-12-31 08:30:00'), (2, '2021-01-01 08:30:00'), (3, '2021-01-04 08:30:00'), (4, '2018-12-31 08:30:00'), (5, '2016-01-03 08:30:00'), (6, '2024-12-30 08:30:00'), (7, '2027-01-01 08:30:00'), (8, '2019-06-30 08:30:00');
INSERT INTO fixed_ts VALUES (1, '2020-06-15 13:45:30'), (2, '1999-12-31 23:59:59'), (3, '2024-02-29 00:00:00');
INSERT INTO docs VALUES (1,'{"a":"x","n":5,"t":true,"o":{"k":"deep"}}'),(2,'{"a":null,"n":7}');
INSERT INTO events VALUES (1, datetime('now','-10 seconds')),(2, datetime('now','-120 seconds')),(3, datetime('now','-3600 seconds'));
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
const ARR: &[A] = &[A::ArrayNullSemantics];

/// The classes of the `users` fixture columns.
fn users_schema() -> unisql::Schema {
    use unisql::Column;
    unisql::Schema::new()
        .with_column("users", "id", Column::numeric())
        .with_column("users", "name", Column::text())
        .with_column("users", "age", Column::numeric())
        .with_column("users", "active", Column::boolean())
}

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

fn cases() -> Vec<Case> {
    let like = [A::LikeCaseSensitivityIsConnectionSetting];
    let ilike = [
        A::LikeCaseSensitivityIsConnectionSetting,
        A::AsciiOnlyCaseFolding,
    ];
    let kvs = "SELECT key, value, n FROM kv ORDER BY key";
    vec![
        c(
            "substr_literal_range",
            "SELECT id, substr(name, 1), substr(name, 2, 3), substring(name FROM 3 FOR 100), substr(name, 100), substr(name, 2, 0) FROM users",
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
        // ---- exact core
        p(
            c(
                "select_param",
                "SELECT id, name FROM users WHERE id = $1",
                &[],
            ),
            vec![Param::Int(3)],
        ),
        c(
            "select_equals_text",
            "SELECT id FROM users WHERE city = 'Oslo' AND active = TRUE",
            &[A::BooleanAsInteger],
        ),
        p(
            c(
                "param_reuse_reorder",
                "SELECT id FROM users WHERE id = $2 OR id = $1 OR id = $2",
                &[],
            ),
            vec![Param::Int(1), Param::Int(3)],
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
        exp(
            c(
                "refuse_regexp_match",
                "SELECT id FROM users WHERE city ~ '^O'",
                &[],
            ),
            Expect::Refused("regexp"),
        ),
        c(
            "bitwise_ops",
            "SELECT id, id & 3, id | 4, id << 1, id >> 1 FROM users",
            &[A::BitwiseNonNegativeIntegers],
        ),
        exp(
            c(
                "refuse_bitxor",
                "SELECT id # 1 FROM users",
                &[A::BitwiseNonNegativeIntegers],
            ),
            Expect::Refused("bitwise.xor"),
        ),
        exp(
            c("refuse_ceil", "SELECT ceil(score) FROM users", &[]),
            Expect::Refused("fn:ceil"),
        ),
        exp(
            c("refuse_floor", "SELECT floor(score) FROM users", &[]),
            Expect::Refused("fn:floor"),
        ),
        exp(
            c("refuse_bit_string", "SELECT X'41' FROM users", &[]),
            Expect::NotInIr("hex_literal"),
        ),
        exp(
            c("refuse_bit_literal", "SELECT B'101' FROM users", &[]),
            Expect::NotInIr("bit_literal"),
        ),
        exp(
            c("refuse_bitwise_not", "SELECT ~age FROM users", &[]),
            Expect::NotInIr("bitwise_not"),
        ),
        c(
            "mod_function",
            "SELECT id, mod(age, 7), mod(-age, 7) FROM users",
            &[A::DivisionByZeroIsNull],
        ),
        c(
            "strpos_position",
            "SELECT id, strpos(name, 'a'), position('a' in name), strpos(name, 'zzz'), strpos(name, '') FROM users",
            &[],
        ),
        c(
            "in_list",
            "SELECT id FROM users WHERE id IN (1, 3, 5) AND id NOT IN (5)",
            &[],
        ),
        c(
            "between",
            "SELECT id FROM users WHERE age BETWEEN 25 AND 41",
            COLL,
        ),
        c(
            "comparison_ops",
            "SELECT id FROM users WHERE age >= 30 AND age < 60 AND id <> 3",
            COLL,
        ),
        c(
            "arith",
            "SELECT id, age * 2 + 1 AS a FROM users WHERE age IS NOT NULL",
            &[],
        ),
        c(
            "case_when",
            "SELECT id, CASE WHEN age >= 40 THEN 'senior' WHEN age IS NULL THEN 'unknown' ELSE 'adult' END AS k FROM users",
            COLL,
        ),
        c(
            "case_operand",
            "SELECT id, CASE city WHEN 'Oslo' THEN 1 WHEN 'Bergen' THEN 2 ELSE 0 END FROM users",
            &[],
        ),
        c(
            "coalesce_nullif",
            "SELECT id, coalesce(city, 'none'), nullif(age, 25) FROM users",
            &[],
        ),
        c(
            "string_funcs",
            "SELECT id, length(name), replace(name, 'a', 'A'), ltrim('  x') FROM users",
            &[],
        ),
        c(
            "concat_op",
            "SELECT name || '-' || coalesce(city, '?') FROM users",
            &[],
        ),
        c(
            "aggregates",
            "SELECT count(*), count(status), sum(amount), min(amount), max(amount) FROM orders",
            COLL,
        ),
        c(
            "count_distinct",
            "SELECT count(DISTINCT user_id) FROM orders",
            &[],
        ),
        c(
            "avg_cast",
            "SELECT CAST(avg(amount) AS DOUBLE PRECISION) FROM orders",
            &[A::LenientCast],
        ),
        c(
            "group_having",
            "SELECT user_id, count(*) AS n, sum(amount) AS total FROM orders GROUP BY user_id HAVING sum(amount) > 100",
            COLL,
        ),
        c("distinct", "SELECT DISTINCT city FROM users", &[]),
        c(
            "inner_join",
            "SELECT u.name, o.amount FROM users u JOIN orders o ON o.user_id = u.id WHERE o.status = 'paid'",
            &[],
        ),
        c(
            "left_join",
            "SELECT u.id, o.id FROM users u LEFT JOIN orders o ON o.user_id = u.id",
            &[],
        ),
        c(
            "in_subquery",
            "SELECT name FROM users WHERE id IN (SELECT user_id FROM orders WHERE amount > 100)",
            COLL,
        ),
        c(
            "exists",
            "SELECT name FROM users u WHERE EXISTS (SELECT 1 FROM orders o WHERE o.user_id = u.id AND o.status = 'open')",
            &[],
        ),
        c(
            "scalar_subquery",
            "SELECT id, (SELECT count(*) FROM orders o WHERE o.user_id = u.id) FROM users u",
            &[],
        ),
        c(
            "union_all",
            "SELECT id FROM users WHERE id < 3 UNION ALL SELECT id FROM orders WHERE id < 3",
            &[],
        ),
        c(
            "union_distinct",
            "SELECT user_id FROM orders UNION SELECT id FROM users WHERE id > 4",
            &[],
        ),
        c(
            "intersect",
            "SELECT id FROM users INTERSECT SELECT user_id FROM orders",
            &[],
        ),
        c(
            "except",
            "SELECT id FROM users EXCEPT SELECT user_id FROM orders",
            &[],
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
            "WITH big AS (SELECT user_id, sum(amount) AS total FROM orders GROUP BY user_id) SELECT u.name, big.total FROM users u JOIN big ON big.user_id = u.id",
            &[],
        ),
        // ---- ordering, null ordering, limit/offset
        ord(c(
            "order_asc_nulls",
            "SELECT id, age FROM users ORDER BY age, id",
            COLL,
        )),
        ord(c(
            "order_desc_nulls",
            "SELECT id, age FROM users ORDER BY age DESC, id",
            COLL,
        )),
        ord(c(
            "order_nulls_first",
            "SELECT id, age FROM users ORDER BY age NULLS FIRST, id",
            COLL,
        )),
        ord(c(
            "order_desc_nulls_last",
            "SELECT id, age FROM users ORDER BY age DESC NULLS LAST, id",
            COLL,
        )),
        ord(c(
            "limit_offset",
            "SELECT id FROM users ORDER BY id LIMIT 2 OFFSET 1",
            COLL,
        )),
        ord(c(
            "offset_only",
            "SELECT id FROM users ORDER BY id OFFSET 4",
            COLL,
        )),
        ord(c(
            "order_text",
            "SELECT name FROM users ORDER BY name",
            COLL,
        )),
        c(
            "text_less_than",
            "SELECT id FROM users WHERE name < 'Z' AND name > 'A'",
            COLL,
        ),
        // ---- LIKE family
        p(
            c(
                "like_param",
                "SELECT name FROM users WHERE name LIKE $1",
                &like,
            ),
            vec![Param::Text("a%")],
        ),
        c(
            "like_case_sensitive",
            "SELECT name FROM users WHERE name LIKE 'bob'",
            &like,
        ),
        c(
            "like_escape_percent",
            "SELECT name FROM users WHERE name LIKE 'frank\\%'",
            &like,
        ),
        c(
            "like_underscore",
            "SELECT name FROM users WHERE name LIKE 'Eve\\_X'",
            &like,
        ),
        c(
            "not_like",
            "SELECT id FROM users WHERE name NOT LIKE '%a%'",
            &like,
        ),
        p(
            c("ilike", "SELECT id FROM users WHERE email ILIKE $1", &ilike),
            vec![Param::Text("%EXAMPLE.COM")],
        ),
        // ---- DML
        after(
            p(
                c(
                    "insert_values",
                    "INSERT INTO users (id, name, active) VALUES ($1, $2, TRUE)",
                    &[A::BooleanAsInteger],
                ),
                vec![Param::Int(7), Param::Text("gus")],
            ),
            "SELECT id, name, active FROM users WHERE id = 7",
        ),
        exp(
            c(
                "refuse_insert_default",
                "INSERT INTO users (id, name, city) VALUES (9, 'gus', DEFAULT)",
                &[],
            ),
            Expect::Refused("insert.default_value"),
        ),
        c(
            "insert_returning",
            "INSERT INTO kv (key, value, n) VALUES ('d', 'w', 9) RETURNING key, n",
            &[],
        ),
        after(
            p(
                c(
                    "upsert_do_update",
                    "INSERT INTO kv (key, value, n) VALUES ($1, $2, $3) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, n = EXCLUDED.n",
                    &[],
                ),
                vec![Param::Text("a"), Param::Text("new"), Param::Int(11)],
            ),
            kvs,
        ),
        after(
            p(
                c(
                    "upsert_insert_path",
                    "INSERT INTO kv (key, value, n) VALUES ($1, $2, $3) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
                    &[],
                ),
                vec![Param::Text("z"), Param::Text("fresh"), Param::Int(1)],
            ),
            kvs,
        ),
        after(
            c(
                "upsert_do_nothing",
                "INSERT INTO kv (key, value, n) VALUES ('a', 'ignored', 0) ON CONFLICT (key) DO NOTHING",
                &[],
            ),
            kvs,
        ),
        after(
            c(
                "upsert_where",
                "INSERT INTO kv (key, value, n) VALUES ('a', 'w', 5) ON CONFLICT (key) DO UPDATE SET n = EXCLUDED.n WHERE kv.n < EXCLUDED.n",
                COLL,
            ),
            kvs,
        ),
        c(
            "update_returning",
            "UPDATE users SET age = age + 1 WHERE city = 'Oslo' RETURNING id, age",
            &[],
        ),
        after(
            c(
                "update_subquery",
                "UPDATE orders SET status = 'vip' WHERE user_id IN (SELECT id FROM users WHERE city = 'Oslo')",
                &[],
            ),
            "SELECT id, status FROM orders ORDER BY id",
        ),
        after(
            c(
                "update_from",
                "UPDATE orders SET status = 'x' FROM users WHERE users.id = orders.user_id AND users.city = 'Bergen'",
                &[],
            ),
            "SELECT id, status FROM orders ORDER BY id",
        ),
        c(
            "delete_returning",
            "DELETE FROM orders WHERE status = 'open' RETURNING id",
            &[],
        ),
        after(
            c("delete_where", "DELETE FROM orders WHERE amount < 100", &[]),
            "SELECT id FROM orders ORDER BY id",
        ),
        // ---- functions with a stated tier
        c(
            "string_agg_single",
            "SELECT string_agg(name, ',') FROM users WHERE id = 1",
            &[],
        ),
        c("char_length", "SELECT char_length(name) FROM users", &[]),
        c(
            "agg_order_desc_nulls_last",
            "SELECT string_agg(name, '|' ORDER BY age DESC NULLS LAST, id) FROM users",
            COLL,
        ),
        c(
            "agg_order_default_nulls",
            "SELECT string_agg(name, '|' ORDER BY age, id) FROM users",
            COLL,
        ),
        exp(
            c(
                "refuse_agg_order_sum",
                "SELECT sum(amount ORDER BY id) FROM orders",
                COLL,
            ),
            Expect::Refused("fn:sum.order_by"),
        ),
        c(
            "btrim_forms",
            "SELECT btrim('  hi  '), btrim('xxhixx', 'x')",
            &[],
        ),
        c(
            "octet_length_utf8",
            "SELECT octet_length('abc'), octet_length('héllo')",
            &[],
        ),
        c(
            "current_date_text",
            "SELECT CAST(CURRENT_DATE AS TEXT) FROM users WHERE id = 1",
            &[A::DateAsText, A::LenientCast],
        ),
        c(
            "now_as_text",
            "SELECT id FROM users WHERE now() IS NOT NULL AND id = 1",
            &[A::NowAsText],
        ),
        c(
            "cast_int_text",
            "SELECT CAST(id AS TEXT), CAST('12' AS INTEGER) FROM users WHERE id = 1",
            &[A::LenientCast],
        ),
        c(
            "lower_upper_ascii",
            "SELECT lower(name), upper(name) FROM users",
            &[A::AsciiOnlyCaseFolding],
        ),
        c(
            "int_division",
            "SELECT 7 / 2, -7 / 2, 7 % 3, -7 % 3 FROM users WHERE id = 1",
            &[A::DivisionByZeroIsNull],
        ),
        // ---- the allowance gate: without the allowance there is NO text
        exp(
            c("gate_current_date", "SELECT CURRENT_DATE", &[]),
            Expect::NeedsAllowance(A::DateAsText),
        ),
        exp(
            c("gate_now", "SELECT now()", &[]),
            Expect::NeedsAllowance(A::NowAsText),
        ),
        exp(
            c(
                "gate_like",
                "SELECT name FROM users WHERE name LIKE 'a%'",
                &[],
            ),
            Expect::NeedsAllowance(A::LikeCaseSensitivityIsConnectionSetting),
        ),
        exp(
            c("gate_division", "SELECT 1 / 2", &[]),
            Expect::NeedsAllowance(A::DivisionByZeroIsNull),
        ),
        exp(
            c(
                "gate_bool_literal",
                "SELECT id FROM users WHERE active = TRUE",
                &[],
            ),
            Expect::NeedsAllowance(A::BooleanAsInteger),
        ),
        // ---- the allowance is needed: engines genuinely disagree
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
        // ---- known-bad controls, one per column codec (ROADMAP "Column and type codec"): the
        // statement translates, and without a declared codec the result silently differs
        exp(
            c(
                "diverge_codec_epoch_compare",
                "SELECT id FROM epoch_tok WHERE expires_at > now()",
                &[A::NowAsText, A::TextCollation],
            ),
            Expect::Diverges,
        ),
        exp(
            c(
                "diverge_codec_epoch_read",
                "SELECT CAST(expires_at AS TEXT) FROM epoch_tok WHERE id = 1",
                &[A::LenientCast],
            ),
            Expect::Diverges,
        ),
        exp(
            c(
                "diverge_codec_json_equality",
                "SELECT id FROM docs WHERE data = '{\"n\":7,\"a\":null}'",
                &[A::TextCollation],
            ),
            Expect::Diverges,
        ),
        // ---- refusals: no text
        ord(c(
            "distinct_on_emulated",
            "SELECT DISTINCT ON (city) city, id FROM users WHERE city IS NOT NULL ORDER BY city, id",
            COLL,
        )),
        // ---- WITH before INSERT / UPDATE / DELETE (probed per engine)
        Case {
            after: Some("SELECT * FROM kv ORDER BY 1"),
            ..c(
                "with_update",
                "WITH s AS (SELECT key FROM kv WHERE n = 1) UPDATE kv SET n = n + 10 WHERE key IN (SELECT key FROM s)",
                &[],
            )
        },
        Case {
            after: Some("SELECT * FROM kv ORDER BY 1"),
            ..c(
                "with_delete",
                "WITH s AS (SELECT key FROM kv WHERE n = 1) DELETE FROM kv WHERE key IN (SELECT key FROM s)",
                &[],
            )
        },
        Case {
            after: Some("SELECT * FROM kv ORDER BY 1"),
            ..c(
                "with_insert",
                "WITH s AS (SELECT 'z' AS key) INSERT INTO kv (key, value, n) SELECT key, 'v', 9 FROM s",
                &[],
            )
        },
        c(
            "escape_string_literal",
            "SELECT char_length(E'a\\nb\\t\\\\') FROM users WHERE id = 1",
            &[],
        ),
        exp(
            c(
                "refuse_at_time_zone",
                "SELECT CAST(CAST('2020-01-01 00:00:00+00' AS TIMESTAMPTZ) AT TIME ZONE 'UTC' AS TEXT)",
                &[A::LenientCast],
            ),
            Expect::Refused("at_time_zone"),
        ),
        exp(
            c(
                "refuse_array_subquery",
                "SELECT array_length(ARRAY(SELECT id FROM users), 1)",
                &[],
            ),
            Expect::Refused("array_subquery"),
        ),
        exp(
            c(
                "pg_identity_at_time_zone",
                "SELECT CAST(CAST('2020-01-01 00:00:00+00' AS TIMESTAMPTZ) AT TIME ZONE 'UTC' AS TEXT)",
                &[],
            ),
            Expect::Identity,
        ),
        exp(
            c(
                "pg_identity_array_subquery",
                "SELECT array_length(ARRAY(SELECT id FROM users), 1)",
                &[],
            ),
            Expect::Identity,
        ),
        // concat() of text columns and literals skips NULLs on both sides.
        Case {
            schema: Some(
                users_schema()
                    .with_column("users", "email", unisql::Column::text())
                    .with_column("users", "city", unisql::Column::text()),
            ),
            ..c(
                "concat_text_columns",
                "SELECT id, concat(name, '-', email, city), concat(email), concat(email, city) FROM users",
                &[],
            )
        },
        Case {
            schema: Some(users_schema()),
            expect: Expect::Refused("fn:concat"),
            ..c(
                "refuse_concat_numeric",
                "SELECT concat(name, id) FROM users",
                &[],
            )
        },
        // ---- a Schema removes the text-collation assumption from comparisons on non-text columns
        Case {
            schema: Some(users_schema()),
            params: vec![Param::Int(25)],
            ..c(
                "schema_numeric_column_needs_no_allowance",
                "SELECT id FROM users WHERE age > $1 AND id <> 3",
                &[],
            )
        },
        Case {
            schema: Some(users_schema()),
            ..c(
                "schema_numeric_between_and_alias",
                "SELECT u.id FROM users u WHERE u.age BETWEEN 25 AND 41 AND u.active = TRUE",
                &[A::BooleanAsInteger],
            )
        },
        // A stated bytewise collation keeps the cross-dialect comparison exact on the data; a locale
        // collation is a divergence that must be accepted by name.
        Case {
            schema: Some(users_schema().with_column(
                "users",
                "email",
                unisql::Column::text().with_collation("C"),
            )),
            params: vec![Param::Text("alice@example.com")],
            ..c(
                "schema_bytewise_collation_is_accepted",
                "SELECT id FROM users WHERE email = $1",
                &[A::TextCollation],
            )
        },
        exp(
            Case {
                schema: Some(users_schema().with_column(
                    "users",
                    "email",
                    unisql::Column::text().with_collation("en_US"),
                )),
                params: vec![Param::Text("alice@example.com")],
                ..c(
                    "schema_locale_collation_needs_its_allowance",
                    "SELECT id FROM users WHERE email = $1",
                    &[A::TextCollation],
                )
            },
            Expect::NeedsAllowance(A::SourceCollationNotBytewise),
        ),
        exp(
            Case {
                schema: Some(users_schema()),
                params: vec![Param::Text("b")],
                ..c(
                    "schema_text_column_still_conditional",
                    "SELECT id FROM users WHERE name > $1",
                    &[],
                )
            },
            Expect::NeedsAllowance(A::TextCollation),
        ),
        exp(
            Case {
                params: vec![Param::Int(25)],
                ..c(
                    "no_schema_unknown_column_is_conditional",
                    "SELECT id FROM users WHERE age > $1",
                    &[],
                )
            },
            Expect::NeedsAllowance(A::TextCollation),
        ),
        // ---- forms only PostgreSQL has: each refused by leaf elsewhere, round-tripped on PostgreSQL
        exp(
            c(
                "refuse_extract_century",
                "SELECT EXTRACT(CENTURY FROM now())",
                &[A::NowAsText],
            ),
            Expect::Refused("extract.century"),
        ),
        // ---- verified mappings (fixed timestamps; fields compared with PostgreSQL's on the engine)
        ord(c(
            "extract_fields",
            "SELECT id, CAST(EXTRACT(YEAR FROM at) AS INTEGER), CAST(EXTRACT(MONTH FROM at) AS INTEGER), CAST(EXTRACT(DAY FROM at) AS INTEGER), CAST(EXTRACT(HOUR FROM at) AS INTEGER), CAST(EXTRACT(MINUTE FROM at) AS INTEGER) FROM fixed_ts ORDER BY id",
            &[A::LenientCast, A::TimestampAsText, A::TextCollation],
        )),
        ord(c(
            "extract_epoch",
            "SELECT id, CAST(EXTRACT(EPOCH FROM at) AS BIGINT) FROM fixed_ts ORDER BY id",
            &[A::LenientCast, A::EpochWholeSeconds, A::TextCollation],
        )),
        c(
            "epoch_ms_of_clock",
            "SELECT CAST(EXTRACT(EPOCH FROM clock_timestamp()) * 1000 AS BIGINT) > 1700000000000 AND CAST(EXTRACT(EPOCH FROM clock_timestamp()) * 1000 AS BIGINT) < 4102444800000",
            &[A::LenientCast, A::ClockIsStatementStart],
        ),
        c(
            "to_timestamp_epoch",
            "SELECT CAST(EXTRACT(YEAR FROM to_timestamp(1592228730)) AS INTEGER), CAST(EXTRACT(HOUR FROM to_timestamp(1592228730)) AS INTEGER), CAST(EXTRACT(EPOCH FROM to_timestamp(1592228730)) AS BIGINT)",
            &[
                A::LenientCast,
                A::TimestampAsText,
                A::TimestampWholeSeconds,
                A::EpochWholeSeconds,
            ],
        ),
        ord(c(
            "date_trunc_fields",
            "SELECT id, CAST(EXTRACT(MINUTE FROM date_trunc('hour', at)) AS INTEGER), CAST(EXTRACT(HOUR FROM date_trunc('day', at)) AS INTEGER), CAST(EXTRACT(DAY FROM date_trunc('month', at)) AS INTEGER), CAST(EXTRACT(MONTH FROM date_trunc('year', at)) AS INTEGER), CAST(EXTRACT(EPOCH FROM date_trunc('minute', at)) AS BIGINT) FROM fixed_ts ORDER BY id",
            &[
                A::LenientCast,
                A::TimestampAsText,
                A::EpochWholeSeconds,
                A::TextCollation,
            ],
        )),
        ord(c(
            "cast_to_timestamp",
            "SELECT id, CAST(EXTRACT(EPOCH FROM CAST(at AS TIMESTAMP)) AS BIGINT) FROM fixed_ts ORDER BY id",
            &[
                A::LenientCast,
                A::TimestampAsText,
                A::EpochWholeSeconds,
                A::TextCollation,
            ],
        )),
        ord(c(
            "epoch_of_difference",
            "SELECT a.id, b.id, CAST(EXTRACT(EPOCH FROM (a.at - b.at)) AS BIGINT) FROM fixed_ts a JOIN fixed_ts b ON a.id < b.id ORDER BY a.id, b.id",
            &[A::LenientCast, A::EpochWholeSeconds, A::TextCollation],
        )),
        exp(
            c("refuse_age", "SELECT age(now(), now())", &[A::NowAsText]),
            Expect::Refused("fn:age"),
        ),
        ord(c(
            "to_char_fields",
            "SELECT id, to_char(at, 'YYYY-MM-DD HH24:MI:SS'), to_char(at, 'DD/MM/YYYY'), to_char(at, 'HH24:MI') FROM edge_ts ORDER BY id",
            &[A::TimestampAsText, A::TextCollation],
        )),
        exp(
            c(
                "refuse_to_char_day_name",
                "SELECT to_char(now(), 'Day')",
                &[A::NowAsText],
            ),
            Expect::Refused("fn:to_char.format"),
        ),
        ord(c(
            "date_part_fields",
            "SELECT id, CAST(date_part('year', at) AS INTEGER), CAST(date_part('dow', at) AS INTEGER), CAST(date_part('doy', at) AS INTEGER), CAST(date_part('week', at) AS INTEGER) FROM edge_ts ORDER BY id",
            &[A::LenientCast, A::TimestampAsText, A::TextCollation],
        )),
        exp(
            c(
                "refuse_date_part_dynamic",
                "SELECT date_part(city, now()) FROM users",
                &[A::NowAsText],
            ),
            Expect::Refused("fn:date_part"),
        ),
        ord(c(
            "date_trunc_week_quarter",
            "SELECT id, CAST(EXTRACT(EPOCH FROM date_trunc('week', at)) AS BIGINT), CAST(EXTRACT(EPOCH FROM date_trunc('quarter', at)) AS BIGINT) FROM edge_ts ORDER BY id",
            &[
                A::LenientCast,
                A::TimestampAsText,
                A::EpochWholeSeconds,
                A::TextCollation,
            ],
        )),
        exp(
            c(
                "refuse_date_trunc_decade",
                "SELECT date_trunc('decade', now())",
                &[A::NowAsText],
            ),
            Expect::Refused("fn:date_trunc.decade"),
        ),
        exp(
            c(
                "gen_random_uuid_v4",
                "SELECT CAST(gen_random_uuid() AS TEXT) FROM users",
                &[A::LenientCast],
            ),
            Expect::RandomUuidV4,
        ),
        ord(c(
            "extract_calendar_fields",
            "SELECT id, CAST(EXTRACT(DOW FROM at) AS INTEGER), CAST(EXTRACT(ISODOW FROM at) AS INTEGER), CAST(EXTRACT(DOY FROM at) AS INTEGER), CAST(EXTRACT(QUARTER FROM at) AS INTEGER), CAST(EXTRACT(WEEK FROM at) AS INTEGER) FROM edge_ts ORDER BY id",
            &[A::LenientCast, A::TimestampAsText, A::TextCollation],
        )),
        ord(c(
            "table_function_series_up",
            "SELECT g FROM generate_series(1, 5) AS g ORDER BY g",
            COLL,
        )),
        ord(c(
            "table_function_series_down_step",
            "SELECT g FROM generate_series(10, -4, -3) AS g ORDER BY g",
            COLL,
        )),
        ord(c(
            "table_function_series_empty",
            "SELECT count(*) AS n FROM generate_series(5, 1) AS g",
            &[],
        )),
        ord(c(
            "table_function_series_joined",
            "SELECT u.id, g FROM users u JOIN generate_series(1, 2) AS g ON g = u.id ORDER BY u.id",
            COLL,
        )),
        exp(
            c(
                "table_function_series_args_refused",
                "SELECT g FROM generate_series(1, 2 + 1) AS g",
                &[],
            ),
            Expect::Refused("table_function.generate_series.args"),
        ),
        exp(
            c(
                "table_function_series_alias_refused",
                "SELECT * FROM generate_series(1, 3)",
                &[],
            ),
            Expect::Refused("table_function.generate_series.alias"),
        ),
        exp(
            c(
                "pg_identity_table_function",
                "SELECT g FROM generate_series(1, 3) AS g ORDER BY g",
                &[],
            ),
            Expect::Identity,
        ),
        exp(
            c(
                "refuse_array_literal",
                "SELECT array_length(ARRAY[1, 2, 3], 1)",
                &[],
            ),
            Expect::Refused("array_literal"),
        ),
        exp(
            c(
                "refuse_current_user",
                "SELECT CAST(current_user AS TEXT)",
                &[A::LenientCast],
            ),
            Expect::Refused("fn:current_user"),
        ),
        exp(
            c(
                "pg_identity_extract",
                "SELECT CAST(EXTRACT(YEAR FROM CAST('2020-06-01 00:00:00+00' AS TIMESTAMPTZ)) AS INTEGER)",
                &[],
            ),
            Expect::Identity,
        ),
        exp(
            c(
                "pg_identity_array_literal",
                "SELECT array_length(ARRAY[1, 2, 3], 1)",
                &[],
            ),
            Expect::Identity,
        ),
        exp(
            c(
                "pg_identity_current_user",
                "SELECT CAST(current_user AS TEXT)",
                &[],
            ),
            Expect::Identity,
        ),
        // PostgreSQL has the form itself: it must read and write back unchanged in meaning.
        exp(
            Case {
                after: Some("SELECT * FROM kv ORDER BY 1"),
                ..c(
                    "pg_identity_data_modifying_cte",
                    "WITH s AS (INSERT INTO kv (key, value, n) VALUES ('w', 'z', 5) RETURNING key) UPDATE kv SET n = n + 1 WHERE key IN (SELECT key FROM s)",
                    &[],
                )
            },
            Expect::Identity,
        ),
        exp(
            c(
                "refuse_data_modifying_cte",
                "WITH s AS (INSERT INTO kv (key, value, n) VALUES ('w', 'z', 5) RETURNING key) SELECT key FROM s",
                &[],
            ),
            Expect::Refused("cte.data_modifying"),
        ),
        exp(
            c(
                "refuse_for_update",
                "SELECT id FROM users WHERE id = 1 FOR UPDATE",
                &[],
            ),
            Expect::Refused("row_lock"),
        ),
        exp(
            c("refuse_unmapped_fn", "SELECT md5(name) FROM users", &[]),
            Expect::Refused("fn:md5"),
        ),
        exp(
            c(
                "refuse_cast_uuid",
                "SELECT CAST(name AS UUID) FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("cast.to_uuid"),
        ),
        exp(
            c(
                "refuse_cast_regclass",
                "SELECT CAST(name AS REGCLASS) FROM users",
                &[A::LenientCast],
            ),
            Expect::Refused("cast.to_regclass"),
        ),
        // ---- reader: not in the IR (an error, never a pass-through)
        exp(
            c(
                "refuse_skip_locked",
                "SELECT id FROM users FOR UPDATE SKIP LOCKED",
                &[],
            ),
            Expect::Refused("row_lock"),
        ),
        exp(
            c(
                "refuse_for_share",
                "SELECT id FROM users WHERE id = 1 FOR SHARE",
                &[],
            ),
            Expect::Refused("row_lock.share"),
        ),
        exp(
            c("ir_json_path_op", "SELECT data #> '{o,k}' FROM docs", &[]),
            Expect::Refused("json_path"),
        ),
        c(
            "named_window",
            "SELECT id, sum(amount) OVER w, count(*) OVER w FROM orders WINDOW w AS (ORDER BY id)",
            COLL,
        ),
        exp(
            c(
                "ir_named_window_unused",
                "SELECT id FROM orders WINDOW w AS (ORDER BY id)",
                &[],
            ),
            Expect::NotInIr("named_window"),
        ),
        // ---- array parameters: `= ANY($1)` binds as JSON text on SQLite (ParamBinding::JsonArrayText)
        p(
            c(
                "any_int_array",
                "SELECT id FROM users WHERE id = ANY($1)",
                ARR,
            ),
            vec![Param::IntArray(vec![1, 3, 5, 9])],
        ),
        p(
            c(
                "all_ne_int_array",
                "SELECT id FROM users WHERE id <> ALL($1)",
                ARR,
            ),
            vec![Param::IntArray(vec![1, 3])],
        ),
        p(
            c(
                "any_text_array",
                "SELECT id FROM users WHERE city = ANY($1)",
                ARR,
            ),
            vec![Param::TextArray(vec!["Oslo", "Bergen"])],
        ),
        p(
            c(
                "any_cast_hint",
                "SELECT id FROM users WHERE id = ANY($1::int[])",
                ARR,
            ),
            vec![Param::IntArray(vec![2, 4])],
        ),
        p(
            c(
                "any_empty_array",
                "SELECT id FROM users WHERE id = ANY($1)",
                ARR,
            ),
            vec![Param::IntArray(vec![])],
        ),
        p(
            c(
                "all_ne_empty_array",
                "SELECT id FROM users WHERE id <> ALL($1)",
                ARR,
            ),
            vec![Param::IntArray(vec![])],
        ),
        p(
            c(
                "any_with_scalar",
                "SELECT id FROM users WHERE id = ANY($1) AND age > $2",
                &[A::ArrayNullSemantics, A::TextCollation],
            ),
            vec![Param::IntArray(vec![1, 3, 5]), Param::Int(26)],
        ),
        c(
            "any_array_literal",
            "SELECT id FROM users WHERE id = ANY(ARRAY[1, 2])",
            &[],
        ),
        p(
            exp(
                c("gate_array", "SELECT id FROM users WHERE id = ANY($1)", &[]),
                Expect::NeedsAllowance(A::ArrayNullSemantics),
            ),
            vec![Param::IntArray(vec![1])],
        ),
        p(
            exp(
                c(
                    "diverge_null_array",
                    "SELECT id FROM users WHERE NOT (id = ANY($1))",
                    ARR,
                ),
                Expect::Diverges,
            ),
            vec![Param::Null],
        ),
        exp(
            c("ir_any_lt", "SELECT id FROM users WHERE id < ANY($1)", ARR),
            Expect::NotInIr("any_operator"),
        ),
        // ---- milestone B: DISTINCT ON emulation
        ord(c(
            "distinct_on_basic",
            "SELECT DISTINCT ON (city) city, id, name FROM users WHERE city IS NOT NULL ORDER BY city, age DESC, id",
            COLL,
        )),
        ord(c(
            "distinct_on_orders",
            "SELECT DISTINCT ON (user_id) user_id, amount, id FROM orders ORDER BY user_id, amount DESC, id",
            COLL,
        )),
        ord(c(
            "distinct_on_limit",
            "SELECT DISTINCT ON (user_id) user_id, id FROM orders ORDER BY user_id, id LIMIT 2",
            COLL,
        )),
        exp(
            c(
                "distinct_on_star_refused",
                "SELECT DISTINCT ON (city) * FROM users ORDER BY city, id",
                COLL,
            ),
            Expect::Refused("distinct_on.star_projection"),
        ),
        // ---- window functions, FILTER, frames
        ord(c(
            "win_row_number",
            "SELECT id, row_number() OVER (ORDER BY id) FROM users",
            COLL,
        )),
        ord(c(
            "win_rank_partition",
            "SELECT id, rank() OVER (PARTITION BY city ORDER BY age) FROM users ORDER BY id",
            COLL,
        )),
        ord(c(
            "win_running_sum",
            "SELECT id, sum(amount) OVER (PARTITION BY user_id ORDER BY id ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) FROM orders ORDER BY id",
            COLL,
        )),
        ord(c(
            "win_lag_lead",
            "SELECT id, lag(amount) OVER (ORDER BY id), lead(amount, 2) OVER (ORDER BY id) FROM orders ORDER BY id",
            COLL,
        )),
        c(
            "agg_filter",
            "SELECT count(*) FILTER (WHERE status = 'paid'), count(*) FROM orders",
            &[],
        ),
        // ---- WITH RECURSIVE
        ord(c(
            "with_recursive",
            "WITH RECURSIVE t(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM t WHERE n < 5) SELECT n FROM t ORDER BY n",
            COLL,
        )),
        // ---- TRIM syntax forms
        c(
            "trim_simple",
            "SELECT trim(name), trim('  x  ') FROM users WHERE id = 1",
            &[],
        ),
        c(
            "trim_both_chars",
            "SELECT trim(both 'x' from 'xxhixx')",
            &[],
        ),
        c(
            "trim_leading",
            "SELECT trim(leading 'x' from 'xxhixx')",
            &[],
        ),
        c(
            "trim_trailing",
            "SELECT trim(trailing 'x' from 'xxhixx')",
            &[],
        ),
        exp(
            c(
                "gap_trim_leading_from",
                "SELECT trim(leading from '  hi')",
                &[],
            ),
            Expect::ParserGap,
        ),
        exp(
            c(
                "gap_trim_trailing_from",
                "SELECT trim(trailing from 'hi  ')",
                &[],
            ),
            Expect::ParserGap,
        ),
        // ---- JSON operators
        ord(c(
            "json_get_text",
            "SELECT id, data->>'a' FROM docs ORDER BY id",
            &[A::JsonScalarAffinity, A::TextCollation],
        )),
        ord(c(
            "json_get_text_number",
            "SELECT id, data->>'n' FROM docs ORDER BY id",
            &[A::JsonScalarAffinity, A::TextCollation],
        )),
        ord(c(
            "json_nested",
            "SELECT id, data->'o'->>'k' FROM docs ORDER BY id",
            &[
                A::JsonScalarAffinity,
                A::JsonRepresentationAsText,
                A::TextCollation,
            ],
        )),
        ord(c(
            "json_cast_int",
            "SELECT id, CAST(data->>'n' AS INTEGER) + 1 FROM docs ORDER BY id",
            &[A::JsonScalarAffinity, A::LenientCast, A::TextCollation],
        )),
        exp(
            c(
                "diverge_json_boolean",
                "SELECT data->>'t' FROM docs WHERE id = 1",
                &[A::JsonScalarAffinity],
            ),
            Expect::Diverges,
        ),
        exp(
            c("gate_json", "SELECT data->>'a' FROM docs", &[]),
            Expect::NeedsAllowance(A::JsonScalarAffinity),
        ),
        // ---- make_interval arithmetic
        p(
            c(
                "interval_secs",
                "SELECT id FROM events WHERE at > now() - make_interval(secs => $1)",
                &[A::NowAsText, A::TimestampArithmeticAsText],
            ),
            vec![Param::Real(60.0)],
        ),
        p(
            c(
                "interval_wide",
                "SELECT id FROM events WHERE at > now() - make_interval(secs => $1)",
                &[A::NowAsText, A::TimestampArithmeticAsText],
            ),
            vec![Param::Real(1000.0)],
        ),
        p(
            c(
                "interval_mins",
                "SELECT id FROM events WHERE at > now() - make_interval(mins => $1)",
                &[A::NowAsText, A::TimestampArithmeticAsText],
            ),
            vec![Param::Int(5)],
        ),
        // ---- INTERVAL literals: read as the same make_interval form
        c(
            "interval_literal_minute",
            "SELECT id FROM events WHERE at > now() - interval '1 minute'",
            &[A::NowAsText, A::TimestampArithmeticAsText],
        ),
        c(
            "interval_literal_minutes",
            "SELECT id FROM events WHERE at > now() - INTERVAL '5 minutes'",
            &[A::NowAsText, A::TimestampArithmeticAsText],
        ),
        c(
            "interval_literal_hours",
            "SELECT id FROM events WHERE at > now() - interval '2 hours'",
            &[A::NowAsText, A::TimestampArithmeticAsText],
        ),
        c(
            "interval_null",
            "SELECT id, (at - make_interval(secs => NULL)) IS NULL, (at + make_interval(weeks => NULL)) IS NULL, (at + make_interval(days => 1, hours => NULL)) IS NULL FROM fixed_ts",
            &[A::TimestampArithmeticAsText],
        ),
        c(
            "interval_literal_plus_days",
            "SELECT id FROM events WHERE at < now() + interval '7 days'",
            &[A::NowAsText, A::TimestampArithmeticAsText],
        ),
        c(
            "interval_literal_month",
            "SELECT id, CAST(EXTRACT(EPOCH FROM at + interval '1 month') AS BIGINT), CAST(EXTRACT(EPOCH FROM coalesce(at - interval '1 month', at)) AS BIGINT), CAST(EXTRACT(EPOCH FROM at + interval '2 months') AS BIGINT), CAST(EXTRACT(EPOCH FROM at - interval '1 month') AS BIGINT), CAST(EXTRACT(EPOCH FROM (at - interval '1 day')) AS BIGINT) FROM fixed_ts",
            &[
                A::TimestampArithmeticAsText,
                A::EpochWholeSeconds,
                A::LenientCast,
            ],
        ),
        c(
            "interval_years_months_days",
            "SELECT id, CAST(EXTRACT(EPOCH FROM at + make_interval(days => 1, months => 1, years => 1)) AS BIGINT), CAST(EXTRACT(EPOCH FROM coalesce(at - make_interval(years => 1, months => -11, hours => 1), at)) AS BIGINT), CAST(EXTRACT(EPOCH FROM at + make_interval(years => 4)) AS BIGINT) FROM fixed_ts",
            &[
                A::TimestampArithmeticAsText,
                A::EpochWholeSeconds,
                A::LenientCast,
            ],
        ),
        c(
            "interval_month_null",
            "SELECT id, (at + make_interval(months => NULL)) IS NULL, (at - make_interval(years => NULL, days => 1)) IS NULL, (at + make_interval(years => 1, months => NULL)) IS NULL FROM fixed_ts",
            &[A::TimestampArithmeticAsText],
        ),
        exp(
            c(
                "ir_interval_compound",
                "SELECT now() - interval '1 day 2 hours'",
                &[A::NowAsText, A::TimestampArithmeticAsText],
            ),
            Expect::NotInIr("interval"),
        ),
        exp(
            c(
                "gate_interval",
                "SELECT id FROM events WHERE at > now() - make_interval(secs => 5)",
                &[A::NowAsText],
            ),
            Expect::NeedsAllowance(A::TimestampArithmeticAsText),
        ),
        exp(
            c(
                "refuse_interval_positional",
                "SELECT make_interval(0, 0, 0, 1)",
                &[],
            ),
            Expect::Refused("fn:make_interval.standalone"),
        ),
        exp(
            c(
                "refuse_interval_standalone",
                "SELECT make_interval(secs => 5)",
                &[],
            ),
            Expect::Refused("named_arg"),
        ),
        // ---- loud refusals named in the corpus
        exp(
            c(
                "refuse_left_join_lateral",
                "SELECT u.id, top.amount FROM users u LEFT JOIN LATERAL (SELECT o.amount FROM orders o WHERE o.user_id = u.id ORDER BY o.amount DESC LIMIT 1) top ON true ORDER BY u.id",
                &[],
            ),
            Expect::Refused("lateral"),
        ),
        exp(
            c("refuse_temporal_arithmetic", "SELECT CURRENT_DATE - 1", &[]),
            Expect::Refused("temporal_arithmetic"),
        ),
        exp(
            c("refuse_current_schema", "SELECT current_schema()", &[]),
            Expect::Refused("fn:current_schema"),
        ),
        exp(
            c(
                "refuse_to_regclass",
                "SELECT to_regclass('users') IS NOT NULL",
                &[],
            ),
            Expect::Refused("fn:to_regclass"),
        ),
        exp(
            c(
                "refuse_sha256",
                "SELECT encode(sha256(convert_to(name, 'UTF8')), 'hex') FROM users",
                &[],
            ),
            Expect::Refused("fn:convert_to"),
        ),
        exp(
            c(
                "refuse_regexp_replace",
                "SELECT regexp_replace(name, 'a', 'b') FROM users",
                &[],
            ),
            Expect::Refused("fn:regexp_replace"),
        ),
    ]
}

#[test]
fn postgres_to_sqlite_differential() {
    let mut e = Engines::open(PG, LITE)
        .unwrap_or_else(|m| panic!("ENGINE UNAVAILABLE (test must not be skipped): {m}"));
    let (pgv, litev) = (e.pg_version(), e.sqlite_version());
    let cs = cases();
    let outcomes: Vec<_> = cs.iter().map(|c| run_case(&mut e, c)).collect();

    let mut log = String::new();
    writeln!(
        log,
        "postgres {pgv} -> sqlite {litev}; cases={}",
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
    let failed: Vec<_> = outcomes.iter().filter(|o| !o.passed).collect();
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
    let _ = std::fs::write(dir.join("DIFFERENTIAL-postgres-sqlite.txt"), &log);
    // The SQLite dialect module's matrix: how SQLite gives each construct, from PostgreSQL text.
    let v = litev.split_whitespace().next().unwrap_or("").to_string();
    let _ = std::fs::write(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../unisql-dialect-sqlite/matrix-sqlite-from-postgres.tsv"),
        unisql_differential::matrix_tsv(&outcomes, "sqlite", &v, "postgres", &[]),
    );
    println!("{log}");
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

/// Round trip for the one lifted codec position: the same instant is stored by the source as written
/// and by the translated insert as integer unix seconds. The stored column is read back with each
/// engine's own spelling, because the storage differs by design.
#[test]
fn epoch_codec_insert_round_trips() {
    let mut e = Engines::open(PG, LITE)
        .unwrap_or_else(|m| panic!("ENGINE UNAVAILABLE (test must not be skipped): {m}"));
    let sql = "INSERT INTO epoch_tok (id, expires_at) VALUES ($1, $2)";
    let opts = unisql::Options::default().with_codec(
        "epoch_tok",
        "expires_at",
        unisql::Codec::EpochSeconds,
    );
    let t = unisql::translate(sql, "postgres", "sqlite", &opts).unwrap();
    assert_eq!(t.param_bindings[1], unisql::ParamBinding::EpochSeconds);
    let params = [Param::Int(3), Param::EpochSeconds(1_893_456_000)];
    let pg = e
        .run_pg(
            sql,
            &params,
            Some("SELECT id, CAST(extract(epoch FROM expires_at) AS bigint) FROM epoch_tok ORDER BY id"),
        )
        .unwrap();
    let lite = e
        .run_sqlite(
            &t.sql,
            &params,
            Some("SELECT id, expires_at FROM epoch_tok ORDER BY id"),
        )
        .unwrap();
    assert_eq!(pg.1.len(), 3);
    assert!(
        rows_equal(&pg.1, &lite.1, true),
        "{:?} vs {:?}",
        pg.1,
        lite.1
    );
}

#[test]
fn epoch_codec_update_round_trips() {
    let mut e = Engines::open(PG, LITE)
        .unwrap_or_else(|m| panic!("ENGINE UNAVAILABLE (test must not be skipped): {m}"));
    let sql = "UPDATE epoch_tok SET expires_at = $1 WHERE id = $2";
    let opts = unisql::Options::default().with_codec(
        "epoch_tok",
        "expires_at",
        unisql::Codec::EpochSeconds,
    );
    let t = unisql::translate(sql, "postgres", "sqlite", &opts).unwrap();
    assert_eq!(t.param_bindings[0], unisql::ParamBinding::EpochSeconds);
    let params = [Param::EpochSeconds(1_893_456_000), Param::Int(2)];
    let pg = e
        .run_pg(
            sql,
            &params,
            Some("SELECT id, CAST(extract(epoch FROM expires_at) AS bigint) FROM epoch_tok ORDER BY id"),
        )
        .unwrap();
    let lite = e
        .run_sqlite(
            &t.sql,
            &params,
            Some("SELECT id, expires_at FROM epoch_tok ORDER BY id"),
        )
        .unwrap();
    assert_eq!(pg.1.len(), 2);
    assert!(
        rows_equal(&pg.1, &lite.1, true),
        "{:?} vs {:?}",
        pg.1,
        lite.1
    );
}

#[test]
fn epoch_codec_comparison_round_trips() {
    let mut e = Engines::open(PG, LITE)
        .unwrap_or_else(|m| panic!("ENGINE UNAVAILABLE (test must not be skipped): {m}"));
    let mut opts = unisql::Options::default().with_codec(
        "epoch_tok",
        "expires_at",
        unisql::Codec::EpochSeconds,
    );
    opts.allow.insert(A::TextCollation);
    // Strictly below, and at, the stored instant of row 2: `<` keeps it, `<=` removes it.
    for (op, left) in [("<", 2), ("<=", 1)] {
        let sql = format!("DELETE FROM epoch_tok WHERE expires_at {op} $1");
        let t = unisql::translate(&sql, "postgres", "sqlite", &opts).unwrap();
        let params = [Param::EpochSeconds(946_684_800)];
        let pg = e
            .run_pg(&sql, &params, Some("SELECT id FROM epoch_tok ORDER BY id"))
            .unwrap();
        let lite = e
            .run_sqlite(
                &t.sql,
                &params,
                Some("SELECT id FROM epoch_tok ORDER BY id"),
            )
            .unwrap();
        assert_eq!(pg.1.len(), left, "{op}");
        assert!(
            rows_equal(&pg.1, &lite.1, true),
            "{:?} vs {:?}",
            pg.1,
            lite.1
        );
    }
}

#[test]
fn epoch_codec_select_round_trips() {
    let mut e = Engines::open(PG, LITE)
        .unwrap_or_else(|m| panic!("ENGINE UNAVAILABLE (test must not be skipped): {m}"));
    let mut opts = unisql::Options::default().with_codec(
        "epoch_tok",
        "expires_at",
        unisql::Codec::EpochSeconds,
    );
    opts.allow.insert(A::TextCollation);
    // Row 2 is stored at the bound instant and row 1 after it.
    for (op, found) in [("<", 0), ("<=", 1), (">", 1)] {
        let sql = format!("SELECT id FROM epoch_tok WHERE expires_at {op} $1");
        let t = unisql::translate(&sql, "postgres", "sqlite", &opts).unwrap();
        assert_eq!(t.param_bindings, [unisql::ParamBinding::EpochSeconds]);
        let params = [Param::EpochSeconds(946_684_800)];
        let pg = e.run_pg(&sql, &params, None).unwrap();
        let lite = e.run_sqlite(&t.sql, &params, None).unwrap();
        assert_eq!(pg.0.len(), found, "{op}");
        assert!(
            rows_equal(&pg.0, &lite.0, false),
            "{:?} vs {:?}",
            pg.0,
            lite.0
        );
    }
}

#[test]
fn epoch_codec_now_comparison_round_trips() {
    let mut e = Engines::open(PG, LITE)
        .unwrap_or_else(|m| panic!("ENGINE UNAVAILABLE (test must not be skipped): {m}"));
    let mut opts = unisql::Options::default().with_codec(
        "epoch_tok",
        "expires_at",
        unisql::Codec::EpochSeconds,
    );
    opts.allow.insert(A::TextCollation);
    opts.allow.insert(A::EpochNowIsStatementStart);
    // Row 1 expires in 2099 and row 2 expired in 2000.
    for (op, id) in [(">", 1), ("<=", 2)] {
        let sql = format!("SELECT id FROM epoch_tok WHERE expires_at {op} now()");
        let t = unisql::translate(&sql, "postgres", "sqlite", &opts).unwrap();
        let pg = e.run_pg(&sql, &[], None).unwrap();
        let lite = e.run_sqlite(&t.sql, &[], None).unwrap();
        let want = e.run_pg(&format!("SELECT {id}"), &[], None).unwrap();
        assert!(rows_equal(&want.0, &pg.0, false), "{op}: {:?}", pg.0);
        assert!(
            rows_equal(&pg.0, &lite.0, false),
            "{:?} vs {:?}",
            pg.0,
            lite.0
        );
    }
}

#[test]
fn epoch_codec_selected_column_round_trips() {
    let mut e = Engines::open(PG, LITE)
        .unwrap_or_else(|m| panic!("ENGINE UNAVAILABLE (test must not be skipped): {m}"));
    let opts = unisql::Options::default().with_codec(
        "epoch_tok",
        "expires_at",
        unisql::Codec::EpochSeconds,
    );
    let sql = "SELECT id, expires_at FROM epoch_tok";
    let t = unisql::translate(sql, "postgres", "sqlite", &opts).unwrap();
    assert_eq!(t.epoch_columns, [1]);
    // PostgreSQL returns the timestamp; its epoch is what SQLite must hold in the reported column.
    let pg = e
        .run_pg(
            "SELECT id, CAST(extract(epoch FROM expires_at) AS bigint) FROM epoch_tok",
            &[],
            None,
        )
        .unwrap();
    let lite = e.run_sqlite(&t.sql, &[], None).unwrap();
    assert_eq!(pg.0.len(), 2);
    assert!(
        rows_equal(&pg.0, &lite.0, false),
        "{:?} vs {:?}",
        pg.0,
        lite.0
    );
}

/// A JSON document written through the codec and selected back is the same document, though the
/// target keeps the text as given where PostgreSQL's `jsonb` normalises it.
#[test]
fn json_codec_round_trips() {
    let mut e = Engines::open(PG, LITE)
        .unwrap_or_else(|m| panic!("ENGINE UNAVAILABLE (test must not be skipped): {m}"));
    let mut opts =
        unisql::Options::default().with_codec("json_tok", "body", unisql::Codec::JsonText);
    opts.allow = unisql::Allowance::ALL.iter().copied().collect();
    let doc = r#"{ "z": 1, "a": [true, null, "x"] }"#;
    let write = "INSERT INTO json_tok (id, body) VALUES ($1, $2)";
    let read = "SELECT id, body FROM json_tok";
    let w = unisql::translate(write, "postgres", "sqlite", &opts).unwrap();
    assert_eq!(w.param_bindings[1], unisql::ParamBinding::JsonText);
    let r = unisql::translate(read, "postgres", "sqlite", &opts).unwrap();
    assert_eq!(r.json_columns, [1]);
    let params = [Param::Int(1), Param::Json(doc.to_string())];
    let pg = e
        .run_pg(
            write,
            &params,
            Some("SELECT id, CAST(body AS text) FROM json_tok"),
        )
        .unwrap();
    let got = e.run_sqlite(&w.sql, &params, Some(&r.sql)).unwrap();
    let parse = |rows: &[Vec<Cell>]| match &rows[0][1] {
        Cell::Text(t) => serde_json::from_str::<serde_json::Value>(t).unwrap(),
        other => panic!("not text: {other:?}"),
    };
    assert_eq!(parse(&pg.1), parse(&got.1));
}
