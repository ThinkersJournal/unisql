// SPDX-License-Identifier: MIT OR Apache-2.0
//! PostgreSQL `CREATE TABLE` written for MySQL / MariaDB (strict `sql_mode`, InnoDB). Justified by
//! `unisql-differential`, `tests/create_table.rs`.

use unisql_core::Target;
use unisql_core::ast::*;
use unisql_core::report::{Allowance, Tier};
use unisql_core::target::Ctx;

use super::{Flavor, Mysql, R};

pub(super) fn create_table(m: &Mysql, t: &CreateTable, ctx: &mut Ctx) -> R<String> {
    if ctx.source != "postgres" {
        return Err(ctx.refuse(
            "create_table",
            "no verified CREATE TABLE translation from this source",
            &[],
        ));
    }
    ctx.note(
        "create_table",
        Tier::Exact,
        "assumes a strict sql_mode (the default), under which an out-of-range value is an error",
        None,
    )?;
    let collation = match m.flavor {
        Flavor::MySql => "utf8mb4_0900_bin",
        Flavor::MariaDb => "utf8mb4_nopad_bin",
    };
    let mut parts = Vec::new();
    for c in &t.columns {
        if matches!(c.ty, SqlType::Json | SqlType::Jsonb) && t.is_key_column(&c.name) {
            return Err(ctx.refuse(
                "create_table.json_key",
                "the source type has no equality, so it cannot be a key",
                &[],
            ));
        }
        let long = matches!(
            c.ty,
            SqlType::Text | SqlType::Varchar(None) | SqlType::Json | SqlType::Jsonb
        ) || (c.ty == SqlType::Bytes && c.max_bytes.is_none());
        let referencing = t.foreign_keys.iter().any(|f| f.columns.contains(&c.name));
        if long && (t.is_key_column(&c.name) || referencing || c.default.is_some()) {
            return Err(ctx.refuse(
                "create_table.long_column_key_or_default",
                "LONGTEXT and LONGBLOB cannot be a whole key or take a literal default",
                &["use varchar(n), or bytea CHECK (octet_length(col) <= n)"],
            ));
        }
        let text = format!("CHARACTER SET utf8mb4 COLLATE {collation}");
        let ty = match &c.ty {
            SqlType::SmallInt => "SMALLINT".to_string(),
            SqlType::Integer => "INT".to_string(),
            SqlType::BigInt => "BIGINT".to_string(),
            SqlType::Double => "DOUBLE".to_string(),
            SqlType::Text | SqlType::Varchar(None) => format!("LONGTEXT {text}"),
            SqlType::Varchar(Some(n)) => format!("VARCHAR({n}) {text}"),
            SqlType::Boolean => "BOOLEAN".to_string(),
            SqlType::Date => "DATE".to_string(),
            SqlType::Json if m.flavor == Flavor::MySql => {
                ctx.note(
                    "create_table.json",
                    Tier::Conditional,
                    "-> text checked as JSON; some very deep or unusual documents are rejected",
                    Some(Allowance::JsonInputLimitsDiffer),
                )?;
                format!("LONGTEXT {text}")
            }
            SqlType::Jsonb if m.flavor == Flavor::MySql => {
                ctx.note(
                    "create_table.json",
                    Tier::Conditional,
                    "-> text checked as JSON; some very deep or unusual documents are rejected",
                    Some(Allowance::JsonInputLimitsDiffer),
                )?;
                ctx.note(
                    "create_table.jsonb",
                    Tier::Conditional,
                    "-> text checked as JSON, kept as written: PostgreSQL normalizes jsonb on store and refuses \\u0000",
                    Some(Allowance::JsonbStoredAsWritten),
                )?;
                format!("LONGTEXT {text}")
            }
            // 37, not 36: an excess trailing space is cut with only a note, so leave room to see it.
            SqlType::Uuid => {
                ctx.note(
                    "create_table.uuid",
                    Tier::Conditional,
                    "-> text holding only the lowercase hyphenated form; compare with that form",
                    Some(Allowance::UuidLowercaseTextOnly),
                )?;
                format!("VARCHAR(37) {text}")
            }
            SqlType::Timestamp { with_tz: false } => {
                ctx.note(
                    "create_table.timestamp",
                    Tier::Conditional,
                    "-> DATETIME(6): extra fraction digits and time-zone offsets in input are read differently",
                    Some(Allowance::TimestampInputFormsDiffer),
                )?;
                "DATETIME(6)".to_string()
            }
            SqlType::Bytes => match c.max_bytes {
                Some(n) => format!("VARBINARY({n})"),
                None => "LONGBLOB".to_string(),
            },
            SqlType::Numeric {
                precision: Some(p),
                scale,
            } if *p <= 65 && scale.unwrap_or(0) <= 30 => {
                format!("DECIMAL({p}, {})", scale.unwrap_or(0))
            }
            other => {
                return Err(ctx.refuse(
                    &format!("create_table.type.{}", other.leaf()),
                    "no verified column type for this on MySQL/MariaDB",
                    &[],
                ));
            }
        };
        let mut def = format!("{} {ty}", m.quote_ident(&c.name));
        if c.not_null {
            def.push_str(" NOT NULL");
        }
        if let Some(d) = &c.default {
            let value = match (d, &c.ty) {
                (Literal::Null, _) => "NULL".to_string(),
                (Literal::Bool(b), SqlType::Boolean) => b.to_string().to_uppercase(),
                (
                    Literal::Number(n),
                    SqlType::SmallInt
                    | SqlType::Integer
                    | SqlType::BigInt
                    | SqlType::Double
                    | SqlType::Numeric { .. },
                ) => n.clone(),
                (Literal::String(s), SqlType::Varchar(Some(_))) => m.string_literal(s),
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
        if c.identity {
            if t.primary_key != [c.name.clone()] {
                return Err(ctx.refuse(
                    "create_table.identity_not_primary_key",
                    "AUTO_INCREMENT is translated only for the single-column primary key",
                    &[],
                ));
            }
            ctx.note(
                "create_table.identity",
                Tier::Conditional,
                "-> AUTO_INCREMENT, whose counter continues after an explicitly inserted value; an explicit 0 also generates a value",
                Some(Allowance::IdentityCounterFollowsExplicitValues),
            )?;
            def.push_str(" AUTO_INCREMENT");
        }
        if c.ty == SqlType::Boolean {
            ctx.note(
                "create_table.check",
                Tier::Emulated,
                "a CHECK keeps the column to the values the source type allows",
                None,
            )?;
            def.push_str(&format!(" CHECK ({} IN (0, 1))", m.quote_ident(&c.name)));
        }
        if matches!(c.ty, SqlType::Date | SqlType::Timestamp { .. }) {
            ctx.note(
                "create_table.check",
                Tier::Emulated,
                "a CHECK keeps the column to the values the source type allows",
                None,
            )?;
            // MariaDB's default sql_mode stores zero dates and zero parts, which the source rejects.
            let q = m.quote_ident(&c.name);
            def.push_str(&format!(
                " CHECK (YEAR({q}) > 0 AND MONTH({q}) > 0 AND DAYOFMONTH({q}) > 0)"
            ));
        }
        if matches!(c.ty, SqlType::Json | SqlType::Jsonb) {
            ctx.note(
                "create_table.check",
                Tier::Emulated,
                "a CHECK keeps the column to the values the source type allows",
                None,
            )?;
            def.push_str(&format!(" CHECK (JSON_VALID({}))", m.quote_ident(&c.name)));
        }
        if c.ty == SqlType::Uuid {
            ctx.note(
                "create_table.check",
                Tier::Emulated,
                "a CHECK keeps the column to the values the source type allows",
                None,
            )?;
            let q = m.quote_ident(&c.name);
            def.push_str(&format!(
                " CHECK (CHAR_LENGTH({q}) = 36 AND {q} REGEXP '^[0-9a-f]{{8}}-([0-9a-f]{{4}}-){{3}}[0-9a-f]{{12}}')"
            ));
        }
        if !c.checks.is_empty() {
            if c.identity {
                return Err(ctx.refuse(
                    "create_table.check_on_identity",
                    "a CHECK cannot name an AUTO_INCREMENT column",
                    &[],
                ));
            }
            ctx.note(
                "create_table.column_check",
                Tier::Exact,
                "the same comparisons, strings compared by code point",
                None,
            )?;
            // One column constraint only: MariaDB rejects a second `CHECK` on a column.
            let all: Vec<String> = c
                .checks
                .iter()
                .map(|check| {
                    check.sql(&m.quote_ident(&c.name), |v| match v {
                        Literal::String(s) => m.string_literal(s),
                        Literal::Number(n) => n.clone(),
                        _ => unreachable!("the reader keeps only numbers and strings"),
                    })
                })
                .collect();
            def.push_str(&format!(" CHECK ({})", all.join(" AND ")));
        }
        parts.push(def);
    }
    let list = |cols: &[String]| {
        cols.iter()
            .map(|c| m.quote_ident(c))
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
                "InnoDB checks each row as it is written, the source at the end of the statement",
                &[],
            ));
        }
        ctx.note(
            "create_table.foreign_key",
            Tier::Exact,
            "the referenced table must exist, with column types translated the same way",
            None,
        )?;
        parts.push(format!(
            "FOREIGN KEY ({}) REFERENCES {} ({})",
            list(&f.columns),
            m.quote_ident(&f.table),
            list(&f.references)
        ));
    }
    let guard = if t.if_not_exists {
        "IF NOT EXISTS "
    } else {
        ""
    };
    Ok(format!(
        "CREATE TABLE {guard}{} ({}) ENGINE = InnoDB",
        m.quote_ident(&t.name),
        parts.join(", ")
    ))
}
