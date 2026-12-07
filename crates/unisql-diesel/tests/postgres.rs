// SPDX-License-Identifier: MIT OR Apache-2.0
//! The PostgreSQL target builds the query without a connection: the text and the bound values
//! are read back through `debug_query`.

use diesel::debug_query;
use diesel::pg::Pg;
use unisql::Options;
use unisql_diesel::postgres::translate;
use unisql_diesel::{BindError, Value};

fn shown(sql: &str, values: Vec<Value>) -> String {
    let st = translate(sql, "postgres", &Options::default()).unwrap();
    format!("{}", debug_query::<Pg, _>(&st.query(values).unwrap()))
}

#[test]
fn values_are_bound_in_source_order() {
    let out = shown(
        "SELECT $2, $1, $2",
        vec![Value::Int(7), Value::Text("x".into())],
    );
    assert!(out.contains("SELECT $2, $1, $2"), "{out}");
    assert!(out.contains("7") && out.contains("\"x\""), "{out}");
}

#[test]
fn scalars_and_arrays_bind() {
    let out = shown(
        "SELECT * FROM t WHERE a = $1 AND b = ANY($2) AND c = ANY($3)",
        vec![
            Value::Bool(true),
            Value::IntArray(vec![1, 2]),
            Value::TextArray(vec!["a".into()]),
        ],
    );
    assert!(out.contains("true") && out.contains("[1, 2]"), "{out}");
}

#[test]
fn null_binds_untyped() {
    let out = shown("SELECT $1", vec![Value::Null]);
    assert!(out.contains("Null") || out.contains("NULL"), "{out}");
}

#[test]
fn wrong_count_and_wrong_kind_are_refused() {
    let st = translate("SELECT $1", "postgres", &Options::default()).unwrap();
    assert_eq!(
        st.query(vec![]).err(),
        Some(BindError::Count {
            expected: 1,
            given: 0
        })
    );
    assert!(matches!(
        st.query(vec![Value::EpochSeconds(1)]),
        Err(BindError::Mismatch { param: 1, .. })
    ));
}
