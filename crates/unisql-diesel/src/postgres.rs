// SPDX-License-Identifier: MIT OR Apache-2.0
//! PostgreSQL as the target. This builds the query only: Diesel's `postgres_backend` feature
//! is pure Rust, so no C client library is linked. Run the result on any Diesel connection for
//! PostgreSQL (for example `diesel-async`).

use diesel::pg::{Pg, PgMetadataLookup, PgTypeMetadata};
use diesel::query_builder::{BoxedSqlQuery, SqlQuery};
use diesel::serialize::{self, IsNull, Output, ToSql};
use diesel::sql_types::{Array, BigInt, Binary, Bool, Double, HasSqlType, Text};
use unisql::{Options, ParamBinding, Translation};

use crate::{BindError, Value};

/// A Diesel query with every value bound.
pub type Query = BoxedSqlQuery<'static, Pg, SqlQuery>;

/// The type of a `NULL` with no declared type (OID 0), so the server takes the type from where the
/// parameter is used.
#[derive(Clone, Copy, Debug, diesel::sql_types::SqlType)]
struct Untyped;

impl HasSqlType<Untyped> for Pg {
    fn metadata(_: &mut (dyn PgMetadataLookup + 'static)) -> PgTypeMetadata {
        PgTypeMetadata::new(0, 0)
    }
}

#[derive(Debug)]
struct Null;

impl ToSql<Untyped, Pg> for Null {
    fn to_sql<'b>(&'b self, _: &mut Output<'b, '_, Pg>) -> serialize::Result {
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

    /// A Diesel query with `values` bound; `values[0]` is source parameter 1.
    pub fn query(&self, values: Vec<Value>) -> Result<Query, BindError> {
        let bindings = &self.0.param_bindings;
        if values.len() != bindings.len() {
            return Err(BindError::Count {
                expected: bindings.len(),
                given: values.len(),
            });
        }
        let mut q = diesel::sql_query(self.0.sql.clone()).into_boxed::<Pg>();
        for (i, (value, &binding)) in values.into_iter().zip(bindings).enumerate() {
            q = match (binding, value) {
                (_, Value::Null) => q.bind::<Untyped, _>(Null),
                (ParamBinding::Scalar, Value::Bool(v)) => q.bind::<Bool, _>(v),
                (ParamBinding::Scalar, Value::Int(v)) => q.bind::<BigInt, _>(v),
                (ParamBinding::Scalar, Value::Float(v)) => q.bind::<Double, _>(v),
                (ParamBinding::Scalar, Value::Text(v)) => q.bind::<Text, _>(v),
                (ParamBinding::Scalar, Value::Bytes(v)) => q.bind::<Binary, _>(v),
                (ParamBinding::NativeArray, Value::IntArray(v)) => q.bind::<Array<BigInt>, _>(v),
                (ParamBinding::NativeArray, Value::TextArray(v)) => q.bind::<Array<Text>, _>(v),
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
