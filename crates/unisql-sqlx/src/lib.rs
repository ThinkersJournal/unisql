// SPDX-License-Identifier: MIT OR Apache-2.0
//! Run a UniSQL translation through sqlx: SQLite here, PostgreSQL in [`postgres`].

pub mod postgres;

use std::fmt;

use sqlx::AssertSqlSafe;
use sqlx::query::Query;
use sqlx::sqlite::{Sqlite, SqliteArguments};
use unisql::{Options, ParamBinding, Translation};

/// One value for a source parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    IntArray(Vec<i64>),
    TextArray(Vec<String>),
    /// A timestamp as whole unix seconds, for a parameter of an epoch-coded column.
    EpochSeconds(i64),
    /// A JSON document, for a parameter of a JSON-text-coded column.
    Json(serde_json::Value),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindError {
    /// The statement has `expected` source parameters and `given` values were passed.
    Count { expected: usize, given: usize },
    /// The value for `$param` does not fit the binding the translation asks for.
    Mismatch { param: usize, binding: ParamBinding },
}

impl fmt::Display for BindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BindError::Count { expected, given } => {
                write!(
                    f,
                    "statement takes {expected} parameters, {given} values given"
                )
            }
            BindError::Mismatch { param, binding } => write!(
                f,
                "value for ${param} does not fit its binding `{}`",
                binding.name()
            ),
        }
    }
}

impl std::error::Error for BindError {}

/// A statement translated for SQLite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement(Translation);

/// Translate one statement written in `source` for SQLite.
pub fn translate(sql: &str, source: &str, opts: &Options) -> Result<Statement, unisql::Error> {
    unisql::translate(sql, source, "sqlite", opts).map(Statement)
}

impl Statement {
    /// The translated text, the report and the parameter data.
    pub fn translation(&self) -> &Translation {
        &self.0
    }

    /// Result columns (0-based) that hold integer unix seconds.
    pub fn epoch_columns(&self) -> &[usize] {
        &self.0.epoch_columns
    }

    /// Result columns (0-based) that hold JSON text for the caller to parse.
    pub fn json_columns(&self) -> &[usize] {
        &self.0.json_columns
    }

    /// A sqlx query with `values` bound; `values[0]` is `$1`. The SQLite text uses numbered
    /// placeholders, so source order is bind order even when the text reorders or repeats them.
    pub fn query(
        &self,
        values: Vec<Value>,
    ) -> Result<Query<'static, Sqlite, SqliteArguments>, BindError> {
        let bindings = &self.0.param_bindings;
        if values.len() != bindings.len() {
            return Err(BindError::Count {
                expected: bindings.len(),
                given: values.len(),
            });
        }
        let mut q = sqlx::query(AssertSqlSafe(self.0.sql.clone()));
        for (i, (value, &binding)) in values.into_iter().zip(bindings).enumerate() {
            let mismatch = BindError::Mismatch {
                param: i + 1,
                binding,
            };
            q = match (binding, value) {
                (_, Value::Null) => q.bind(None::<i64>),
                (ParamBinding::Scalar, Value::Bool(v)) => q.bind(v),
                (ParamBinding::Scalar, Value::Int(v)) => q.bind(v),
                (ParamBinding::Scalar, Value::Float(v)) => q.bind(v),
                (ParamBinding::Scalar, Value::Text(v)) => q.bind(v),
                (ParamBinding::Scalar, Value::Bytes(v)) => q.bind(v),
                (ParamBinding::EpochSeconds, Value::EpochSeconds(v)) => q.bind(v),
                (ParamBinding::JsonText, Value::Json(v)) => q.bind(v.to_string()),
                (ParamBinding::JsonArrayText, Value::IntArray(v)) => {
                    q.bind(serde_json::Value::from(v).to_string())
                }
                (ParamBinding::JsonArrayText, Value::TextArray(v)) => {
                    q.bind(serde_json::Value::from(v).to_string())
                }
                _ => return Err(mismatch),
            };
        }
        Ok(q)
    }
}
