// SPDX-License-Identifier: MIT OR Apache-2.0
//! A SQLite `STRICT` or MySQL / MariaDB table written for PostgreSQL. Justified by `unisql-differential`,
//! `tests/create_table.rs`.

use unisql_core::Target;
use unisql_core::ast::*;
use unisql_core::report::{Allowance, Tier};
use unisql_core::target::Ctx;

use super::{Postgres, R};

pub(super) fn create_table(p: &Postgres, t: &CreateTable, ctx: &mut Ctx) -> R<String> {
    let (reason, allowance) = match ctx.source {
        "sqlite" => (
            "values are converted by PostgreSQL's rules, not a STRICT table's",
            Allowance::StrictTableCoercionsDiffer,
        ),
        "mysql" | "mariadb" => (
            "values are converted by PostgreSQL's rules, not the source's",
            Allowance::MysqlColumnCoercionsDiffer,
        ),
        _ => {
            return Err(ctx.refuse(
                "create_table",
                "no verified CREATE TABLE translation from this source",
                &[],
            ));
        }
    };
    ctx.note("create_table", Tier::Conditional, reason, Some(allowance))?;
    let mut parts = Vec::new();
    for c in &t.columns {
        let ty = match &c.ty {
            SqlType::SmallInt => "smallint".to_string(),
            SqlType::Integer => "integer".to_string(),
            SqlType::BigInt => "bigint".to_string(),
            SqlType::Double => "double precision".to_string(),
            SqlType::Text => "text COLLATE \"C\"".to_string(),
            SqlType::Varchar(Some(n)) => format!("varchar({n}) COLLATE \"C\""),
            SqlType::Numeric {
                precision: Some(p),
                scale: Some(s),
            } => format!("numeric({p}, {s})"),
            SqlType::Bytes => "bytea".to_string(),
            SqlType::Date => "date".to_string(),
            _ => unreachable!("the MySQL and SQLite readers keep only these"),
        };
        let mut def = format!("{} {ty}", p.quote_ident(&c.name));
        if c.not_null {
            def.push_str(" NOT NULL");
        }
        let bound = c
            .max_bytes
            .map(|n| format!(" CHECK (octet_length({}) <= {n})", p.quote_ident(&c.name)));
        if let Some(d) = &c.default {
            let value = match (d, &c.ty) {
                (Literal::Null, _) => "NULL".to_string(),
                (Literal::Number(n), SqlType::SmallInt | SqlType::Integer | SqlType::BigInt)
                    if n.parse::<i64>().is_ok() =>
                {
                    n.clone()
                }
                (Literal::Number(n), SqlType::Double | SqlType::Numeric { .. }) => n.clone(),
                (Literal::String(s), SqlType::Text | SqlType::Varchar(_)) => p.string_literal(s),
                _ => {
                    return Err(ctx.refuse(
                        "create_table.default",
                        "the default's kind does not match the column type",
                        &[],
                    ));
                }
            };
            def.push_str(&format!(" DEFAULT {value}"));
        }
        def.push_str(bound.as_deref().unwrap_or_default());
        parts.push(def);
    }
    let list = |cols: &[String]| {
        cols.iter()
            .map(|c| p.quote_ident(c))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !t.primary_key.is_empty() {
        parts.push(format!("PRIMARY KEY ({})", list(&t.primary_key)));
    }
    for u in &t.unique {
        parts.push(format!("UNIQUE ({})", list(u)));
    }
    for f in &t.foreign_keys {
        if f.table == t.name {
            return Err(ctx.refuse(
                "create_table.foreign_key.self",
                "InnoDB checks each row as it is written, PostgreSQL at the end of the statement",
                &[],
            ));
        }
        parts.push(format!(
            "FOREIGN KEY ({}) REFERENCES {} ({})",
            list(&f.columns),
            p.quote_ident(&f.table),
            list(&f.references)
        ));
    }
    let guard = if t.if_not_exists {
        "IF NOT EXISTS "
    } else {
        ""
    };
    Ok(format!(
        "CREATE TABLE {guard}{} ({})",
        p.quote_ident(&t.name),
        parts.join(", ")
    ))
}
