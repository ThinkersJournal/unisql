// SPDX-License-Identifier: MIT OR Apache-2.0
//! PostgreSQL as the target.

use sqlx::AssertSqlSafe;
use sqlx::encode::{Encode, IsNull};
use sqlx::error::BoxDynError;
use sqlx::postgres::types::Oid;
use sqlx::postgres::{PgArgumentBuffer, PgArguments, PgTypeInfo, Postgres};
use sqlx::query::Query;
use sqlx::types::Type;
use unisql::{Options, ParamBinding, Translation};

use crate::{BindError, Value};

/// A `NULL` with no declared type, so the server takes the type from where the parameter is used.
struct Null;

impl Type<Postgres> for Null {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_oid(Oid(0))
    }
}

impl Encode<'_, Postgres> for Null {
    fn encode_by_ref(&self, _: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        Ok(IsNull::Yes)
    }
}

/// A statement translated for PostgreSQL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement(Translation);

/// Translate one statement written in `source` for PostgreSQL.
pub fn translate(sql: &str, source: &str, opts: &Options) -> Result<Statement, unisql::Error> {
    unisql::translate(sql, source, "postgres", opts).map(Statement)
}

impl Statement {
    /// The translated text, the report and the parameter data.
    pub fn translation(&self) -> &Translation {
        &self.0
    }

    /// A sqlx query with `values` bound; `values[0]` is source parameter 1. The query is not kept in
    /// sqlx's statement cache: the cache is keyed by text, and the types of a `NULL` and of a value
    /// at the same position differ.
    pub fn query(
        &self,
        values: Vec<Value>,
    ) -> Result<Query<'static, Postgres, PgArguments>, BindError> {
        let bindings = &self.0.param_bindings;
        if values.len() != bindings.len() {
            return Err(BindError::Count {
                expected: bindings.len(),
                given: values.len(),
            });
        }
        let mut q = sqlx::query(AssertSqlSafe(self.0.sql.clone())).persistent(false);
        for (i, (value, &binding)) in values.into_iter().zip(bindings).enumerate() {
            q = match (binding, value) {
                (_, Value::Null) => q.bind(Null),
                (ParamBinding::Scalar, Value::Bool(v)) => q.bind(v),
                (ParamBinding::Scalar, Value::Int(v)) => q.bind(v),
                (ParamBinding::Scalar, Value::Float(v)) => q.bind(v),
                (ParamBinding::Scalar, Value::Text(v)) => q.bind(v),
                (ParamBinding::Scalar, Value::Bytes(v)) => q.bind(v),
                (ParamBinding::NativeArray, Value::IntArray(v)) => q.bind(v),
                (ParamBinding::NativeArray, Value::TextArray(v)) => q.bind(v),
                _ => {
                    return Err(BindError::Mismatch {
                        param: i + 1,
                        binding,
                    });
                }
            };
        }
        Ok(q)
    }
}
