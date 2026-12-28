// SPDX-License-Identifier: MIT OR Apache-2.0
//! PostgreSQL `CREATE TABLE` written as a SQLite `STRICT` table (3.37 or later), with `CHECK`s where
//! SQLite's types are wider. Justified by `unisql-differential`, `tests/create_table.rs`.

use unisql_core::Target;
use unisql_core::ast::*;
use unisql_core::report::{Allowance, Tier};
use unisql_core::target::Ctx;

use super::{R, Sqlite};

pub(super) fn create_table(s: &Sqlite, t: &CreateTable, ctx: &mut Ctx) -> R<String> {
    if ctx.source != "postgres" {
        return Err(ctx.refuse(
            "create_table",
            "no verified CREATE TABLE translation from this source",
            &[],
        ));
    }
    ctx.note("create_table", Tier::Exact, "a STRICT table", None)?;
    let mut parts = Vec::new();
    let mut inline_key = false;
    for c in &t.columns {
        let q = s.quote_ident(&c.name);
        let (ty, check) = match &c.ty {
            SqlType::SmallInt => ("INTEGER", Some(format!("{q} BETWEEN -32768 AND 32767"))),
            SqlType::Integer => (
                "INTEGER",
                Some(format!("{q} BETWEEN -2147483648 AND 2147483647")),
            ),
            SqlType::BigInt => ("INTEGER", None),
            SqlType::Double => ("REAL", None),
            SqlType::Text | SqlType::Varchar(None) => ("TEXT", None),
            SqlType::Varchar(Some(n)) => ("TEXT", Some(format!("length({q}) <= {n}"))),
            SqlType::Boolean => ("INTEGER", Some(format!("{q} IN (0, 1)"))),
            SqlType::Bytes => ("BLOB", c.max_bytes.map(|n| format!("length({q}) <= {n}"))),
            SqlType::Jsonb if !t.is_key_column(&c.name) => {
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
                ("TEXT", Some(format!("json_valid({q})")))
            }
            SqlType::Json if !t.is_key_column(&c.name) => {
                ctx.note(
                    "create_table.json",
                    Tier::Conditional,
                    "-> text checked as JSON; some very deep or unusual documents are rejected",
                    Some(Allowance::JsonInputLimitsDiffer),
                )?;
                ("TEXT", Some(format!("json_valid({q})")))
            }
            SqlType::Date | SqlType::Timestamp { with_tz: false } => {
                ctx.note(
                    "create_table.date_time",
                    Tier::Conditional,
                    "-> text holding only the canonical form; compare with that form",
                    Some(Allowance::DateTimeCanonicalTextOnly),
                )?;
                let (f, unit) = if c.ty == SqlType::Date {
                    ("date", "days")
                } else {
                    ("datetime", "seconds")
                };
                // The modifier makes SQLite normalize a day such as 02-30, which then differs.
                (
                    "TEXT",
                    Some(format!("{q} IS {f}({q}, '+0 {unit}') AND {q} >= '0001'")),
                )
            }
            SqlType::Uuid => {
                ctx.note(
                    "create_table.uuid",
                    Tier::Conditional,
                    "-> text holding only the lowercase hyphenated form; compare with that form",
                    Some(Allowance::UuidLowercaseTextOnly),
                )?;
                let glob = [8, 4, 4, 4, 12].map(|n| "[0-9a-f]".repeat(n)).join("-");
                // GLOB matches the whole value; the length guards text after a NUL.
                (
                    "TEXT",
                    Some(format!("length({q}) = 36 AND {q} GLOB '{glob}'")),
                )
            }
            other => {
                return Err(ctx.refuse(
                    &format!("create_table.type.{}", other.leaf()),
                    "SQLite has no column type that keeps this",
                    &[],
                ));
            }
        };
        let mut def = format!("{q} {ty}");
        let sole_key = t.primary_key == [c.name.clone()];
        if c.not_null {
            def.push_str(" NOT NULL");
        }
        if c.identity {
            if !sole_key {
                return Err(ctx.refuse(
                    "create_table.identity_not_primary_key",
                    "AUTOINCREMENT exists only on the single-column integer primary key",
                    &[],
                ));
            }
            ctx.note(
                "create_table.identity",
                Tier::Conditional,
                "-> INTEGER PRIMARY KEY AUTOINCREMENT, whose counter continues after an explicitly inserted value",
                Some(Allowance::IdentityCounterFollowsExplicitValues),
            )?;
            def.push_str(" PRIMARY KEY AUTOINCREMENT");
            inline_key = true;
        } else if sole_key && ty == "INTEGER" {
            // A plain `INTEGER PRIMARY KEY` is the rowid and fills itself when omitted; the source
            // rejects that. `PRIMARY KEY DESC` on the column is an ordinary key.
            def.push_str(" PRIMARY KEY DESC");
            inline_key = true;
        }
        if let Some(d) = &c.default {
            let value = match (d, &c.ty) {
                (Literal::Null, _) => "NULL".to_string(),
                (Literal::Bool(b), SqlType::Boolean) => u8::from(*b).to_string(),
                (
                    Literal::Number(n),
                    SqlType::SmallInt | SqlType::Integer | SqlType::BigInt | SqlType::Double,
                ) => n.clone(),
                (Literal::String(v), SqlType::Text | SqlType::Varchar(_)) => s.string_literal(v),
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
        if let Some(check) = check {
            ctx.note(
                "create_table.check",
                Tier::Emulated,
                "a CHECK keeps the column to the values the source type allows",
                None,
            )?;
            def.push_str(&format!(" CHECK ({check})"));
        }
        if !c.checks.is_empty() {
            ctx.note(
                "create_table.column_check",
                Tier::Exact,
                "the same comparisons, strings compared by code point",
                None,
            )?;
            for check in &c.checks {
                let sql = check.sql(&q, |v| match v {
                    Literal::String(v) => s.string_literal(v),
                    Literal::Number(n) => n.clone(),
                    _ => unreachable!("the reader keeps only numbers and strings"),
                });
                def.push_str(&format!(" CHECK ({sql})"));
            }
        }
        parts.push(def);
    }
    let list = |cols: &[String]| {
        cols.iter()
            .map(|c| s.quote_ident(c))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !t.primary_key.is_empty() && !inline_key {
        parts.push(format!("PRIMARY KEY ({})", list(&t.primary_key)));
    }
    for u in &t.unique {
        parts.push(format!("UNIQUE ({})", list(u)));
    }
    for f in &t.foreign_keys {
        ctx.note(
            "create_table.foreign_key",
            Tier::Conditional,
            "enforced only on a connection that ran PRAGMA foreign_keys = ON",
            Some(Allowance::ForeignKeysEnabledByConnection),
        )?;
        parts.push(format!(
            "FOREIGN KEY ({}) REFERENCES {} ({})",
            list(&f.columns),
            s.quote_ident(&f.table),
            list(&f.references)
        ));
    }
    let guard = if t.if_not_exists {
        "IF NOT EXISTS "
    } else {
        ""
    };
    Ok(format!(
        "CREATE TABLE {guard}{} ({}) STRICT",
        s.quote_ident(&t.name),
        parts.join(", ")
    ))
}
