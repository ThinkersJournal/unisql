// SPDX-License-Identifier: MIT OR Apache-2.0
//! PostgreSQL dialect module: a reader (text -> IR) and a writer ([`Postgres`] target).

use unisql_core::ast::*;
use unisql_core::report::{Allowance, ParamBinding, Tier, Untranslatable};
use unisql_core::target::{Ctx, PORTABLE_FUNCTIONS, generic_call_ordered};
use unisql_core::{Read, ReadError, Target};

type R<T> = Result<T, Untranslatable>;

mod create;

/// Functions PostgreSQL has with the meaning a foreign source's reader gives them.
const FROM_OTHER: &[&str] = &[
    "string_agg",
    "now",
    "ltrim",
    "rtrim",
    "trim",
    "char_length",
    "octet_length",
    "coalesce",
    "make_interval",
    "current_date",
];

/// Read exactly one PostgreSQL statement.
pub fn read(sql: &str) -> Result<Read, ReadError> {
    unisql_sqlparser_adapter::read(sql, &unisql_sqlparser_adapter::POSTGRES)
}

/// The PostgreSQL target. Every hook keeps the core's defaults, which describe PostgreSQL, apart
/// from the notes that apply when the *source* is another dialect.
#[derive(Clone, Copy, Debug, Default)]
pub struct Postgres;

impl Target for Postgres {
    fn name(&self) -> &'static str {
        "postgres"
    }

    fn create_table(&self, t: &CreateTable, ctx: &mut Ctx) -> R<String> {
        create::create_table(self, t, ctx)
    }

    fn function(&self, f: &Function, args: &[String], ctx: &mut Ctx) -> R<String> {
        let n = f.name.as_str();
        if ctx.source != "postgres" {
            // MySQL/MariaDB date and time functions with a verified PostgreSQL spelling.
            match n {
                "utc_timestamp" => {
                    let body = match unisql_core::target::utc_timestamp_precision(f) {
                        Some(0) => "DATE_TRUNC('second', NOW() AT TIME ZONE 'UTC')",
                        Some(6) => "(NOW() AT TIME ZONE 'UTC')",
                        _ => {
                            return Err(ctx.refuse(
                                "fn:utc_timestamp.precision",
                                "only UTC_TIMESTAMP() and UTC_TIMESTAMP(6) are verified (whole seconds, microseconds)",
                                &["use UTC_TIMESTAMP() or UTC_TIMESTAMP(6)"],
                            ));
                        }
                    };
                    ctx.note(
                        "fn:utc_timestamp",
                        Tier::Exact,
                        "NOW() AT TIME ZONE 'UTC'",
                        None,
                    )?;
                    return Ok(body.to_string());
                }
                "year" | "month" | "day" | "dayofmonth" | "quarter" | "dayofyear"
                    if matches!(ctx.source, "mysql" | "mariadb") && args.len() == 1 =>
                {
                    let field = match n {
                        "dayofmonth" => "DAY",
                        "dayofyear" => "DOY",
                        "year" => "YEAR",
                        "month" => "MONTH",
                        "quarter" => "QUARTER",
                        _ => "DAY",
                    };
                    ctx.note(
                        format!("fn:{n}"),
                        Tier::Conditional,
                        "a field of the date part; an unparsable operand is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    return Ok(format!(
                        "CAST(EXTRACT({field} FROM CAST({} AS DATE)) AS INTEGER)",
                        args[0]
                    ));
                }
                "utc_date" if args.is_empty() => {
                    ctx.note("fn:utc_date", Tier::Exact, "the UTC date", None)?;
                    return Ok("CAST(NOW() AT TIME ZONE 'UTC' AS DATE)".to_string());
                }
                "datediff" if args.len() == 2 => {
                    ctx.note(
                        "fn:datediff",
                        Tier::Conditional,
                        "whole days between the date parts; an unparsable operand is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    return Ok(format!(
                        "(CAST({} AS DATE) - CAST({} AS DATE))",
                        args[0], args[1]
                    ));
                }
                "concat_ws" if args.len() >= 2 => {
                    // Both skip NULL arguments; a NULL separator gives NULL.
                    ctx.note("fn:concat_ws", Tier::Exact, "", None)?;
                    return Ok(format!("CONCAT_WS({})", args.join(", ")));
                }
                "left" | "right"
                    if args.len() == 2 && unisql_core::target::literal_count(f, 1).is_some() =>
                {
                    // A negative count is '' in MySQL and "all but" in PostgreSQL: only a literal
                    // non-negative count is mapped.
                    ctx.note(format!("fn:{n}"), Tier::Exact, "", None)?;
                    return Ok(format!("{}({})", n.to_uppercase(), args.join(", ")));
                }
                "left" | "right" => {
                    return Err(ctx.refuse(
                        &format!("fn:{n}.length"),
                        &format!("{}(s, n) with a negative n differs between the engines; only a literal n >= 0 is mapped", n.to_uppercase()),
                        &["use a literal non-negative count"],
                    ));
                }
                "lpad" | "rpad"
                    if args.len() == 3
                        && unisql_core::target::literal_count(f, 1).is_some()
                        && unisql_core::target::literal_nonempty_string(f, 2) =>
                {
                    ctx.note(format!("fn:{n}"), Tier::Exact, "", None)?;
                    return Ok(format!("{}({})", n.to_uppercase(), args.join(", ")));
                }
                "lpad" | "rpad" => {
                    return Err(ctx.refuse(
                        &format!("fn:{n}.args"),
                        "LPAD/RPAD differ for a negative length or an empty pad; only a literal length >= 0 and a literal non-empty pad are mapped",
                        &["use a literal length and pad"],
                    ));
                }
                "repeat"
                    if args.len() == 2 && unisql_core::target::literal_count(f, 1).is_some() =>
                {
                    ctx.note("fn:repeat", Tier::Exact, "", None)?;
                    return Ok(format!("REPEAT({})", args.join(", ")));
                }
                "reverse" if args.len() == 1 => {
                    ctx.note("fn:reverse", Tier::Exact, "", None)?;
                    return Ok(format!("REVERSE({})", args[0]));
                }
                "date"
                    if ctx.source == "sqlite"
                        && args.len() == 2
                        && unisql_core::target::literal_day_shift(f, 1).is_some() =>
                {
                    let days = unisql_core::target::literal_day_shift(f, 1).unwrap_or_default();
                    ctx.note(
                        "fn:date.days",
                        Tier::Conditional,
                        "-> the date plus a whole number of days, as YYYY-MM-DD text like the source; an unparsable operand is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    let sign = if days < 0 { '-' } else { '+' };
                    return Ok(format!(
                        "TO_CHAR(CAST({} AS DATE) {sign} {}, 'YYYY-MM-DD')",
                        args[0],
                        days.unsigned_abs()
                    ));
                }
                "date"
                    if ctx.source == "sqlite"
                        && args.len() == 2
                        && unisql_core::target::literal_month_shift(f, 1).is_some() =>
                {
                    let months = unisql_core::target::literal_month_shift(f, 1).unwrap_or_default();
                    ctx.note(
                        "fn:date.months",
                        Tier::Conditional,
                        "-> the month moved from its first day, then the day of month added back, so a day past the end overflows as in the source; an unparsable operand is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    let d = format!("CAST({} AS DATE)", args[0]);
                    return Ok(format!(
                        "TO_CHAR(CAST(DATE_TRUNC('month', CAST({d} AS TIMESTAMP)) + MAKE_INTERVAL(months => {months}) AS DATE) + (CAST(EXTRACT(DAY FROM {d}) AS INTEGER) - 1), 'YYYY-MM-DD')"
                    ));
                }
                "date"
                    if ctx.source == "sqlite"
                        && args.len() == 2
                        && unisql_core::target::literal_start_of(f, 1).is_some() =>
                {
                    let unit = unisql_core::target::literal_start_of(f, 1).unwrap_or_default();
                    ctx.note(
                        "fn:date.start_of",
                        Tier::Conditional,
                        "-> the date truncated to the month or year, as YYYY-MM-DD text like the source; an unparsable operand is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    return Ok(format!(
                        "TO_CHAR(DATE_TRUNC('{unit}', CAST(CAST({} AS DATE) AS TIMESTAMP)), 'YYYY-MM-DD')",
                        args[0]
                    ));
                }
                "date" if ctx.source == "sqlite" && args.len() > 1 => {
                    return Err(ctx.refuse(
                        "fn:date.modifier",
                        "only one literal modifier ('+N days', months or years, 'start of month' or 'start of year') is verified",
                        &["use one such modifier, or do the date arithmetic in the application"],
                    ));
                }
                "date" if args.len() == 1 => {
                    ctx.note(
                        "fn:date",
                        Tier::Conditional,
                        "the date part; an unparsable operand is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    return Ok(format!("CAST({} AS DATE)", args[0]));
                }
                _ => {}
            }
        }
        if ctx.source != "postgres" && !PORTABLE_FUNCTIONS.contains(&n) && !FROM_OTHER.contains(&n)
        {
            return Err(ctx.refuse(
                &format!("fn:{n}"),
                "no verified mapping for this function on PostgreSQL yet",
                &[],
            ));
        }
        // MySQL's month/year arithmetic clamps at the end of a month by its own rules; PostgreSQL
        // has the same call but the two are not verified to agree, so only the fixed-length units
        // cross from another dialect.
        if n == "make_interval" && ctx.source != "postgres" {
            for a in &f.args {
                if let FunctionArg::Named { name, .. } = a
                    && matches!(name.as_str(), "months" | "years")
                {
                    return Err(ctx.refuse(
                        "fn:make_interval.month_year",
                        &format!("make_interval({name} => ..): month/year arithmetic differs between the engines"),
                        &["use secs/mins/hours/days/weeks"],
                    ));
                }
            }
        }
        ctx.note(format!("fn:{n}"), Tier::Exact, "", None)?;
        if n == "current_date" {
            // A keyword form in PostgreSQL: `current_date()` is a syntax error.
            return Ok("CURRENT_DATE".to_string());
        }
        if matches!(n, "current_user" | "session_user" | "current_role") {
            return Ok(n.to_uppercase());
        }
        let order = ctx.agg_order.take();
        Ok(generic_call_ordered(
            n,
            args,
            f.distinct,
            f.star,
            order.as_deref(),
        ))
    }

    fn array_membership(
        &self,
        lhs: &str,
        ph: &str,
        negated: bool,
        n: u32,
        ctx: &mut Ctx,
    ) -> R<String> {
        ctx.note("array_param", Tier::Exact, "native array parameter", None)?;
        ctx.bind_array_param(n, ParamBinding::NativeArray);
        Ok(if negated {
            format!("{lhs} <> ALL({ph})")
        } else {
            format!("{lhs} = ANY({ph})")
        })
    }

    fn binary_op(&self, op: BinaryOp, numeric: bool, ctx: &mut Ctx) -> R<()> {
        if matches!(
            op,
            BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::ShiftLeft
                | BinaryOp::ShiftRight
        ) {
            if ctx.source == "postgres" {
                return ctx.note("bitwise", Tier::Exact, "", None);
            }

            return ctx.note(
                "bitwise",
                Tier::Conditional,
                "MySQL bitwise operators work on unsigned 64-bit integers, PostgreSQL and SQLite on signed ones: exact only for non-negative operands and shift counts below the integer width",
                Some(Allowance::BitwiseNonNegativeIntegers),
            );
        }
        if op == BinaryOp::Xor {
            return ctx.note(
                "xor",
                Tier::Conditional,
                "XOR is written as <>, which compares truth values only when both operands are booleans or 0/1 comparison results",
                Some(Allowance::XorOperandsBoolean),
            );
        }
        if op == BinaryOp::IntDivide {
            return ctx.note(
                "division_integer",
                Tier::Conditional,
                "DIV becomes `/`, which is integer division only if both operands are integers",
                Some(Allowance::IntegerDivisionAssumed),
            );
        }
        if !ctx.lenient_source() {
            return Ok(());
        }
        match op {
            BinaryOp::Divide | BinaryOp::Modulo | BinaryOp::IntDivide => ctx.note(
                "division",
                Tier::Conditional,
                "the source yields NULL on a zero divisor; PostgreSQL raises an error",
                Some(Allowance::DivisionByZeroIsNull),
            ),
            BinaryOp::Eq | BinaryOp::NotEq if !numeric && ctx.source != "sqlite" => ctx.note(
                "text_comparison",
                Tier::Conditional,
                "text equality follows the source column collation; the target compares by its own",
                Some(Allowance::TextCollation),
            ),
            BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq if !numeric => ctx.note(
                "ordered_comparison",
                Tier::Conditional,
                "text comparison follows PostgreSQL's collation; the source compares bytes (BINARY)",
                Some(Allowance::TextCollation),
            ),
            _ => Ok(()),
        }
    }

    fn between(&self, numeric: bool, ctx: &mut Ctx) -> R<()> {
        if ctx.lenient_source() && !numeric {
            return ctx.note(
                "ordered_comparison",
                Tier::Conditional,
                "text comparison follows PostgreSQL's collation; the source compares bytes (BINARY)",
                Some(Allowance::TextCollation),
            );
        }
        Ok(())
    }

    fn epoch_of_clock(&self, ctx: &mut Ctx) -> R<String> {
        ctx.note("extract.epoch", Tier::Exact, "", None)?;
        Ok("EXTRACT(EPOCH FROM clock_timestamp())".to_string())
    }

    fn nulls_order(&self, desc: bool, nulls_first: bool, ctx: &mut Ctx) -> R<String> {
        if ctx.lenient_source() && !ctx.order_non_text {
            ctx.note(
                "order_by",
                Tier::Conditional,
                "text ordering follows PostgreSQL's collation; the source orders bytes (BINARY)",
                Some(Allowance::TextCollation),
            )?;
        }
        ctx.note("null_ordering", Tier::Exact, "", None)?;
        // PostgreSQL default: NULLs are the largest value (first when descending).
        Ok(if nulls_first == desc {
            String::new()
        } else if nulls_first {
            " NULLS FIRST".to_string()
        } else {
            " NULLS LAST".to_string()
        })
    }
}
