// SPDX-License-Identifier: MIT OR Apache-2.0
//! PostgreSQL dialect module: a reader (text -> IR) and a writer ([`Postgres`] target).

use unisql_core::ast::*;
use unisql_core::report::{Allowance, ParamBinding, Tier, Untranslatable};
use unisql_core::target::{Ctx, Escape, PORTABLE_FUNCTIONS, generic_call_ordered};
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

/// Each month step repeats the expression before it, so the chain is kept short.
const MAX_DATE_MODIFIERS: usize = 3;

fn refuse_date_modifier(ctx: &mut Ctx) -> Untranslatable {
    ctx.refuse(
        "fn:date.modifier",
        "only up to three literal modifiers ('+N days', months or years, 'start of day', 'start of month', 'start of year' or 'weekday N') are verified",
        &["use such modifiers, or do the date arithmetic in the application"],
    )
}

/// SQLite's clock is UTC, whatever the PostgreSQL session time zone is.
const UTC_TODAY: &str = "CAST(NOW() AT TIME ZONE 'UTC' AS DATE)";

/// The UTC timestamp of the first argument of SQLite `datetime(..)`.
fn sqlite_timestamp_operand(f: &Function, arg: &str) -> String {
    use unisql_core::ast::{Expr, FunctionArg, Literal};
    match f.args.first() {
        Some(FunctionArg::Expr(Expr::Literal(Literal::String(s))))
            if s.eq_ignore_ascii_case("now") =>
        {
            "(NOW() AT TIME ZONE 'UTC')".to_string()
        }
        // As SQLite: a zone offset is converted to UTC and zoneless text is UTC. Fraction digits
        // past the sixth are cut, since PostgreSQL would round them, possibly into the next day.
        // A time with no date is on 2000-01-01. Trailing white space is ignored, and any run of
        // white space or `T` may separate the date from the time. The operand is written once, so
        // a parameter is bound once.
        _ => {
            let text = format!(
                r"REGEXP_REPLACE(REGEXP_REPLACE(REGEXP_REPLACE(CAST({arg} AS TEXT), '\s+$', ''), '^(\d{{4}}-\d\d-\d\d)[\sT]+$', '\1'), '^(\d{{4}}-\d\d-\d\d)[\sT]+(\d)', '\1 \2')"
            );
            format!(
                r"CAST(REGEXP_REPLACE(REGEXP_REPLACE(REGEXP_REPLACE(REGEXP_REPLACE({text}, '(:\d\d\.\d{{6}})\d+', '\1'), '^(\d\d:\d\d)', '2000-01-01 \1'), '^(\d{{4}}-\d\d-\d\d)$', '\1 00:00'), '^(\d{{4}}-\d\d-\d\d[ T]\d\d:\d\d(:\d\d(\.\d+)?)?)$', '\1+00') AS TIMESTAMPTZ) AT TIME ZONE 'UTC'"
            )
        }
    }
}

/// SQLite reads a number given as the time value as a Julian day, which has no mapping here.
/// Callers handle the `'unixepoch'` modifier first.
fn refuse_numeric_time_value(ctx: &mut Ctx, f: &Function) -> R<()> {
    use unisql_core::ast::{Expr, FunctionArg, Literal, UnaryOp};
    // A misplaced 'unixepoch' is left to the modifier refusal, which names the real problem.
    let misplaced_unixepoch = f.args.iter().skip(2).any(
        |a| matches!(a, FunctionArg::Expr(Expr::Literal(Literal::String(s))) if s == "unixepoch"),
    );
    if misplaced_unixepoch {
        return Ok(());
    }
    let numeric = match f.args.first() {
        Some(FunctionArg::Expr(Expr::Literal(Literal::Number(_)))) => true,
        Some(FunctionArg::Expr(Expr::Literal(Literal::String(s)))) => {
            s.trim().parse::<f64>().is_ok_and(f64::is_finite)
        }
        Some(FunctionArg::Expr(Expr::Unary {
            op: UnaryOp::Minus | UnaryOp::Plus,
            expr,
        })) => matches!(**expr, Expr::Literal(Literal::Number(_))),
        _ => false,
    };
    if numeric {
        return Err(ctx.refuse(
            "fn:date.operand",
            "a number as the time value is a Julian day in SQLite, which is not mapped",
            &["write the date as text, or use the 'unixepoch' modifier with seconds since 1970"],
        ));
    }
    Ok(())
}

/// The date of the first argument of SQLite `date(..)`. The literal `'now'` is read by PostgreSQL
/// too, but as the date in the session time zone.
fn sqlite_date_operand(f: &Function, arg: &str) -> String {
    use unisql_core::ast::{Expr, FunctionArg, Literal};
    match f.args.first() {
        Some(FunctionArg::Expr(Expr::Literal(Literal::String(s))))
            if s.eq_ignore_ascii_case("now") =>
        {
            UTC_TODAY.to_string()
        }
        _ => format!("CAST({} AS DATE)", sqlite_timestamp_operand(f, arg)),
    }
}

/// The UTC timestamp of `x` when the first modifier is `'unixepoch'`: `x` is seconds since 1970,
/// kept to the nearest millisecond as SQLite keeps it. SQLite gives NULL for the modifier anywhere
/// else, so it is read only there.
fn sqlite_unixepoch_operand(f: &Function, arg: &str) -> Option<String> {
    use unisql_core::ast::{Expr, FunctionArg, Literal};
    let literal = |i: usize| match f.args.get(i) {
        Some(FunctionArg::Expr(Expr::Literal(Literal::String(s)))) => Some(s.as_str()),
        _ => None,
    };
    if literal(1) != Some("unixepoch") || literal(0).is_some_and(|s| s.eq_ignore_ascii_case("now"))
    {
        return None;
    }
    Some(format!(
        "(TO_TIMESTAMP(CAST(FLOOR(CAST(CAST({arg} AS DOUBLE PRECISION) AS NUMERIC) * 1000 + 0.5) / 1000 AS DOUBLE PRECISION)) AT TIME ZONE 'UTC')"
    ))
}

/// Whether the argument at `i` is the SQLite modifier `'subsec'` or `'subsecond'`.
fn sqlite_is_subsec(f: &Function, i: usize) -> bool {
    use unisql_core::ast::{Expr, FunctionArg, Literal};
    matches!(
        f.args.get(i),
        Some(FunctionArg::Expr(Expr::Literal(Literal::String(s)))) if s == "subsec" || s == "subsecond"
    )
}

/// SQLite `datetime(x, m1, ..)` and `time(x, m1, ..)`: as `date`, keeping the time of day, which
/// hours, minutes and seconds also move.
fn sqlite_datetime(
    ctx: &mut Ctx,
    f: &Function,
    arg: &str,
    strftime: Option<(&str, &str)>,
) -> R<String> {
    use unisql_core::target::{
        literal_day_shift, literal_month_shift, literal_start_of, literal_time_shift,
        literal_weekday,
    };
    let subsec = strftime.is_none()
        && matches!(f.name.as_str(), "datetime" | "time" | "unixepoch")
        && (1..f.args.len()).any(|i| sqlite_is_subsec(f, i));
    let (mut d, first) = match sqlite_unixepoch_operand(f, arg) {
        Some(d) => (d, 2),
        // SQLite reads a fraction of a second above .999 as .999, which shows in a result to
        // the millisecond.
        None if f.name == "julianday" || subsec => {
            refuse_numeric_time_value(ctx, f)?;
            let capped = format!(r"REGEXP_REPLACE(CAST({arg} AS TEXT), '(:\d\d\.999)\d+', '\1')");
            (sqlite_timestamp_operand(f, &capped), 1)
        }
        None => {
            refuse_numeric_time_value(ctx, f)?;
            (sqlite_timestamp_operand(f, arg), 1)
        }
    };
    let name = strftime.map_or(f.name.as_str(), |(name, _)| name);
    let (note, format) = if let Some((_, format)) = strftime {
        (
            "the UTC date and time as text in the given format like the source; an unparsable operand is NULL in the source and an error here",
            format,
        )
    } else if f.name == "julianday" {
        (
            "the Julian day number as a double, to the millisecond like the source; an unparsable operand is NULL in the source and an error here",
            "J",
        )
    } else if subsec && f.name == "unixepoch" {
        (
            "seconds since 1970-01-01 UTC as a double, to the millisecond like the source; an unparsable operand is NULL in the source and an error here",
            "",
        )
    } else if subsec {
        (
            "the UTC date and time or time as text with milliseconds like the source; an unparsable operand is NULL in the source and an error here",
            if f.name == "time" {
                "HH24:MI:SS.MS"
            } else {
                "YYYY-MM-DD HH24:MI:SS.MS"
            },
        )
    } else if f.name == "unixepoch" {
        (
            "whole seconds since 1970-01-01 UTC as an integer like the source; an unparsable operand is NULL in the source and an error here",
            "",
        )
    } else if f.name == "time" {
        (
            "the UTC time of day as 'HH:MM:SS' text like the source; an unparsable operand is NULL in the source and an error here",
            "HH24:MI:SS",
        )
    } else {
        (
            "the UTC date and time as 'YYYY-MM-DD HH:MM:SS' text like the source; an unparsable operand is NULL in the source and an error here",
            "YYYY-MM-DD HH24:MI:SS",
        )
    };
    ctx.note(
        format!("fn:{name}"),
        Tier::Conditional,
        note,
        Some(Allowance::LenientCast),
    )?;
    for i in first..f.args.len() {
        if i > MAX_DATE_MODIFIERS {
            return Err(refuse_datetime_modifier(ctx, name));
        }
        if subsec && sqlite_is_subsec(f, i) {
            continue;
        }
        d = if let Some((n, unit)) = literal_time_shift(f, i) {
            format!("({d} + MAKE_INTERVAL({unit} => {n}))")
        } else if let Some(days) = literal_day_shift(f, i) {
            format!("({d} + MAKE_INTERVAL(days => {days}))")
        } else if let Some(months) = literal_month_shift(f, i) {
            format!(
                "(DATE_TRUNC('month', {d}) + MAKE_INTERVAL(months => {months}) + ({d} - DATE_TRUNC('month', {d})))"
            )
        } else if let Some(unit) = literal_start_of(f, i) {
            format!("DATE_TRUNC('{unit}', {d})")
        } else if let Some(day) = literal_weekday(f, i) {
            format!(
                "({d} + MAKE_INTERVAL(days => MOD({} - CAST(EXTRACT(DOW FROM {d}) AS INTEGER), 7)))",
                day + 7
            )
        } else {
            return Err(refuse_datetime_modifier(ctx, name));
        };
    }
    Ok(if format == "J" && strftime.is_none() {
        // As SQLite: whole milliseconds since the Julian epoch, divided by those in a day.
        format!(
            "(CAST(FLOOR(EXTRACT(EPOCH FROM {d}) * 1000 + 0.5) + 210866760000000 AS DOUBLE PRECISION) / 86400000)"
        )
    } else if format == "%s" {
        format!("CAST(CAST(FLOOR(EXTRACT(EPOCH FROM {d})) AS BIGINT) AS TEXT)")
    } else if format == "%w" {
        format!("CAST(CAST(EXTRACT(DOW FROM {d}) AS INTEGER) AS TEXT)")
    } else if format.is_empty() && subsec {
        format!("(CAST(FLOOR(EXTRACT(EPOCH FROM {d}) * 1000 + 0.5) AS DOUBLE PRECISION) / 1000)")
    } else if subsec {
        // TO_CHAR cuts at the millisecond and SQLite rounds to it.
        format!("TO_CHAR({d} + MAKE_INTERVAL(secs => 0.0005), '{format}')")
    } else if format.is_empty() {
        format!("CAST(FLOOR(EXTRACT(EPOCH FROM {d})) AS BIGINT)")
    } else {
        format!("TO_CHAR({d}, '{format}')")
    })
}

/// The `TO_CHAR` format for a SQLite `strftime` format of `%Y %m %d %H %M %S %j` and separators.
/// Separators are quoted so `TO_CHAR` never reads them as part of a pattern.
fn sqlite_strftime_format(f: &Function) -> Option<String> {
    use unisql_core::ast::{Expr, FunctionArg, Literal};
    let Some(FunctionArg::Expr(Expr::Literal(Literal::String(s)))) = f.args.first() else {
        return None;
    };
    // The whole format `%s` (epoch seconds) or `%w` (weekday, 0 is Sunday), as text.
    if s == "%s" || s == "%w" {
        return Some(s.clone());
    }
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '%' => out.push_str(match chars.next()? {
                'Y' => "YYYY",
                'm' => "MM",
                'd' => "DD",
                'H' => "HH24",
                'M' => "MI",
                'S' => "SS",
                'j' => "DDD",
                _ => return None,
            }),
            '-' | ':' | '/' | '.' | '_' | ' ' | ',' | 'T' => {
                out.extend(['"', c, '"']);
            }
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The `TO_CHAR` format for a MySQL `DATE_FORMAT` format of `%Y %m %d %H %i %s %S %T %j` and
/// separators.
fn mysql_date_format(f: &Function) -> Option<String> {
    use unisql_core::ast::{Expr, FunctionArg, Literal};
    let Some(FunctionArg::Expr(Expr::Literal(Literal::String(s)))) = f.args.get(1) else {
        return None;
    };
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '%' => out.push_str(match chars.next()? {
                'Y' => "YYYY",
                'm' => "MM",
                'd' => "DD",
                'H' => "HH24",
                'i' => "MI",
                's' | 'S' => "SS",
                'T' => r#"HH24":"MI":"SS"#,
                'j' => "DDD",
                _ => return None,
            }),
            '-' | ':' | '/' | '.' | '_' | ' ' | ',' | 'T' => {
                out.extend(['"', c, '"']);
            }
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

/// SQLite `strftime(fmt, x, m1, ..)`: `datetime(x, m1, ..)` written with another format.
fn sqlite_strftime(ctx: &mut Ctx, f: &Function, arg: &str) -> R<String> {
    let Some(format) = sqlite_strftime_format(f) else {
        return Err(ctx.refuse(
            "fn:strftime.format",
            "only a literal format of %Y, %m, %d, %H, %M, %S, %j and the separators - : / . _ , space and T, or exactly %s or %w, is verified",
            &["use such a format, or format the value in the application"],
        ));
    };
    let mut rest = f.clone();
    rest.args.remove(0);
    sqlite_datetime(ctx, &rest, arg, Some((&f.name, &format)))
}

fn refuse_datetime_modifier(ctx: &mut Ctx, name: &str) -> Untranslatable {
    ctx.refuse(
        &format!("fn:{name}.modifier"),
        "only up to three literal modifiers ('+N' seconds, minutes, hours, days, months or years, a '+HH:MM' or '+HH:MM:SS' offset, 'start of day', 'start of month', 'start of year' or 'weekday N', and 'subsec' in datetime, time and unixepoch) are verified",
        &["use such modifiers, or do the date arithmetic in the application"],
    )
}

/// SQLite `date(x, m1, ..)`: each modifier applies to the date the one before it gave.
fn sqlite_date_modifiers(ctx: &mut Ctx, f: &Function, arg: &str) -> R<String> {
    use unisql_core::target::{
        literal_day_shift, literal_month_shift, literal_start_of, literal_time_shift,
        literal_weekday,
    };
    // A modifier that moves the time of day can move the date, so the whole chain is applied to
    // the timestamp and the date is taken at the end.
    if (1..f.args.len()).any(|i| literal_time_shift(f, i).is_some()) {
        return sqlite_datetime(ctx, f, arg, Some(("date", "YYYY-MM-DD")));
    }
    let (mut d, first) = match sqlite_unixepoch_operand(f, arg) {
        Some(ts) => {
            ctx.note(
                "fn:date.unixepoch",
                Tier::Conditional,
                "-> the UTC date of that many seconds since 1970; an operand that is not a number is NULL in the source and an error here",
                Some(Allowance::LenientCast),
            )?;
            (format!("CAST({ts} AS DATE)"), 2)
        }
        None => {
            refuse_numeric_time_value(ctx, f)?;
            (sqlite_date_operand(f, arg), 1)
        }
    };
    for i in first..f.args.len() {
        let (leaf, text) = if let Some(days) = literal_day_shift(f, i) {
            let sign = if days < 0 { '-' } else { '+' };
            d = format!("({d} {sign} {})", days.unsigned_abs());
            (
                "fn:date.days",
                "-> the date plus a whole number of days, as YYYY-MM-DD text like the source; an unparsable operand is NULL in the source and an error here",
            )
        } else if let Some(months) = literal_month_shift(f, i) {
            d = format!(
                "(CAST(DATE_TRUNC('month', CAST({d} AS TIMESTAMP)) + MAKE_INTERVAL(months => {months}) AS DATE) + (CAST(EXTRACT(DAY FROM {d}) AS INTEGER) - 1))"
            );
            (
                "fn:date.months",
                "-> the month moved from its first day, then the day of month added back, so a day past the end overflows as in the source; an unparsable operand is NULL in the source and an error here",
            )
        } else if let Some(unit) = literal_start_of(f, i) {
            d = format!("CAST(DATE_TRUNC('{unit}', CAST({d} AS TIMESTAMP)) AS DATE)");
            (
                "fn:date.start_of",
                "-> the date truncated to the day, month or year, as YYYY-MM-DD text like the source; an unparsable operand is NULL in the source and an error here",
            )
        } else if let Some(day) = literal_weekday(f, i) {
            d = format!(
                "({d} + MOD({} - CAST(EXTRACT(DOW FROM {d}) AS INTEGER), 7))",
                day + 7
            );
            (
                "fn:date.weekday",
                "-> the date moved forward to that weekday, unchanged when it already is one; an unparsable operand is NULL in the source and an error here",
            )
        } else {
            return Err(refuse_date_modifier(ctx));
        };
        ctx.note(leaf, Tier::Conditional, text, Some(Allowance::LenientCast))?;
    }
    Ok(format!("TO_CHAR({d}, 'YYYY-MM-DD')"))
}

impl Target for Postgres {
    fn name(&self) -> &'static str {
        "postgres"
    }

    fn like(
        &self,
        lhs: &str,
        rhs: &str,
        negated: bool,
        ci: bool,
        esc: Escape<'_>,
        ctx: &mut Ctx,
    ) -> R<String> {
        ctx.note(if ci { "ilike" } else { "like" }, Tier::Exact, "", None)?;
        // SQLite's LIKE folds ASCII letters only; ILIKE folds only those under the C collation.
        let lhs = if ci && ctx.source == "sqlite" {
            format!("({lhs}) COLLATE \"C\"")
        } else {
            lhs.to_string()
        };
        let kw = if ci { "ILIKE" } else { "LIKE" };
        let not = if negated { "NOT " } else { "" };
        let tail = match esc {
            Escape::Default => String::new(),
            Escape::None => " ESCAPE ''".to_string(),
            Escape::Custom(c) => format!(" ESCAPE {c}"),
        };
        Ok(format!("{lhs} {not}{kw} {rhs}{tail}"))
    }

    fn create_table(&self, t: &CreateTable, ctx: &mut Ctx) -> R<String> {
        create::create_table(self, t, ctx)
    }

    fn function(&self, f: &Function, args: &[String], ctx: &mut Ctx) -> R<String> {
        let n = f.name.as_str();
        // A MySQL/MariaDB source states its own assumption about the start in the reader.
        if ctx.source == "sqlite" && n == "substr" && !unisql_core::target::literal_substr_range(f)
        {
            return Err(ctx.refuse(
                "fn:substr.args",
                "SQLite counts a start below 1 and a negative length its own way; only a literal start >= 1 and a literal length >= 0 are mapped",
                &["use a literal start >= 1 and a literal length >= 0"],
            ));
        }
        if ctx.source == "sqlite" && matches!(n, "lower" | "upper") && args.len() == 1 {
            if matches!(f.args.first(), Some(FunctionArg::Expr(e)) if ctx.scopes.is_non_text_column(e))
            {
                return Err(ctx.refuse(
                    &format!("fn:{n}.non_text"),
                    "PostgreSQL has this function for text only; SQLite also takes numbers",
                    &["cast the column to text, stating the form you want"],
                ));
            }
            ctx.note(
                format!("fn:{n}"),
                Tier::Conditional,
                "SQLite folds ASCII only; PostgreSQL also folds other letters",
                Some(Allowance::AsciiOnlyCaseFolding),
            )?;
            return Ok(format!("{}({})", n.to_uppercase(), args[0]));
        }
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
                        Tier::Emulated,
                        "a timestamp without time zone holding UTC; compared with a timestamptz it is read in the session time zone",
                        None,
                    )?;
                    return Ok(body.to_string());
                }
                "year" | "month" | "day" | "dayofmonth" | "quarter" | "dayofyear" | "dayofweek"
                | "weekday"
                    if matches!(ctx.source, "mysql" | "mariadb") && args.len() == 1 =>
                {
                    let field = match n {
                        "dayofmonth" => "DAY",
                        "dayofyear" => "DOY",
                        "year" => "YEAR",
                        "month" => "MONTH",
                        "dayofweek" => "DOW",
                        "weekday" => "ISODOW",
                        "quarter" => "QUARTER",
                        _ => "DAY",
                    };
                    ctx.note(
                        format!("fn:{n}"),
                        Tier::Conditional,
                        "a field of the date part; an unparsable operand is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    // DAYOFWEEK counts Sunday as 1; WEEKDAY counts Monday as 0.
                    let shift = match n {
                        "dayofweek" => " + 1",
                        "weekday" => " - 1",
                        _ => "",
                    };
                    let value = format!(
                        "CAST(EXTRACT({field} FROM CAST({} AS DATE)) AS INTEGER)",
                        args[0]
                    );
                    return Ok(if shift.is_empty() {
                        value
                    } else {
                        format!("({value}{shift})")
                    });
                }
                "last_day" if matches!(ctx.source, "mysql" | "mariadb") && args.len() == 1 => {
                    ctx.note(
                        "fn:last_day",
                        Tier::Conditional,
                        "the last date of the month; an unparsable operand is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    return Ok(format!(
                        "CAST(date_trunc('month', CAST({} AS DATE)) + INTERVAL '1 month' - INTERVAL '1 day' AS DATE)",
                        args[0]
                    ));
                }
                "hour" | "minute" | "second"
                    if matches!(ctx.source, "mysql" | "mariadb") && args.len() == 1 =>
                {
                    if !unisql_core::target::datetime_operand(f.args.first(), &ctx.scopes) {
                        return Err(ctx.refuse(
                            "fn:time_field.operand",
                            "only a 'YYYY-MM-DD HH:MM:SS' literal or a column the schema declares datetime or timestamp is translated: the source reads other values as a time of day or a duration",
                            &["pass a Schema that declares the column datetime or timestamp"],
                        ));
                    }
                    ctx.note(
                        format!("fn:{n}"),
                        Tier::Conditional,
                        "a field of the time part; an invalid date is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    let field = n.to_ascii_uppercase();
                    return Ok(format!(
                        "CAST(FLOOR(EXTRACT({field} FROM CAST({} AS TIMESTAMP))) AS INTEGER)",
                        args[0]
                    ));
                }
                "timestampdiff" if matches!(ctx.source, "mysql" | "mariadb") && args.len() == 3 => {
                    let unit = unisql_core::target::timestampdiff_unit(f).filter(|_| {
                        unisql_core::target::datetime_operand(f.args.get(1), &ctx.scopes)
                            && unisql_core::target::datetime_operand(f.args.get(2), &ctx.scopes)
                    });
                    let Some((_, seconds)) = unit else {
                        return Err(ctx.refuse(
                            "fn:timestampdiff.args",
                            "only SECOND, MINUTE, HOUR, DAY or WEEK between 'YYYY-MM-DD HH:MM:SS' literals or columns the schema declares datetime or timestamp is translated",
                            &["use such a unit and operands, or compute the difference in the application"],
                        ));
                    };
                    ctx.note(
                        "fn:timestampdiff",
                        Tier::Conditional,
                        "whole units, truncated toward zero; an invalid date is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    return Ok(format!(
                        "CAST(TRUNC(EXTRACT(EPOCH FROM (CAST({} AS TIMESTAMP) - CAST({} AS TIMESTAMP))) / {seconds}) AS BIGINT)",
                        args[2], args[1]
                    ));
                }
                "field" if matches!(ctx.source, "mysql" | "mariadb") => {
                    let Some(case) = unisql_core::target::field_as_case(f, args, &ctx.scopes)
                    else {
                        return Err(ctx.refuse(
                            "fn:field.args",
                            "only a string literal or text column looked up among string literals is translated",
                            &["pass a Schema that says the column is text, and literal values"],
                        ));
                    };
                    ctx.note(
                        "fn:field",
                        Tier::Conditional,
                        "the source compares by the column collation (case-insensitive unless binary)",
                        Some(Allowance::TextCollation),
                    )?;
                    return Ok(case);
                }
                "date_format" if matches!(ctx.source, "mysql" | "mariadb") && args.len() == 2 => {
                    let Some(format) = mysql_date_format(f) else {
                        return Err(ctx.refuse(
                            "fn:date_format.format",
                            "only a literal format of %Y, %m, %d, %H, %i, %s, %S, %T, %j and the separators - : / . _ , space and T is verified",
                            &["use such a format, or format the value in the application"],
                        ));
                    };
                    ctx.note(
                        "fn:date_format",
                        Tier::Conditional,
                        "an unparsable operand is NULL in the source and an error here; a zone offset in a text operand is not applied here",
                        Some(Allowance::LenientCast),
                    )?;
                    return Ok(format!(
                        "TO_CHAR(CAST({} AS TIMESTAMP), '{format}')",
                        args[0]
                    ));
                }
                // A literal non-empty needle and a literal start >= 1: the cases where the source
                // is "the position in the suffix, shifted". The subquery evaluates `s` once.
                "locate"
                    if matches!(ctx.source, "mysql" | "mariadb")
                        && args.len() == 3
                        && unisql_core::target::literal_nonempty_string(f, 0)
                        && unisql_core::target::literal_count(f, 2)
                            .is_some_and(|p| (1..=i32::MAX as u64).contains(&p)) =>
                {
                    ctx.note(
                        "fn:locate",
                        Tier::Conditional,
                        "the source compares by the column collation (case-insensitive unless binary)",
                        Some(Allowance::TextCollation),
                    )?;
                    let before = unisql_core::target::literal_count(f, 2).unwrap_or(1) - 1;
                    return Ok(format!(
                        "(SELECT CASE l.p WHEN 0 THEN 0 ELSE l.p + {before} END FROM (SELECT strpos(substr({}, {}), {}) AS p) AS l)",
                        args[1], args[2], args[0]
                    ));
                }
                "locate" if matches!(ctx.source, "mysql" | "mariadb") => {
                    return Err(ctx.refuse(
                        "fn:locate.start",
                        "LOCATE with a start position is mapped only for a non-empty literal needle and a literal start >= 1",
                        &["use a literal needle and start"],
                    ));
                }
                "utc_date" if args.is_empty() => {
                    ctx.note("fn:utc_date", Tier::Emulated, "the UTC date; compared with a timestamptz it is read as midnight in the session time zone", None)?;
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
                // SQLite's planner hints return their argument.
                "likely" | "unlikely" if ctx.source == "sqlite" && args.len() == 1 => {
                    ctx.note(
                        format!("fn:{n}"),
                        Tier::Exact,
                        "a planner hint: the argument",
                        None,
                    )?;
                    return Ok(format!("({})", args[0]));
                }
                // SQLite takes any value as a condition, PostgreSQL only a boolean.
                "iif" | "if"
                    if ctx.source == "sqlite"
                        && args.len() == 3
                        && matches!(f.args.first(), Some(FunctionArg::Expr(c)) if is_condition(c)) =>
                {
                    ctx.note(format!("fn:{n}"), Tier::Exact, "-> CASE WHEN", None)?;
                    return Ok(format!(
                        "CASE WHEN {} THEN {} ELSE {} END",
                        args[0], args[1], args[2]
                    ));
                }
                "iif" | "if" if ctx.source == "sqlite" && args.len() == 3 => {
                    return Err(ctx.refuse(
                        &format!("fn:{n}.condition"),
                        "only a comparison or other true/false test is translated as the condition (SQLite reads any value as one, PostgreSQL does not)",
                        &["compare the value, e.g. x <> 0"],
                    ));
                }
                // SQLite total() is a floating-point sum that is 0.0, not NULL, over no values.
                "total" if ctx.source == "sqlite" && args.len() == 1 && f.over.is_none() => {
                    ctx.note(
                        "fn:total",
                        Tier::Emulated,
                        "-> COALESCE(SUM(CAST(x AS DOUBLE PRECISION)), 0): a double, 0 over no values",
                        None,
                    )?;
                    let distinct = if f.distinct { "DISTINCT " } else { "" };
                    return Ok(format!(
                        "COALESCE(SUM({distinct}CAST({} AS DOUBLE PRECISION)), 0)",
                        args[0]
                    ));
                }
                // ascii('') is 0, and no other text starts with code point 0.
                "unicode" if ctx.source == "sqlite" && args.len() == 1 && text_operand(ctx, f) => {
                    ctx.note("fn:unicode", Tier::Emulated, "-> NULLIF(ASCII(s), 0)", None)?;
                    return Ok(format!("NULLIF(ASCII({}), 0)", args[0]));
                }
                "hex" if ctx.source == "sqlite" && args.len() == 1 && text_operand(ctx, f) => {
                    ctx.note(
                        "fn:hex",
                        Tier::Emulated,
                        "-> the UTF-8 bytes in uppercase hex, '' for NULL",
                        None,
                    )?;
                    return Ok(format!(
                        "COALESCE(UPPER(ENCODE(CONVERT_TO({}, 'UTF8'), 'hex')), '')",
                        args[0]
                    ));
                }
                // Not PostgreSQL's quote_literal(): that writes E'..' for a backslash.
                "quote" if ctx.source == "sqlite" && args.len() == 1 && text_operand(ctx, f) => {
                    ctx.note(
                        "fn:quote",
                        Tier::Emulated,
                        "-> the text in single quotes with each quote doubled, 'NULL' for NULL",
                        None,
                    )?;
                    return Ok(format!(
                        "COALESCE('''' || REPLACE({}, '''', '''''') || '''', 'NULL')",
                        args[0]
                    ));
                }
                "unicode" | "hex" | "quote" if ctx.source == "sqlite" && args.len() == 1 => {
                    return Err(ctx.refuse(
                        &format!("fn:{n}.operand"),
                        "only a string literal or a column the schema says is text is translated (SQLite treats a number differently)",
                        &["pass a Schema that says the column is text"],
                    ));
                }
                // SQLite unhex() is NULL for text that is not hex, where DECODE fails.
                "unhex" if ctx.source == "sqlite" && args.len() == 1 => {
                    let hex = match f.args.first() {
                        Some(FunctionArg::Expr(Expr::Literal(Literal::String(s))))
                            if s.len() % 2 == 0 && s.bytes().all(|b| b.is_ascii_hexdigit()) =>
                        {
                            s
                        }
                        _ => {
                            return Err(ctx.refuse(
                                "fn:unhex.args",
                                "only a literal of an even number of hex digits is translated",
                                &["use a literal of hex digit pairs"],
                            ));
                        }
                    };
                    ctx.note(
                        "fn:unhex",
                        Tier::Exact,
                        "a literal of hex digit pairs",
                        None,
                    )?;
                    return Ok(format!("DECODE('{hex}', 'hex')"));
                }
                "zeroblob" if ctx.source == "sqlite" && args.len() == 1 => {
                    let Some(len) = unisql_core::target::literal_count(f, 0)
                        .and_then(|n| u32::try_from(n).ok())
                        .filter(|n| *n <= 1_000_000)
                    else {
                        return Err(ctx.refuse(
                            "fn:zeroblob.args",
                            "only a literal length from 0 to 1000000 is translated",
                            &["use a literal length"],
                        ));
                    };
                    ctx.note("fn:zeroblob", Tier::Exact, "a literal length", None)?;
                    return Ok(format!("DECODE(REPEAT('00', {len}), 'hex')"));
                }
                // SQLite char(n, ..) of literal code points.
                "char" if ctx.source == "sqlite" && !args.is_empty() => {
                    let points: Option<Vec<String>> = (0..f.args.len())
                        .map(|i| {
                            unisql_core::target::literal_count(f, i)
                                .and_then(|n| u32::try_from(n).ok())
                                .and_then(char::from_u32)
                                .filter(|c| *c != '\0')
                                .map(|c| format!("CHR({})", u32::from(c)))
                        })
                        .collect();
                    let Some(points) = points else {
                        return Err(ctx.refuse(
                            "fn:char.args",
                            "only literal code points from 1 to U+10FFFF that are not surrogates are translated",
                            &["use literal code points"],
                        ));
                    };
                    ctx.note("fn:char", Tier::Exact, "literal code points", None)?;
                    return Ok(format!("({})", points.join(" || ")));
                }
                // Both skip NULL arguments. Only text: a boolean or a double is written
                // differently by the two.
                "concat"
                    if ctx.source == "sqlite" && !f.args.is_empty() && text_operand(ctx, f) =>
                {
                    ctx.note(
                        "fn:concat.text",
                        Tier::Exact,
                        "every argument is text",
                        None,
                    )?;
                    return Ok(format!("CONCAT({})", args.join(", ")));
                }
                "concat" if ctx.source == "sqlite" => {
                    return Err(ctx.refuse(
                        "fn:concat",
                        "only string literals and columns the schema says are text are translated: SQLite and PostgreSQL write other values differently",
                        &["pass a Schema that says the columns are text"],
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
                // Both hash the text's UTF-8 bytes and give lower-case hex.
                "md5"
                    if matches!(ctx.source, "mysql" | "mariadb")
                        && args.len() == 1
                        && text_operand(ctx, f) =>
                {
                    ctx.note("fn:md5", Tier::Emulated, "text as UTF-8 bytes", None)?;
                    return Ok(format!("MD5({})", args[0]));
                }
                "md5" if matches!(ctx.source, "mysql" | "mariadb") => {
                    return Err(ctx.refuse(
                        "fn:md5.operand",
                        "only a string literal or a column the schema says is text is translated: the engines write other values differently",
                        &["pass a Schema that says the column is text"],
                    ));
                }
                "sha2" if matches!(ctx.source, "mysql" | "mariadb") && args.len() == 2 => {
                    let bits = match unisql_core::target::literal_count(f, 1) {
                        Some(0 | 256) => Some(256),
                        Some(b @ (224 | 384 | 512)) => Some(b),
                        _ => None,
                    };
                    let value = matches!(
                        f.args.first(),
                        Some(FunctionArg::Expr(Expr::Literal(Literal::String(_))))
                    ) || matches!(
                        f.args.first(),
                        Some(FunctionArg::Expr(e @ Expr::Column(_))) if ctx.scopes.is_text_column(e)
                    );
                    let Some(bits) = bits.filter(|_| value) else {
                        return Err(ctx.refuse(
                            "fn:sha2.args",
                            "only a string literal or text column with a literal length of 0, 224, 256, 384 or 512 is translated",
                            &["use a literal length and pass a Schema that says the column is text"],
                        ));
                    };
                    ctx.note("fn:sha2", Tier::Emulated, "text as UTF-8 bytes", None)?;
                    return Ok(format!(
                        "ENCODE(SHA{bits}(CONVERT_TO({}, 'UTF8')), 'hex')",
                        args[0]
                    ));
                }
                "reverse" if args.len() == 1 => {
                    ctx.note("fn:reverse", Tier::Exact, "", None)?;
                    return Ok(format!("REVERSE({})", args[0]));
                }
                "date"
                    if ctx.source == "sqlite"
                        && (2..=1 + MAX_DATE_MODIFIERS).contains(&args.len()) =>
                {
                    return sqlite_date_modifiers(ctx, f, &args[0]);
                }
                "datetime" | "time" | "unixepoch" | "julianday"
                    if ctx.source == "sqlite" && !args.is_empty() =>
                {
                    return sqlite_datetime(ctx, f, &args[0], None);
                }
                "strftime" if ctx.source == "sqlite" && args.len() > 1 => {
                    return sqlite_strftime(ctx, f, &args[1]);
                }
                "date" if ctx.source == "sqlite" && args.len() > 1 => {
                    return Err(refuse_date_modifier(ctx));
                }
                "date" if args.len() == 1 => {
                    if ctx.source == "sqlite" {
                        refuse_numeric_time_value(ctx, f)?;
                    }
                    ctx.note(
                        "fn:date",
                        Tier::Conditional,
                        "the date part; an unparsable operand is NULL in the source and an error here",
                        Some(Allowance::LenientCast),
                    )?;
                    return Ok(if ctx.source == "sqlite" {
                        sqlite_date_operand(f, &args[0])
                    } else {
                        format!("CAST({} AS DATE)", args[0])
                    });
                }
                "current_date" if ctx.source == "sqlite" => {
                    ctx.note("fn:current_date", Tier::Exact, "the UTC date", None)?;
                    return Ok(UTC_TODAY.to_string());
                }
                "now" if ctx.source == "sqlite" && args.is_empty() => {
                    ctx.note("fn:now", Tier::Exact, "the UTC time, whole seconds", None)?;
                    return Ok("DATE_TRUNC('second', NOW() AT TIME ZONE 'UTC')".to_string());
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

/// Every argument is a string literal or a column the schema says is text.
fn text_operand(ctx: &Ctx, f: &Function) -> bool {
    f.args.iter().all(|a| match a {
        FunctionArg::Expr(e @ Expr::Column(_)) => ctx.scopes.is_text_column(e),
        FunctionArg::Expr(Expr::Literal(Literal::String(_))) => true,
        _ => false,
    })
}

/// The expression is boolean by its shape, whatever its columns hold.
fn is_condition(e: &Expr) -> bool {
    match e {
        Expr::Binary { op, left, right } => match op {
            BinaryOp::Eq
            | BinaryOp::NotEq
            | BinaryOp::Lt
            | BinaryOp::LtEq
            | BinaryOp::Gt
            | BinaryOp::GtEq => true,
            BinaryOp::And | BinaryOp::Or => is_condition(left) && is_condition(right),
            _ => false,
        },
        Expr::Unary {
            op: UnaryOp::Not,
            expr,
        }
        | Expr::Nested(expr) => is_condition(expr),
        Expr::IsNull { .. }
        | Expr::InList { .. }
        | Expr::InSubquery { .. }
        | Expr::Between { .. }
        | Expr::Like { .. }
        | Expr::Exists { .. } => true,
        _ => false,
    }
}
