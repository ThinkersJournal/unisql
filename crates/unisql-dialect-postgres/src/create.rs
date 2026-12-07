// SPDX-License-Identifier: MIT OR Apache-2.0
//! A SQLite `STRICT` table written for PostgreSQL. Justified by `unisql-differential`,
//! `tests/create_table.rs`.

use unisql_core::Target;
use unisql_core::ast::*;
use unisql_core::report::{Allowance, Tier};
use unisql_core::target::Ctx;

use super::{Postgres, R};

pub(super) fn create_table(p: &Postgres, t: &CreateTable, ctx: &mut Ctx) -> R<String> {
    if ctx.source != "sqlite" {
        return Err(ctx.refuse(
            "create_table",
            "CREATE TABLE is written for PostgreSQL from SQLite only",
            &[],
        ));
    }
    ctx.note(
        "create_table",
        Tier::Conditional,
        "values are converted by PostgreSQL's rules, not a STRICT table's",
        Some(Allowance::StrictTableCoercionsDiffer),
    )?;
    let mut parts = Vec::new();
    for c in &t.columns {
        let ty = match c.ty {
            SqlType::BigInt => "bigint",
            SqlType::Double => "double precision",
            SqlType::Text => "text COLLATE \"C\"",
            SqlType::Bytes => "bytea",
            _ => unreachable!("the SQLite reader keeps only these"),
        };
        let mut def = format!("{} {ty}", p.quote_ident(&c.name));
        if c.not_null {
            def.push_str(" NOT NULL");
        }
        if let Some(d) = &c.default {
            let value = match (d, &c.ty) {
                (Literal::Null, _) => "NULL".to_string(),
                (Literal::Number(n), SqlType::BigInt) if n.parse::<i64>().is_ok() => n.clone(),
                (Literal::Number(n), SqlType::Double) => n.clone(),
                (Literal::String(s), SqlType::Text) => p.string_literal(s),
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
