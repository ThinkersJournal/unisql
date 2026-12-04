// SPDX-License-Identifier: MIT OR Apache-2.0
//! Against a real in-memory SQLite.

use diesel::sql_types::{BigInt, Text};
use diesel::{Connection, QueryableByName, RunQueryDsl, SqliteConnection};
use unisql::{Codec, Options, ParamBinding};
use unisql_diesel::{BindError, Value, translate};

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = BigInt)]
    id: i64,
}

#[derive(QueryableByName)]
struct At {
    #[diesel(sql_type = BigInt)]
    at: i64,
}

#[derive(QueryableByName)]
struct Data {
    #[diesel(sql_type = Text)]
    data: String,
}

fn db(setup: &[&str]) -> SqliteConnection {
    let mut c = SqliteConnection::establish(":memory:").unwrap();
    for sql in setup {
        diesel::sql_query(*sql).execute(&mut c).unwrap();
    }
    c
}

#[test]
fn values_are_taken_in_source_order() {
    let mut c = db(&[
        "CREATE TABLE t (id INTEGER, n INTEGER)",
        "INSERT INTO t VALUES (1, 10), (2, 20), (3, 30)",
    ]);
    let s = translate(
        "SELECT id FROM t WHERE n = $2 AND id = $1",
        "postgres",
        &Options::default(),
    )
    .unwrap();
    let rows: Vec<Id> = s
        .query(vec![Value::Int(2), Value::Int(20)])
        .unwrap()
        .load(&mut c)
        .unwrap();
    assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [2]);
}

#[test]
fn wrong_count_and_wrong_shape_are_refused() {
    let s = translate(
        "SELECT id FROM t WHERE id = $1",
        "postgres",
        &Options::default(),
    )
    .unwrap();
    assert_eq!(
        s.query(vec![]).err(),
        Some(BindError::Count {
            expected: 1,
            given: 0
        })
    );
    for v in [Value::EpochSeconds(1), Value::IntArray(vec![1])] {
        assert_eq!(
            s.query(vec![v]).err(),
            Some(BindError::Mismatch {
                param: 1,
                binding: ParamBinding::Scalar
            })
        );
    }
}

#[test]
fn an_epoch_column_is_bound_and_read_as_seconds() {
    let opts = Options::default().with_codec("e", "at", Codec::EpochSeconds);
    let mut c = db(&["CREATE TABLE e (at INTEGER)"]);
    let insert = translate("INSERT INTO e (at) VALUES ($1)", "postgres", &opts).unwrap();
    // A plain integer is not accepted where the translation asks for epoch seconds.
    assert!(insert.query(vec![Value::Int(5)]).is_err());
    insert
        .query(vec![Value::EpochSeconds(1_700_000_000)])
        .unwrap()
        .execute(&mut c)
        .unwrap();
    let select = translate("SELECT at FROM e", "postgres", &opts).unwrap();
    assert_eq!(select.epoch_columns(), [0]);
    let rows: Vec<At> = select.query(vec![]).unwrap().load(&mut c).unwrap();
    assert_eq!(rows[0].at, 1_700_000_000);
}

#[test]
fn a_json_column_is_bound_and_read_as_text() {
    let opts = Options::default().with_codec("docs", "data", Codec::JsonText);
    let mut c = db(&["CREATE TABLE docs (data TEXT)"]);
    let insert = translate("INSERT INTO docs (data) VALUES ($1)", "postgres", &opts).unwrap();
    // Unchecked text is not accepted where the translation asks for a JSON document.
    assert!(insert.query(vec![Value::Text("{".into())]).is_err());
    let doc = serde_json::json!({"a": [1, 2]});
    insert
        .query(vec![Value::Json(doc.clone())])
        .unwrap()
        .execute(&mut c)
        .unwrap();
    let select = translate("SELECT data FROM docs", "postgres", &opts).unwrap();
    assert_eq!(select.json_columns(), [0]);
    let rows: Vec<Data> = select.query(vec![]).unwrap().load(&mut c).unwrap();
    let read: serde_json::Value = serde_json::from_str(&rows[0].data).unwrap();
    assert_eq!(read, doc);
}
