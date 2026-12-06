// SPDX-License-Identifier: MIT OR Apache-2.0
//! `unisql-sqlx` against a real PostgreSQL (`UNISQL_PG_SQLX_URL`, a URL); fails loudly if unreachable.

use sqlx::{Connection, PgConnection, Row};
use unisql::Options;
use unisql_sqlx::{Value, postgres::translate};

#[tokio::test]
async fn values_and_untyped_nulls_bind() {
    let url = std::env::var("UNISQL_PG_SQLX_URL")
        .unwrap_or_else(|_| "postgres://postgres:unisql@127.0.0.1:55432/postgres".into());
    let mut c = PgConnection::connect(&url).await.unwrap();
    sqlx::query("CREATE TEMP TABLE sx (id int4, name text)")
        .execute(&mut c)
        .await
        .unwrap();
    let insert = translate(
        "INSERT INTO sx (id, name) VALUES ($1, $2)",
        "postgres",
        &Options::default(),
    )
    .unwrap();
    // The same text with a NULL and then a value at each position, in both orders.
    for values in [
        vec![Value::Int(1), Value::Null],
        vec![Value::Null, Value::Text("b".into())],
        vec![Value::Int(3), Value::Text("c".into())],
    ] {
        insert.query(values).unwrap().execute(&mut c).await.unwrap();
    }
    let select = translate(
        "SELECT name FROM sx WHERE id = $1",
        "postgres",
        &Options::default(),
    )
    .unwrap();
    let row = select
        .query(vec![Value::Int(3)])
        .unwrap()
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(row.get::<String, _>(0), "c");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM sx")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(n, 3);
}
