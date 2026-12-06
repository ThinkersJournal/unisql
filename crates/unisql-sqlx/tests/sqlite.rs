// SPDX-License-Identifier: MIT OR Apache-2.0
//! Against a real in-memory SQLite.

use sqlx::{Connection, Row, SqliteConnection};
use unisql::{Codec, Options, ParamBinding};
use unisql_sqlx::{BindError, Value, translate};

async fn db() -> SqliteConnection {
    let mut c = SqliteConnection::connect("sqlite::memory:").await.unwrap();
    for sql in [
        "CREATE TABLE t (id INTEGER, n INTEGER)",
        "INSERT INTO t VALUES (1, 10), (2, 20), (3, 30)",
    ] {
        sqlx::query(sql).execute(&mut c).await.unwrap();
    }
    c
}

#[tokio::test]
async fn values_are_taken_in_source_order() {
    let s = translate(
        "SELECT id FROM t WHERE n = $2 AND id = $1",
        "postgres",
        &Options::default(),
    )
    .unwrap();
    let rows = s
        .query(vec![Value::Int(2), Value::Int(20)])
        .unwrap()
        .fetch_all(&mut db().await)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get::<i64, _>(0), 2);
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

#[tokio::test]
async fn an_epoch_column_is_bound_and_read_as_seconds() {
    let opts = Options::default().with_codec("e", "at", Codec::EpochSeconds);
    let mut c = db().await;
    sqlx::query("CREATE TABLE e (at INTEGER)")
        .execute(&mut c)
        .await
        .unwrap();
    let insert = translate("INSERT INTO e (at) VALUES ($1)", "postgres", &opts).unwrap();
    // A plain integer is not accepted where the translation asks for epoch seconds.
    assert!(insert.query(vec![Value::Int(5)]).is_err());
    insert
        .query(vec![Value::EpochSeconds(1_700_000_000)])
        .unwrap()
        .execute(&mut c)
        .await
        .unwrap();
    let select = translate("SELECT at FROM e", "postgres", &opts).unwrap();
    assert_eq!(select.epoch_columns(), [0]);
    let row = select
        .query(vec![])
        .unwrap()
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(row.get::<i64, _>(0), 1_700_000_000);
}

#[tokio::test]
async fn a_json_column_is_bound_and_read_as_text() {
    let opts = Options::default().with_codec("docs", "data", Codec::JsonText);
    let mut c = db().await;
    sqlx::query("CREATE TABLE docs (data TEXT)")
        .execute(&mut c)
        .await
        .unwrap();
    let insert = translate("INSERT INTO docs (data) VALUES ($1)", "postgres", &opts).unwrap();
    // Unchecked text is not accepted where the translation asks for a JSON document.
    assert!(insert.query(vec![Value::Text("{".into())]).is_err());
    let doc = serde_json::json!({"a": [1, 2]});
    insert
        .query(vec![Value::Json(doc.clone())])
        .unwrap()
        .execute(&mut c)
        .await
        .unwrap();
    let select = translate("SELECT data FROM docs", "postgres", &opts).unwrap();
    assert_eq!(select.json_columns(), [0]);
    let row = select
        .query(vec![])
        .unwrap()
        .fetch_one(&mut c)
        .await
        .unwrap();
    let read: serde_json::Value = serde_json::from_str(&row.get::<String, _>(0)).unwrap();
    assert_eq!(read, doc);
}
