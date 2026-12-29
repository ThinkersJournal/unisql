// SPDX-License-Identifier: MIT OR Apache-2.0
//! MySQL / MariaDB dialect module: a writer (the [`Mysql`] target). One module, two flavours:
//! MariaDB is MySQL plus `INSERT/DELETE .. RETURNING` (DESIGN.md section 2.1: a child dialect is a
//! table of overrides on its parent).
//!
//! Every deviation from PostgreSQL semantics is a named allowance or a refusal; the differential
//! suite (`unisql-differential`, `tests/postgres_to_mysql.rs`) is what justifies each tier. Tiers
//! assume MySQL 8.4 / MariaDB 11.x with `utf8mb4_bin` as the collation, which is what makes text
//! equality, ordering and `LIKE` agree with a PostgreSQL `C` locale (allowance `text_collation`).

use unisql_core::Target;
use unisql_core::ast::*;
use unisql_core::report::{Allowance, ParamBinding, Tier, Untranslatable};
use unisql_core::rewrite;
use unisql_core::target::{Ctx, DmlLimit, DmlSources, Escape, StmtKind};

type R<T> = Result<T, Untranslatable>;

/// Each month step repeats the expression before it, so the chain is kept short.
const MAX_DATE_MODIFIERS: usize = 3;

/// A literal `YYYY-MM-DD`, alone or followed by a zoneless `HH:MM[:SS]`, that is a real date from
/// year 1000: the date part and the time as `HH:MM:SS`, midnight when absent. A zone offset can
/// move the date, and the engines disagree on one.
fn literal_date(s: &str) -> Option<(&str, String)> {
    let (date, time) = match s.split_once([' ', 'T']) {
        Some((date, time)) => (date, Some(time)),
        None => (s, None),
    };
    let number = |t: &str, len: usize| {
        (t.len() == len && t.bytes().all(|b| b.is_ascii_digit()))
            .then(|| t.parse::<u32>().ok())
            .flatten()
    };
    let mut parts = date.split('-');
    let year = number(parts.next()?, 4)?;
    let month = number(parts.next()?, 2)?;
    let day = number(parts.next()?, 2)?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if parts.next().is_some() || year < 1000 || !(1..=days).contains(&day) {
        return None;
    }
    let mut clock = (0, 0, 0);
    if let Some(time) = time {
        let mut fields = time.split(':');
        clock.0 = number(fields.next()?, 2).filter(|h| *h < 24)?;
        clock.1 = number(fields.next()?, 2).filter(|m| *m < 60)?;
        if let Some(seconds) = fields.next() {
            clock.2 = number(seconds, 2).filter(|s| *s < 60)?;
        }
        if fields.next().is_some() {
            return None;
        }
    }
    let (h, m, s) = clock;
    Some((date, format!("{h:02}:{m:02}:{s:02}")))
}

/// SQLite `date(x, m1, ..)`, `datetime`, `time`, `unixepoch` and `julianday` for `x` that is `'now'`, a
/// literal date or a column: each modifier applies to the value the one before it gave. All but `date` keep
/// the time of day, which hours, minutes and seconds also move.
fn sqlite_date(ctx: &mut Ctx, f: &Function, arg: &str, strftime: Option<&str>) -> R<String> {
    use unisql_core::target::{
        literal_day_shift, literal_month_shift, literal_start_of, literal_time_shift,
        literal_weekday,
    };
    let name = f.name.as_str();
    let with_time = name != "date";
    let operand = match f.args.first() {
        Some(FunctionArg::Expr(Expr::Literal(Literal::String(s)))) => {
            if s.eq_ignore_ascii_case("now") {
                Some(
                    if with_time {
                        "UTC_TIMESTAMP()"
                    } else {
                        "UTC_DATE()"
                    }
                    .to_string(),
                )
            } else {
                literal_date(s).map(|(d, t)| {
                    if with_time {
                        format!("CAST('{d} {t}' AS DATETIME)")
                    } else {
                        format!("CAST('{d}' AS DATE)")
                    }
                })
            }
        }
        Some(FunctionArg::Expr(Expr::Column(_))) => {
            ctx.note(
                format!("fn:{name}.column"),
                Tier::Conditional,
                "the column holds canonical UTC dates or timestamps",
                Some(Allowance::DateOperandIsCanonical),
            )?;
            let ty = if with_time { "DATETIME" } else { "DATE" };
            Some(format!("CAST({arg} AS {ty})"))
        }
        _ => None,
    };
    let Some(mut d) = operand else {
        return Err(ctx.refuse(
            &format!("fn:{name}.operand"),
            "only 'now', a column, or a literal date from year 1000 with no time zone, is verified on MySQL/MariaDB",
            &["compute the date in the application and bind it"],
        ));
    };
    ctx.note(
        format!("fn:{name}"),
        Tier::Emulated,
        match name {
            "strftime" => "-> text in the given format like the source; 'now' is the UTC time",
            "datetime" => "-> 'YYYY-MM-DD HH:MM:SS' text like the source; 'now' is the UTC time",
            "time" => "-> 'HH:MM:SS' text like the source; 'now' is the UTC time",
            "unixepoch" => {
                "-> whole seconds since 1970-01-01 UTC like the source; 'now' is the UTC time"
            }
            "julianday" => {
                "-> the Julian day number as a double like the source; 'now' is the UTC time, to the second"
            }
            _ => "-> YYYY-MM-DD text like the source; 'now' is the UTC date",
        },
        None,
    )?;
    for i in 1..f.args.len() {
        if i > MAX_DATE_MODIFIERS {
            return Err(refuse_date_modifier(ctx, name));
        }
        let leaf = if let Some((n, unit)) = literal_time_shift(f, i).filter(|_| with_time) {
            let unit = match unit {
                "hours" => "HOUR",
                "mins" => "MINUTE",
                _ => "SECOND",
            };
            d = format!("DATE_ADD({d}, INTERVAL {n} {unit})");
            "time"
        } else if let Some(days) = literal_day_shift(f, i) {
            d = format!("DATE_ADD({d}, INTERVAL {days} DAY)");
            "days"
        } else if let Some(months) = literal_month_shift(f, i) {
            // MySQL stops at the end of a short month and SQLite runs into the next one, so the
            // month is moved from its first day and the days added back.
            d = format!(
                "DATE_ADD(DATE_ADD(DATE_SUB({d}, INTERVAL DAYOFMONTH({d}) - 1 DAY), INTERVAL {months} MONTH), INTERVAL DAYOFMONTH({d}) - 1 DAY)"
            );
            "months"
        } else if let Some(unit) = literal_start_of(f, i) {
            if with_time {
                d = format!("CAST(CAST({d} AS DATE) AS DATETIME)");
            }
            match unit {
                "month" => d = format!("DATE_SUB({d}, INTERVAL DAYOFMONTH({d}) - 1 DAY)"),
                "year" => d = format!("DATE_SUB({d}, INTERVAL DAYOFYEAR({d}) - 1 DAY)"),
                _ => {}
            }
            "start_of"
        } else if let Some(day) = literal_weekday(f, i) {
            // DAYOFWEEK is 1 for Sunday.
            d = format!(
                "DATE_ADD({d}, INTERVAL MOD({} - DAYOFWEEK({d}), 7) DAY)",
                day + 8
            );
            "weekday"
        } else {
            return Err(refuse_date_modifier(ctx, name));
        };
        // Every function but date() has one leaf for the function and all its modifiers, as to PostgreSQL.
        if !with_time {
            ctx.note(format!("fn:date.{leaf}"), Tier::Emulated, "", None)?;
        }
    }
    // UNIX_TIMESTAMP reads its argument in the session time zone; the difference does not.
    let epoch = |d: &str| format!("TIMESTAMPDIFF(SECOND, CAST('1970-01-01' AS DATETIME), {d})");
    let format = match name {
        "unixepoch" => return Ok(epoch(&d)),
        // As SQLite: whole milliseconds since the Julian epoch, divided by those in a day.
        "julianday" => {
            return Ok(format!(
                "(({} * 1000 + 210866760000000) / 86400000E0)",
                epoch(&d)
            ));
        }
        "strftime" => match strftime {
            Some("%s") => return Ok(format!("CAST({} AS CHAR)", epoch(&d))),
            // DAYOFWEEK is 1 for Sunday, SQLite's %w is 0.
            Some("%w") => return Ok(format!("CAST(DAYOFWEEK({d}) - 1 AS CHAR)")),
            Some(format) => format,
            None => unreachable!("sqlite_strftime passes a format"),
        },
        "datetime" => "%Y-%m-%d %H:%i:%s",
        "time" => "%H:%i:%s",
        _ => "%Y-%m-%d",
    };
    Ok(format!("DATE_FORMAT({d}, '{format}')"))
}

/// The `DATE_FORMAT` format for a SQLite `strftime` format of `%Y %m %d %H %M %S %j` and
/// separators, or the whole format `%s` or `%w`, which the caller writes without `DATE_FORMAT`.
fn sqlite_strftime_format(f: &Function) -> Option<String> {
    let Some(FunctionArg::Expr(Expr::Literal(Literal::String(s)))) = f.args.first() else {
        return None;
    };
    if s == "%s" || s == "%w" {
        return Some(s.clone());
    }
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '%' => out.push_str(match chars.next()? {
                'Y' => "%Y",
                'm' => "%m",
                'd' => "%d",
                'H' => "%H",
                'M' => "%i",
                'S' => "%s",
                'j' => "%j",
                _ => return None,
            }),
            '-' | ':' | '/' | '.' | '_' | ' ' | ',' | 'T' => out.push(c),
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
            "only a literal format of %Y, %m, %d, %H, %M, %S, %j and the separators - : / . _ , space and T, or exactly %s or %w, is verified on MySQL/MariaDB",
            &["use such a format, or format the value in the application"],
        ));
    };
    let mut rest = f.clone();
    rest.args.remove(0);
    sqlite_date(ctx, &rest, arg, Some(&format))
}

fn refuse_date_modifier(ctx: &mut Ctx, name: &str) -> Untranslatable {
    ctx.refuse(
        &format!("fn:{name}.modifier"),
        "on MySQL/MariaDB only up to three literal modifiers ('+N days', months or years, 'start of day', 'start of month', 'start of year' or 'weekday N', and in datetime(), time(), unixepoch(), julianday() and strftime() also hours, minutes or seconds) are verified",
        &["use such modifiers, or do the date arithmetic in the application"],
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    MySql,
    MariaDb,
}

#[derive(Clone, Copy, Debug)]
pub struct Mysql {
    pub flavor: Flavor,
}

impl Mysql {
    pub fn for_mysql() -> Self {
        Mysql {
            flavor: Flavor::MySql,
        }
    }
    pub fn for_mariadb() -> Self {
        Mysql {
            flavor: Flavor::MariaDb,
        }
    }

    /// Read exactly one MySQL / MariaDB statement.
    pub fn read(sql: &str) -> Result<unisql_core::Read, unisql_core::ReadError> {
        unisql_sqlparser_adapter::read(sql, &unisql_sqlparser_adapter::MYSQL)
    }

    /// Like [`Mysql::read`], for a statement translated back to the same dialect: its optimizer hints
    /// stay in the IR instead of being left out.
    pub fn read_keeping_hints(sql: &str) -> Result<unisql_core::Read, unisql_core::ReadError> {
        unisql_sqlparser_adapter::read_keeping_hints(sql, &unisql_sqlparser_adapter::MYSQL)
    }
}

impl Default for Mysql {
    fn default() -> Self {
        Mysql::for_mysql()
    }
}

const WINDOW_FNS: &[&str] = &[
    "row_number",
    "rank",
    "dense_rank",
    "percent_rank",
    "cume_dist",
    "ntile",
    "lag",
    "lead",
    "first_value",
    "last_value",
    "nth_value",
];

mod create;

const UTC_SESSION: &str =
    "a timestamptz operand gives the same result only if the PostgreSQL session time zone is UTC";

/// The tier of a form whose result depends on the time zone of a PostgreSQL source's session.
fn zoned(ctx: &Ctx, exact: &'static str, from_postgres: &'static str) -> (Tier, &'static str) {
    if ctx.source == "postgres" {
        (Tier::Emulated, from_postgres)
    } else {
        (Tier::Exact, exact)
    }
}

/// True when the first argument is a string literal or a column the schema says is text.
fn text_operand(ctx: &Ctx, f: &Function) -> bool {
    match f.args.first() {
        Some(FunctionArg::Expr(Expr::Literal(Literal::String(_)))) => true,
        Some(FunctionArg::Expr(e)) => ctx.scopes.is_text_column(e),
        _ => false,
    }
}

impl Target for Mysql {
    fn create_table(&self, t: &CreateTable, ctx: &mut Ctx) -> R<String> {
        create::create_table(self, t, ctx)
    }

    fn name(&self) -> &'static str {
        match self.flavor {
            Flavor::MySql => "mysql",
            Flavor::MariaDb => "mariadb",
        }
    }

    fn quote_ident(&self, s: &str) -> String {
        format!("`{}`", s.replace('`', "``"))
    }

    fn string_literal(&self, s: &str) -> String {
        // Backslash is an escape character in MySQL string literals (unlike PostgreSQL).
        format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
    }

    fn bytes_literal(&self, b: &[u8]) -> String {
        let hex: String = b.iter().map(|x| format!("{x:02X}")).collect();
        format!("X'{hex}'")
    }

    fn placeholder(&self, _n: u32) -> String {
        // Positional: the caller binds in `Translation::param_order`.
        "?".to_string()
    }

    fn bool_literal(&self, b: bool, ctx: &mut Ctx) -> R<String> {
        ctx.note(
            "boolean_literal",
            Tier::Conditional,
            "MySQL BOOLEAN is TINYINT(1); results come back as integers",
            Some(Allowance::BooleanAsInteger),
        )?;
        Ok(if b { "TRUE" } else { "FALSE" }.to_string())
    }

    fn like_binary(
        &self,
        lhs: &str,
        _pattern: &Expr,
        rhs: &str,
        negated: bool,
        _escape: Option<&Expr>,
        esc: Escape<'_>,
        ctx: &mut Ctx,
    ) -> R<String> {
        ctx.note("like_binary", Tier::Exact, "", None)?;
        let not = if negated { "NOT " } else { "" };
        let tail = match esc {
            Escape::Default => String::new(),
            Escape::None => " ESCAPE ''".to_string(),
            Escape::Custom(c) => format!(" ESCAPE {c}"),
        };
        // Written as a cast: after the `BINARY` keyword the reader's parser takes the rest of the
        // condition as the pattern.
        Ok(format!("{lhs} {not}LIKE CAST({rhs} AS BINARY){tail}"))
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
        let not = if negated { "NOT " } else { "" };
        let tail = match esc {
            // MySQL's default escape is also a backslash.
            Escape::Default => String::new(),
            Escape::None => " ESCAPE ''".to_string(),
            Escape::Custom(c) => format!(" ESCAPE {c}"),
        };
        // On MySQL/MariaDB LIKE follows the column collation (not a connection setting, as on
        // SQLite): exact under a binary collation, which a gate can read from the configuration.
        ctx.note(
            if ci { "ilike" } else { "like" },
            Tier::Conditional,
            "LIKE case sensitivity follows the column collation: exact only under a binary (_bin) collation",
            Some(Allowance::TextCollation),
        )?;
        if ci {
            // ILIKE is spelled LOWER(a) LIKE LOWER(b): MySQL lowercases beyond ASCII, PostgreSQL's
            // ILIKE in the C locale does not.
            ctx.note(
                "ilike",
                Tier::Conditional,
                "case folding outside ASCII differs between the engines and their locales",
                Some(Allowance::AsciiOnlyCaseFolding),
            )?;
            Ok(format!("LOWER({lhs}) {not}LIKE LOWER({rhs}){tail}"))
        } else {
            Ok(format!("{lhs} {not}LIKE {rhs}{tail}"))
        }
    }

    fn regexp(&self, lhs: &str, rhs: &str, negated: bool, ctx: &mut Ctx) -> R<String> {
        ctx.note(
            "regexp",
            Tier::Conditional,
            "regular-expression syntax and case sensitivity differ between engines; exact only for \
             patterns in the common subset (MySQL matching also follows the column collation)",
            Some(Allowance::RegexpFlavor),
        )?;
        Ok(format!(
            "{lhs} {}REGEXP {rhs}",
            if negated { "NOT " } else { "" }
        ))
    }

    fn function(&self, f: &Function, args: &[String], ctx: &mut Ctx) -> R<String> {
        let n = f.name.as_str();
        let call = |name: &str, a: &[String]| format!("{}({})", name.to_uppercase(), a.join(", "));
        // AVG of an integer or decimal on MySQL/MariaDB keeps only four more decimals than its input
        // (2.3333 where PostgreSQL gives 2.3333333333333333), so another source's AVG is taken in double.
        if n == "avg" && args.len() == 1 && !matches!(ctx.source, "mysql" | "mariadb") {
            ctx.note(
                "fn:avg",
                Tier::Emulated,
                "-> AVG((x) + 0e0): the mean in double precision, about 15 significant digits",
                None,
            )?;
            return Ok(format!(
                "AVG({}({}) + 0e0)",
                if f.distinct { "DISTINCT " } else { "" },
                args[0]
            ));
        }
        if f.over.is_some() && WINDOW_FNS.contains(&n) {
            ctx.note(
                format!("fn:{n}"),
                Tier::Exact,
                "window function (MySQL >= 8.0)",
                None,
            )?;
            return Ok(call(n, args));
        }
        match n {
            "count" => {
                ctx.note("fn:count", Tier::Exact, "", None)?;
                Ok(if f.star {
                    "COUNT(*)".to_string()
                } else {
                    format!("COUNT({}{})", if f.distinct { "DISTINCT " } else { "" }, args.join(", "))
                })
            }
            "sum" | "min" | "max" | "avg" => {
                ctx.note(
                    format!("fn:{n}"),
                    if matches!(n, "min" | "max") { Tier::Conditional } else { Tier::Exact },
                    "on text, follows the column collation",
                    if matches!(n, "min" | "max") { Some(Allowance::TextCollation) } else { None },
                )?;
                Ok(format!("{}({}{})", n.to_uppercase(), if f.distinct { "DISTINCT " } else { "" }, args.join(", ")))
            }
            // PostgreSQL ltrim/rtrim/btrim(s, chars) strips any of `chars`; MySQL has no 2-argument
            // form, and TRIM(.. FROM) strips a whole string, so only one literal character agrees.
            "ltrim" | "rtrim" | "btrim" if args.len() == 2 && unisql_core::target::literal_single_char_string(f, 1) => {
                ctx.note(format!("fn:{n}.char"), Tier::Emulated, "-> TRIM(LEADING/TRAILING/BOTH c FROM s), one literal character", None)?;
                let side = match n {
                    "ltrim" => "LEADING",
                    "rtrim" => "TRAILING",
                    _ => "BOTH",
                };
                Ok(format!("TRIM({side} {} FROM {})", args[1], args[0]))
            }
            "ltrim" | "rtrim" | "btrim" if args.len() == 2 => Err(ctx.refuse(
                "fn:trim_chars",
                "MySQL has no ltrim/rtrim/btrim with a character set; only a single literal character is mapped",
                &["trim one literal character"],
            )),
            "coalesce" | "nullif" | "abs" | "replace" | "ltrim" | "rtrim" | "md5" => {
                ctx.note(format!("fn:{n}"), Tier::Exact, "", None)?;
                Ok(call(n, args))
            }
            "lower" | "upper" => {
                ctx.note(
                    format!("fn:{n}"),
                    Tier::Conditional,
                    "case folding outside ASCII differs between the engines and their locales",
                    Some(Allowance::AsciiOnlyCaseFolding),
                )?;
                Ok(call(n, args))
            }
            // MySQL LENGTH() is bytes; PostgreSQL length() is characters.
            "length" | "char_length" | "character_length" => {
                ctx.note(format!("fn:{n}"), Tier::Emulated, "-> CHAR_LENGTH (MySQL LENGTH counts bytes)", None)?;
                Ok(call("char_length", args))
            }
            "octet_length" => {
                ctx.note("fn:octet_length", Tier::Emulated, "-> LENGTH (bytes)", None)?;
                Ok(call("length", args))
            }
            "btrim" => {
                ctx.note("fn:btrim", Tier::Emulated, "-> TRIM", None)?;
                Ok(call("trim", args))
            }
            "string_agg" => {
                if args.len() != 2 {
                    return Err(ctx.refuse("fn:string_agg", "string_agg needs (value, separator)", &[]));
                }
                ctx.note(
                    "fn:string_agg",
                    Tier::Conditional,
                    "-> GROUP_CONCAT(x SEPARATOR s); the result is silently truncated at group_concat_max_len",
                    Some(Allowance::AggregateStringTruncation),
                )?;
                let order = ctx.agg_order.take().map(|o| format!(" ORDER BY {o}")).unwrap_or_default();
                Ok(format!(
                    "GROUP_CONCAT({}{}{} SEPARATOR {})",
                    if f.distinct { "DISTINCT " } else { "" },
                    args[0],
                    order,
                    args[1]
                ))
            }
            // PostgreSQL's random (version 4) UUID, built from the CSPRNG: version nibble 4, variant
            // nibble 8/9/a/b chosen uniformly. Verified: 2000 values per engine all match the v4 shape
            // and are distinct (the differential suite repeats the check on every run).
            "gen_random_uuid" => {
                ctx.note(
                    "fn:gen_random_uuid",
                    Tier::Emulated,
                    "assembled from RANDOM_BYTES: version 4, variant 10xx",
                    None,
                )?;
                Ok("LOWER(CONCAT(HEX(RANDOM_BYTES(4)), '-', HEX(RANDOM_BYTES(2)), '-4', \
                    SUBSTR(HEX(RANDOM_BYTES(2)), 2), '-', \
                    ELT(1 + (ORD(RANDOM_BYTES(1)) & 3), '8', '9', 'a', 'b'), \
                    SUBSTR(HEX(RANDOM_BYTES(2)), 2), '-', HEX(RANDOM_BYTES(6))))"
                    .to_string())
            }
            // to_timestamp(seconds): FROM_UNIXTIME, a DATETIME in the session zone (UTC here); the
            // fraction of a fractional argument is kept. The two-argument (text, format) form is
            // PostgreSQL's formatter and is not mapped.
            "to_timestamp" if args.len() == 1 => {
                let (tier, note) = zoned(ctx, "FROM_UNIXTIME", "FROM_UNIXTIME, in the session time zone: use the same zone on both engines");
                ctx.note("fn:to_timestamp", tier, note, None)?;
                Ok(format!("FROM_UNIXTIME({})", args[0]))
            }
            // age(a, b) is an interval of years, months and days (calendar-relative); the target has
            // no interval type to hold it, and the month-end rules differ.
            "age" => Err(ctx.refuse(
                "fn:age",
                "age() returns a calendar interval (years, months, days); MySQL/MariaDB has no interval value",
                &["compute the difference in the application, or use EXTRACT(EPOCH FROM a - b)"],
            )),
            // to_char(ts, 'YYYY-MM-DD HH24:MI:SS' and the like): DATE_FORMAT with the same pieces.
            "to_char" if unisql_core::target::to_char_format(f, ["%Y", "%m", "%d", "%H", "%i", "%s"]).is_some() => {
                let fmt = unisql_core::target::to_char_format(f, ["%Y", "%m", "%d", "%H", "%i", "%s"])
                    .unwrap_or_default();
                let (tier, note) = zoned(ctx, "DATE_FORMAT", UTC_SESSION);
                ctx.note("fn:to_char", tier, note, None)?;
                Ok(format!("DATE_FORMAT({}, '{fmt}')", args[0]))
            }
            "to_char" => Err(ctx.refuse(
                "fn:to_char.format",
                "to_char: only literal formats of YYYY, MM, DD, HH24, MI, SS and - / : . , space are mapped",
                &["format in the application"],
            )),
            // date_trunc('<field>', ts): the timestamp text cut at the field, read back as a DATETIME.
            "date_trunc" if args.len() == 2 && unisql_core::target::date_trunc_field(f).is_some() => {
                let field = unisql_core::target::date_trunc_field(f).unwrap_or_default();
                let fmt = match field.as_str() {
                    "year" => "%Y-01-01 00:00:00",
                    "month" => "%Y-%m-01 00:00:00",
                    "day" => "%Y-%m-%d 00:00:00",
                    "hour" => "%Y-%m-%d %H:00:00",
                    "minute" => "%Y-%m-%d %H:%i:00",
                    // The Monday of the ISO week, then the day cut; the first month of the quarter.
                    "week" | "quarter" => "",
                    _ => {
                        return Err(ctx.refuse(
                            &format!("fn:date_trunc.{field}"),
                            &format!("no verified mapping for date_trunc('{field}', ..) on MySQL/MariaDB yet"),
                            &["truncate in the application"],
                        ));
                    }
                };
                let (tier, note) = zoned(ctx, "DATE_FORMAT then CAST AS DATETIME", UTC_SESSION);
                ctx.note(format!("fn:date_trunc.{field}"), tier, note, None)?;
                let ts = &args[1];
                // The week and quarter forms write the timestamp more than once; a positional `?` is
                // bound once, so a parameter there would leave a placeholder unbound.
                if matches!(field.as_str(), "week" | "quarter") && ts.contains('?') {
                    return Err(ctx.refuse(
                        "fn:date_trunc.parameter",
                        "the week and quarter forms repeat the timestamp, which contains a parameter that a positional ? binds once",
                        &["cast the parameter in a subquery, or truncate in the application"],
                    ));
                }
                Ok(match field.as_str() {
                    "week" => format!(
                        "CAST(DATE_FORMAT(DATE_SUB({ts}, INTERVAL WEEKDAY({ts}) DAY), '%Y-%m-%d 00:00:00') AS DATETIME)"
                    ),
                    "quarter" => format!(
                        "CAST(CONCAT(YEAR({ts}), '-', LPAD(QUARTER({ts}) * 3 - 2, 2, '0'), '-01 00:00:00') AS DATETIME)"
                    ),
                    _ => format!("CAST(DATE_FORMAT({ts}, '{fmt}') AS DATETIME)"),
                })
            }
            "date" | "datetime" | "time" | "unixepoch" | "julianday"
                if ctx.source == "sqlite" && !args.is_empty() =>
            {
                sqlite_date(ctx, f, &args[0], None)
            }
            "strftime" if ctx.source == "sqlite" && args.len() > 1 => {
                sqlite_strftime(ctx, f, &args[1])
            }
            // SQLite's planner hints return their argument.
            "likely" | "unlikely" if ctx.source == "sqlite" && args.len() == 1 => {
                ctx.note(format!("fn:{n}"), Tier::Exact, "a planner hint: the argument", None)?;
                Ok(format!("({})", args[0]))
            }
            // SQLite iif/if with three arguments is a searched CASE.
            "iif" | "if" if ctx.source == "sqlite" && args.len() == 3 => {
                ctx.note(format!("fn:{n}"), Tier::Exact, "-> CASE WHEN", None)?;
                Ok(format!("CASE WHEN {} THEN {} ELSE {} END", args[0], args[1], args[2]))
            }
            // SQLite total() is a floating-point sum that is 0.0, not NULL, over no values.
            "total" if ctx.source == "sqlite" && args.len() == 1 && f.over.is_none() => {
                ctx.note(
                    "fn:total",
                    Tier::Emulated,
                    "-> COALESCE(SUM((x) + 0e0), 0e0): a double, 0 over no values",
                    None,
                )?;
                let distinct = if f.distinct { "DISTINCT " } else { "" };
                Ok(format!("COALESCE(SUM({distinct}({}) + 0e0), 0e0)", args[0]))
            }
            // SQLite unicode(s) is the first code point, NULL for ''. HEX(..) of nothing converts
            // to 0, and no other text SQLite reads starts with code point 0.
            "unicode" if ctx.source == "sqlite" && args.len() == 1 && text_operand(ctx, f) => {
                ctx.note(
                    "fn:unicode",
                    Tier::Emulated,
                    "-> the code point of the first character via UTF-32, NULL for ''",
                    None,
                )?;
                Ok(format!(
                    "NULLIF(CAST(CONV(CONCAT('0', HEX(CONVERT(LEFT({}, 1) USING utf32))), 16, 10) AS UNSIGNED), 0)",
                    args[0]
                ))
            }
            // SQLite hex(s) is the hex of the UTF-8 bytes, and '' for NULL. MySQL HEX() of a number
            // is the number in base 16, so only text is translated.
            "hex" if ctx.source == "sqlite" && args.len() == 1 && text_operand(ctx, f) => {
                ctx.note(
                    "fn:hex",
                    Tier::Emulated,
                    "-> COALESCE(HEX(CONVERT(s USING utf8mb4)), ''): the UTF-8 bytes, '' for NULL",
                    None,
                )?;
                Ok(format!("COALESCE(HEX(CONVERT({} USING utf8mb4)), '')", args[0]))
            }
            "unicode" | "hex" if ctx.source == "sqlite" && args.len() == 1 => Err(ctx.refuse(
                &format!("fn:{n}.operand"),
                "only a string literal or a column the schema says is text is translated (SQLite reads a number as its text, MySQL does not)",
                &["pass a Schema that says the column is text"],
            )),
            // SQLite char(n, ..) of literal code points, written as their UTF-8 bytes.
            "char" if ctx.source == "sqlite" && !args.is_empty() => {
                let text: Option<String> = (0..f.args.len())
                    .map(|i| {
                        unisql_core::target::literal_count(f, i)
                            .and_then(|n| u32::try_from(n).ok())
                            .and_then(char::from_u32)
                            .filter(|c| *c != '\0')
                    })
                    .collect();
                match text {
                    Some(s) => {
                        let hex: String = s.bytes().map(|x| format!("{x:02X}")).collect();
                        ctx.note("fn:char", Tier::Exact, "literal code points written as their UTF-8 bytes", None)?;
                        Ok(format!("CONVERT(0x{hex} USING utf8mb4)"))
                    }
                    None => Err(ctx.refuse(
                        "fn:char.args",
                        "only literal code points from 1 to U+10FFFF that are not surrogates are translated",
                        &["use literal code points"],
                    )),
                }
            }
            // The unit is a keyword, so it is not written as the column the reader took it for.
            "timestampdiff"
                if matches!(ctx.source, "mysql" | "mariadb")
                    && args.len() == 3
                    && unisql_core::target::timestampdiff_unit(f).is_some() =>
            {
                let unit = unisql_core::target::timestampdiff_unit(f).map_or("", |u| u.0);
                ctx.note("fn:timestampdiff", Tier::Exact, "", None)?;
                Ok(format!("TIMESTAMPDIFF({unit}, {}, {})", args[1], args[2]))
            }
            // A MySQL/MariaDB source's own date/time functions are the identity.
            "utc_timestamp" | "utc_date" | "datediff" | "date" | "concat_ws" | "left" | "right"
            | "lpad" | "rpad" | "repeat" | "reverse" | "year" | "month" | "day" | "dayofmonth"
            | "quarter" | "dayofyear" | "locate" | "date_format" | "sha2" | "hour" | "minute"
            | "second" | "field" | "dayofweek" | "weekday" | "last_day"
                if matches!(ctx.source, "mysql" | "mariadb") =>
            {
                ctx.note(format!("fn:{n}"), Tier::Exact, "", None)?;
                Ok(call(n, args))
            }
            "ceil" | "floor" if args.len() == 1 => {
                ctx.note(format!("fn:{n}"), Tier::Exact, "", None)?;
                Ok(format!("{}({})", n.to_uppercase(), args[0]))
            }
            "strpos" if args.len() == 2 => {
                ctx.note(
                    "fn:strpos",
                    Tier::Conditional,
                    "INSTR compares by the column collation: exact only under a binary (_bin) collation",
                    Some(Allowance::TextCollation),
                )?;
                Ok(format!("INSTR({}, {})", args[0], args[1]))
            }
            "starts_with" if args.len() == 2 => {
                ctx.note(
                    "fn:starts_with",
                    Tier::Conditional,
                    "-> (INSTR(s, p) = 1): INSTR compares by the column collation, exact only under a binary (_bin) collation",
                    Some(Allowance::TextCollation),
                )?;
                Ok(format!("(INSTR({}, {}) = 1)", args[0], args[1]))
            }
            // MySQL ASCII() and ORD() read the first BYTE (MariaDB ORD() a byte-composed number);
            // PostgreSQL returns the code point. UTF-32 hex is the code point.
            "ascii" if args.len() == 1 => {
                ctx.note(
                    "fn:ascii",
                    Tier::Emulated,
                    "-> the code point of the first character via UTF-32 (MySQL ASCII() reads the first byte)",
                    None,
                )?;
                Ok(format!(
                    "CAST(CONV(CONCAT('0', HEX(CONVERT(LEFT({}, 1) USING utf32))), 16, 10) AS UNSIGNED)",
                    args[0]
                ))
            }
            // A literal code point is written as the exact UTF-8 bytes of its character. A
            // non-literal one is refused: PostgreSQL raises an error for 0, a surrogate or a value
            // past U+10FFFF, and MySQL and MariaDB return NULL or an invalid string.
            "chr" if args.len() == 1 => {
                match unisql_core::target::literal_count(f, 0).and_then(|n| u32::try_from(n).ok()).and_then(char::from_u32) {
                    Some(c) if c != '\0' => {
                        let mut buf = [0u8; 4];
                        let hex: String = c.encode_utf8(&mut buf).bytes().map(|x| format!("{x:02X}")).collect();
                        ctx.note("fn:chr", Tier::Exact, "literal code point written as its UTF-8 bytes", None)?;
                        Ok(format!("CONVERT(0x{hex} USING utf8mb4)"))
                    }
                    _ => Err(ctx.refuse(
                        "fn:chr.args",
                        "only a literal code point from 1 to U+10FFFF that is not a surrogate is translated (PostgreSQL raises an error for others, MySQL returns NULL or an invalid string)",
                        &["use a literal code point"],
                    )),
                }
            }
            // translate(s, from, to) with literal from/to is a chain of REPLACEs when no `from`
            // character repeats and no `to` character is also a `from` character (a chain would
            // re-replace it); a `from` character with no `to` counterpart is deleted.
            "translate" if args.len() == 3 => {
                let lit = |i: usize| match f.args.get(i) {
                    Some(FunctionArg::Expr(Expr::Literal(Literal::String(s)))) => Some(s.clone()),
                    _ => None,
                };
                let (from, to) = (lit(1), lit(2));
                let ok = match (&from, &to) {
                    (Some(fr), Some(t)) => {
                        let fc: Vec<char> = fr.chars().collect();
                        let unique = fc.iter().enumerate().all(|(i, c)| !fc[..i].contains(c));
                        !fc.is_empty() && unique && !t.chars().any(|c| fc.contains(&c))
                    }
                    _ => false,
                };
                if !ok {
                    return Err(ctx.refuse(
                        "fn:translate.args",
                        "only literal from/to strings are translated, where no `from` character repeats and no `to` character is also a `from` character",
                        &["use literal strings, or chain replace() calls"],
                    ));
                }
                ctx.note(
                    "fn:translate",
                    Tier::Conditional,
                    "-> nested REPLACE; REPLACE compares by the column collation: exact only under a binary (_bin) collation",
                    Some(Allowance::TextCollation),
                )?;
                let (fr, t) = (from.unwrap_or_default(), to.unwrap_or_default());
                let mut tc = t.chars();
                let mut out = args[0].clone();
                for c in fr.chars() {
                    let rep = tc.next().map(String::from).unwrap_or_default();
                    out = format!(
                        "REPLACE({out}, {}, {})",
                        self.string_literal(&c.to_string()),
                        self.string_literal(&rep)
                    );
                }
                Ok(out)
            }
            // PostgreSQL to_hex(int) is lowercase hex, two's complement at the argument's width for a
            // negative; MySQL HEX() is uppercase and always 64-bit. A non-negative literal is the
            // case both agree on.
            "to_hex" if args.len() == 1 && unisql_core::target::literal_count(f, 0).is_some() => {
                ctx.note("fn:to_hex", Tier::Exact, "-> LOWER(HEX(n)) for a non-negative integer literal", None)?;
                Ok(format!("LOWER(HEX({}))", args[0]))
            }
            "to_hex" => Err(ctx.refuse(
                "fn:to_hex.args",
                "only a non-negative integer literal is translated (a negative value is two's complement at the argument's width in PostgreSQL, always 64-bit in MySQL)",
                &["use a literal, or format in the application"],
            )),
            // bool_and/every and bool_or over booleans: both engines skip NULLs and return NULL for no
            // rows. A MySQL boolean is the integer 0/1, so MIN is AND and MAX is OR; the result comes
            // back as an integer, not a boolean.
            "bool_and" | "every" | "bool_or" if args.len() == 1 => {
                ctx.note(
                    format!("fn:{n}"),
                    Tier::Conditional,
                    "-> MIN/MAX over the 0/1 integer a MySQL boolean is; the result is an integer, not a boolean",
                    Some(Allowance::BooleanAsInteger),
                )?;
                let func = if n == "bool_or" { "MAX" } else { "MIN" };
                Ok(format!("{func}({}{})", if f.distinct { "DISTINCT " } else { "" }, args[0]))
            }
            // PostgreSQL div(y, x) is the truncated quotient (toward zero, numeric); MySQL DIV is the
            // same for integers and for decimals (9.5 DIV 2 = 4). Only a zero divisor differs.
            "div" if args.len() == 2 => {
                ctx.note(
                    "fn:div",
                    Tier::Conditional,
                    "-> (y DIV x); division by zero is NULL (with a warning) on MySQL and an error on PostgreSQL",
                    Some(Allowance::DivisionByZeroIsNull),
                )?;
                // DIV binds tighter than + and -, so an operand that is itself an expression is parenthesised.
                Ok(format!("(({}) DIV ({}))", args[0], args[1]))
            }
            // Trigonometry on double precision: the same function in both, no domain error for these
            // (asin/acos/ln/sqrt are left out: PostgreSQL raises, MySQL returns NULL).
            "degrees" | "radians" | "sin" | "cos" | "tan" | "atan" if args.len() == 1 => {
                ctx.note(format!("fn:{n}"), Tier::Exact, "", None)?;
                Ok(format!("{}({})", n.to_uppercase(), args[0]))
            }
            "atan2" if args.len() == 2 => {
                ctx.note("fn:atan2", Tier::Exact, "", None)?;
                Ok(format!("ATAN2({}, {})", args[0], args[1]))
            }
            // PostgreSQL stddev/variance are the sample forms; MySQL's STDDEV and VARIANCE are the
            // population forms, so the explicit name is written. `+ 0e0` keeps MariaDB from rounding.
            "var_pop" | "var_samp" | "variance" | "stddev_pop" | "stddev_samp" | "stddev"
                if args.len() == 1 && !f.distinct && !matches!(ctx.source, "mysql" | "mariadb" | "sqlite") =>
            {
                let name = match n {
                    "variance" => "VAR_SAMP".to_string(),
                    "stddev" => "STDDEV_SAMP".to_string(),
                    other => other.to_uppercase(),
                };
                ctx.note(
                    format!("fn:{n}"),
                    Tier::Emulated,
                    "-> the same statistic in double precision, about 15 significant digits",
                    None,
                )?;
                Ok(format!("{name}(({}) + 0e0)", args[0]))
            }
            "pi" if args.is_empty() => {
                ctx.note("fn:pi", Tier::Exact, "", None)?;
                Ok("PI()".to_string())
            }
            "bit_length" if args.len() == 1 => {
                ctx.note(format!("fn:{n}"), Tier::Exact, "", None)?;
                Ok(format!("{}({})", n.to_uppercase(), args[0]))
            }
            // PostgreSQL trunc(x[, places]) cuts toward zero; MySQL TRUNCATE(x, places) does too,
            // for negative places as well.
            "trunc" if matches!(args.len(), 1 | 2) => {
                ctx.note(format!("fn:{n}"), Tier::Exact, "-> TRUNCATE(x, places)", None)?;
                let places = args.get(1).map_or("0", String::as_str);
                Ok(format!("TRUNCATE({}, {places})", args[0]))
            }
            // SQLite's clock is UTC; `CURRENT_DATE` and `NOW()` here are in the session time zone.
            "current_date" if ctx.source == "sqlite" => {
                ctx.note("fn:current_date", Tier::Exact, "the UTC date", None)?;
                Ok("UTC_DATE()".to_string())
            }
            "now" if ctx.source == "sqlite" && args.is_empty() => {
                ctx.note("fn:now", Tier::Exact, "the UTC time, whole seconds", None)?;
                Ok("UTC_TIMESTAMP()".to_string())
            }
            "current_date" => {
                ctx.note("fn:current_date", Tier::Exact, "the date in the session time zone", None)?;
                Ok("CURRENT_DATE".to_string())
            }
            "now" if ctx.epoch_now => {
                ctx.note(
                    "fn:now",
                    Tier::Conditional,
                    "-> UNIX_TIMESTAMP(): whole seconds, read at statement start rather than transaction start",
                    Some(Allowance::EpochNowIsStatementStart),
                )?;
                Ok("UNIX_TIMESTAMP()".to_string())
            }
            "now" => {
                ctx.note(
                    "fn:now",
                    Tier::Conditional,
                    "-> NOW(): a DATETIME without time-zone semantics, in the session time zone",
                    Some(Allowance::NowAsText),
                )?;
                Ok("NOW()".to_string())
            }
            // A MySQL/MariaDB source's own SUBSTRING is the identity (its start-position rules are
            // the target's too).
            "substr" | "substring" if matches!(ctx.source, "mysql" | "mariadb") => {
                ctx.note("fn:substr", Tier::Exact, "", None)?;
                Ok(call("substring", args))
            }
            // A literal start >= 1 and a literal length >= 0 are the cases both engines agree on.
            "substr" | "substring"
                if matches!(args.len(), 2 | 3)
                    && unisql_core::target::literal_count(f, 1).is_some_and(|p| p >= 1)
                    && (args.len() == 2 || unisql_core::target::literal_count(f, 2).is_some()) =>
            {
                ctx.note(
                    "fn:substr",
                    Tier::Exact,
                    "literal start >= 1 and literal length >= 0",
                    None,
                )?;
                Ok(call("substring", args))
            }
            "substr" | "substring" => Err(ctx.refuse(
                "fn:substr.args",
                "a start before 1, a negative length or a non-literal start/length behaves differently (PostgreSQL clips the length, MySQL returns '')",
                &["use a literal start >= 1 and a literal length >= 0"],
            )),
            // PostgreSQL and SQLite concat() skip NULLs, as CONCAT_WS('', ..) does; MySQL CONCAT()
            // does not. Only text arguments: a boolean or number is formatted differently.
            "concat"
                if matches!(ctx.source, "postgres" | "sqlite")
                    && !f.args.is_empty()
                    && f.args.iter().all(|a| match a {
                        FunctionArg::Expr(e @ Expr::Column(_)) => ctx.scopes.is_text_column(e),
                        FunctionArg::Expr(Expr::Literal(Literal::String(_))) => true,
                        _ => false,
                    }) =>
            {
                ctx.note(
                    "fn:concat.text",
                    Tier::Exact,
                    "-> CONCAT_WS('', ..), which skips NULLs; every argument is a string literal or a column the schema says is text",
                    None,
                )?;
                Ok(format!("CONCAT_WS('', {})", args.join(", ")))
            }
            "concat" => Err(ctx.refuse(
                "fn:concat",
                "the source's concat() ignores NULLs and formats non-text values its own way; MySQL CONCAT() returns NULL if any argument is NULL",
                &["pass a Schema that says the columns are text, or use the || operator"],
            )),
            "make_interval" => Err(ctx.refuse(
                "fn:make_interval.standalone",
                "only `timestamp +/- make_interval(secs|mins|hours|days|weeks => ..)` is translated",
                &[],
            )),
            // PostgreSQL text functions whose result agrees with MySQL's for the forms below
            // (differential cases `string_functions`, `left_right`, `lpad_rpad`).
            "reverse" if args.len() == 1 => {
                ctx.note("fn:reverse", Tier::Exact, "", None)?;
                Ok(call(n, args))
            }
            "repeat" if args.len() == 2 => {
                ctx.note("fn:repeat", Tier::Exact, "", None)?;
                Ok(call(n, args))
            }
            "concat_ws" if args.len() >= 2 => {
                ctx.note("fn:concat_ws", Tier::Exact, "", None)?;
                Ok(call(n, args))
            }
            // A negative count means "all but the last |n|" in PostgreSQL and '' in MySQL.
            "left" | "right"
                if args.len() == 2 && unisql_core::target::literal_count(f, 1).is_some() =>
            {
                ctx.note(format!("fn:{n}"), Tier::Exact, "literal count >= 0", None)?;
                Ok(call(n, args))
            }
            "left" | "right" if args.len() == 2 => Err(ctx.refuse(
                &format!("fn:{n}.length"),
                "a negative count means 'all but the last |n|' in PostgreSQL and '' in MySQL",
                &["use a literal non-negative count"],
            )),
            // A negative length is '' in PostgreSQL and NULL in MySQL; an empty pad pads nothing in
            // PostgreSQL and gives NULL in MySQL.
            "lpad" | "rpad"
                if args.len() == 3
                    && unisql_core::target::literal_count(f, 1).is_some()
                    && unisql_core::target::literal_nonempty_string(f, 2) =>
            {
                ctx.note(
                    format!("fn:{n}"),
                    Tier::Exact,
                    "literal length >= 0 and literal non-empty pad",
                    None,
                )?;
                Ok(call(n, args))
            }
            "lpad" | "rpad" => Err(ctx.refuse(
                "fn:lpad.args",
                "a negative length or an empty pad behaves differently (PostgreSQL '' / unpadded, MySQL NULL)",
                &["use a literal non-negative length and a literal non-empty pad"],
            )),
            // PostgreSQL gives '' past the last field; SUBSTRING_INDEX gives the last field, so the
            // field count is compared first. The string is written three times, so it may not hold a
            // positional `?` (it would be bound once).
            "split_part"
                if args.len() == 3
                    && unisql_core::target::literal_count(f, 2).is_some_and(|k| k >= 1)
                    && unisql_core::target::literal_nonempty_string(f, 1) =>
            {
                let (s, d, k) = (&args[0], &args[1], &args[2]);
                if s.contains('?') {
                    return Err(ctx.refuse(
                        "fn:split_part.parameter",
                        "the string is written three times, and a positional ? binds once",
                        &["split a column or a literal, or split in the application"],
                    ));
                }
                // REPLACE and SUBSTRING_INDEX match bytewise whatever the collation (observed under
                // utf8mb4_0900_ai_ci and utf8mb4_general_ci), as PostgreSQL's does.
                ctx.note(
                    "fn:split_part",
                    Tier::Exact,
                    "literal field >= 1 and literal non-empty delimiter",
                    None,
                )?;
                Ok(format!(
                    "IF({k} > (CHAR_LENGTH({s}) - CHAR_LENGTH(REPLACE({s}, {d}, ''))) / CHAR_LENGTH({d}) + 1, '', SUBSTRING_INDEX(SUBSTRING_INDEX({s}, {d}, {k}), {d}, -1))"
                ))
            }
            "split_part" => Err(ctx.refuse(
                "fn:split_part.args",
                "a zero or negative field, or an empty delimiter, behaves differently (PostgreSQL error or counts from the end)",
                &["use a literal field >= 1 and a literal non-empty delimiter"],
            )),
            other => Err(ctx.refuse(
                &format!("fn:{other}"),
                "no verified mapping for this function on MySQL/MariaDB yet",
                &["add a mapping with a differential test"],
            )),
        }
    }

    fn cast(&self, expr: &str, ty: &SqlType, ctx: &mut Ctx) -> R<String> {
        let name = match ty {
            SqlType::SmallInt | SqlType::Integer | SqlType::BigInt => "SIGNED".to_string(),
            SqlType::Real | SqlType::Double => "DOUBLE".to_string(),
            SqlType::Numeric {
                precision: Some(p),
                scale,
            } => format!("DECIMAL({p}, {})", scale.unwrap_or(0)),
            SqlType::Varchar(Some(n)) => format!("CHAR({n})"),
            SqlType::Text | SqlType::Varchar(None) => "CHAR".to_string(),
            SqlType::Date => "DATE".to_string(),
            SqlType::Timestamp { with_tz: false } => "DATETIME".to_string(),
            other => {
                return Err(ctx.refuse(
                    &format!("cast.to_{}", other.leaf()),
                    &format!("CAST to {other:?} has no MySQL equivalent that preserves meaning"),
                    &["store the value in a column of the right type and convert in the application"],
                ));
            }
        };
        ctx.note(
            format!("cast.to_{}", ty.leaf()),
            Tier::Conditional,
            "MySQL casts leniently: a malformed value becomes 0 or a prefix (with a warning) instead of an error",
            Some(Allowance::LenientCast),
        )?;
        Ok(format!("CAST({expr} AS {name})"))
    }

    fn rewrite_query(&self, q: &Query, ctx: &mut Ctx) -> R<Option<Query>> {
        if let SetExpr::Select(s) = &q.body
            && matches!(s.distinct, Distinct::On(_))
        {
            return match rewrite::distinct_on_via_window(q) {
                Ok(q2) => {
                    ctx.note(
                        "distinct_on",
                        Tier::Emulated,
                        "row_number() OVER (PARTITION BY keys ORDER BY ..) = 1 in a derived table",
                        None,
                    )?;
                    Ok(Some(q2))
                }
                Err(c) => Err(ctx.refuse(c.leaf, &c.why, &["list the columns explicitly"])),
            };
        }
        Ok(None)
    }

    fn feature(&self, name: &'static str, ctx: &mut Ctx) -> R<()> {
        match name {
            "window_function" => ctx.note(
                name,
                Tier::Exact,
                "requires MySQL >= 8.0 / MariaDB >= 10.2",
                None,
            ),
            "recursive_cte" => ctx.note(
                name,
                Tier::Exact,
                "requires MySQL >= 8.0 / MariaDB >= 10.2",
                None,
            ),
            "filter_clause" => Err(ctx.refuse(
                "filter_clause",
                "MySQL has no FILTER (WHERE ..) on aggregates",
                &["use SUM(CASE WHEN .. THEN 1 ELSE 0 END)"],
            )),
            "named_arg" => Err(ctx.refuse(
                "named_arg",
                "MySQL functions have no named-argument notation",
                &[],
            )),
            "lateral" => match self.flavor {
                Flavor::MariaDb => Err(ctx.refuse(
                    "lateral",
                    "MariaDB has no LATERAL: a subquery in FROM cannot refer to the tables to its left",
                    &["rewrite as a correlated subquery in the select list, or a window function over a join"],
                )),
                Flavor::MySql => ctx.note(name, Tier::Exact, "requires MySQL >= 8.0.14", None),
            },
            _ => ctx.note(name, Tier::Exact, "", None),
        }
    }

    fn trim(&self, side: TrimSide, expr: &str, chars: Option<&str>, ctx: &mut Ctx) -> R<String> {
        // PostgreSQL's trim characters are a SET; MySQL's remstr is a STRING removed repeatedly.
        // They agree only for a single character.
        if let Some(c) = chars {
            let single = c.len() == 3 && c.starts_with('\'') && c.ends_with('\'');
            if !single {
                return Err(ctx.refuse(
                    "trim.multi_char",
                    "PostgreSQL trims a set of characters, MySQL a repeated string: they agree only for one character",
                    &["use a single-character literal"],
                ));
            }
        }
        ctx.note("trim", Tier::Exact, "", None)?;
        let kw = match side {
            TrimSide::Both => "BOTH",
            TrimSide::Leading => "LEADING",
            TrimSide::Trailing => "TRAILING",
        };
        Ok(match chars {
            Some(c) => format!("TRIM({kw} {c} FROM {expr})"),
            None => format!("TRIM({kw} FROM {expr})"),
        })
    }

    fn interval_arith(
        &self,
        minus: bool,
        left: &str,
        parts: &[(String, String)],
        ctx: &mut Ctx,
    ) -> R<Option<String>> {
        let mut out = left.to_string();
        for (unit, value) in parts {
            let (u, mult) = match unit.as_str() {
                "secs" => ("SECOND", None),
                "mins" => ("MINUTE", None),
                "hours" => ("HOUR", None),
                "days" => ("DAY", None),
                "weeks" => ("DAY", Some(7)),
                other => {
                    return Err(ctx.refuse(
                        if matches!(other, "months" | "years") {
                            "fn:make_interval.month_year"
                        } else {
                            "fn:make_interval"
                        },
                        &format!("make_interval({other} => ..): month/year arithmetic differs between the engines"),
                        &[],
                    ));
                }
            };
            let v = match mult {
                Some(m) => format!("({value}) * {m}"),
                None => value.clone(),
            };
            out = format!(
                "({out} {} INTERVAL ({v}) {u})",
                if minus { "-" } else { "+" }
            );
        }
        ctx.note(
            "interval_arithmetic",
            Tier::Conditional,
            "timestamp +/- make_interval(..) becomes DATETIME +/- INTERVAL: no time-zone semantics",
            Some(Allowance::TimestampArithmeticAsText),
        )?;
        Ok(Some(out))
    }

    fn json_access(&self, text: bool, lhs: &str, rhs: &str, ctx: &mut Ctx) -> R<String> {
        let leaf = if text { "json_get_text" } else { "json_get" };
        // A document holding a positional `?` cannot be written more than once.
        let refuse_param = |ctx: &mut Ctx| {
            ctx.refuse(
                &format!("{leaf}.parameter"),
                "the document is written twice, and a positional ? binds once",
                &["extract from a column, or in the application"],
            )
        };
        // A plain literal key becomes a path ('$."key"'); a parameter is no path.
        let key = rhs
            .strip_prefix('\'')
            .and_then(|r| r.strip_suffix('\''))
            .filter(|k| {
                !k.is_empty()
                    && k.chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ' ' | '-'))
            });
        // An integer literal index: PostgreSQL gives NULL on an object, counts a negative index from
        // the end, and reads a scalar as a one-element array (index 0 or -1 is the scalar itself).
        // MySQL reads `$[0]` of an object as the object, so the type is tested first.
        let signed = rhs
            .strip_prefix('(')
            .and_then(|r| r.strip_suffix(')'))
            .unwrap_or(rhs);
        let index = signed
            .strip_prefix('-')
            .unwrap_or(signed)
            .chars()
            .all(|c| c.is_ascii_digit())
            .then(|| signed.parse::<i64>().ok())
            .flatten()
            .filter(|n| n.abs() < 1_000_000_000);
        let value = if let Some(key) = key {
            format!("JSON_EXTRACT({lhs}, '$.\"{key}\"')")
        } else if let Some(n) = index {
            if lhs.contains('?') {
                return Err(refuse_param(ctx));
            }
            let path = match n {
                0.. => format!("$[{n}]"),
                -1 => "$[last]".to_string(),
                _ => format!("$[last-{}]", -n - 1),
            };
            let array = format!("JSON_EXTRACT({lhs}, '{path}')");
            if matches!(n, 0 | -1) {
                format!(
                    "CASE JSON_TYPE({lhs}) WHEN 'ARRAY' THEN {array} WHEN 'OBJECT' THEN NULL ELSE {lhs} END"
                )
            } else {
                format!("IF(JSON_TYPE({lhs}) = 'ARRAY', {array}, NULL)")
            }
        } else {
            return Err(ctx.refuse(
                &format!("{leaf}.key"),
                "only a literal key of letters, digits, '_', '-' and spaces, or an integer literal index, is translated to a MySQL path",
                &["use a literal key such as data->'name'"],
            ));
        };
        if !text {
            ctx.note(leaf, Tier::Exact, "", None)?;
            return Ok(value);
        }
        // A JSON null is SQL NULL under PostgreSQL's ->> but the text 'null' after JSON_UNQUOTE; the
        // document is therefore written twice, so it may not hold a positional `?`.
        if lhs.contains('?') {
            return Err(refuse_param(ctx));
        }
        ctx.note(leaf, Tier::Exact, "", None)?;
        Ok(format!(
            "IF(JSON_TYPE({value}) = 'NULL', NULL, JSON_UNQUOTE({value}))"
        ))
    }

    fn json_path_access(&self, text: bool, lhs: &str, rhs: &str, ctx: &mut Ctx) -> R<String> {
        let leaf = if text { "json_path_text" } else { "json_path" };
        // Only a literal '{a,b}' of plain keys becomes a path ('$."a"."b"'). A numeric element is an
        // array index on an array and a key on an object under PostgreSQL, which no one MySQL path
        // reproduces, so it is refused with the parameters and expressions.
        let keys: Option<Vec<&str>> = rhs
            .strip_prefix('\'')
            .and_then(|r| r.strip_suffix('\''))
            .and_then(|r| r.strip_prefix('{'))
            .and_then(|r| r.strip_suffix('}'))
            .map(|r| r.split(',').collect::<Vec<_>>())
            .filter(|ks| {
                ks.iter().all(|k| {
                    !k.is_empty()
                        && k.chars().any(|c| !c.is_ascii_digit())
                        && k.chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                })
            });
        let Some(keys) = keys else {
            return Err(ctx.refuse(
                &format!("{leaf}.key"),
                "only a literal path '{a,b}' of keys made of letters, digits, '_' and '-' (not all digits) is translated to a MySQL path",
                &["use a literal path such as data #> '{a,b}', or chain -> with literal keys"],
            ));
        };
        let path = keys.iter().map(|k| format!(".\"{k}\"")).collect::<String>();
        let value = format!("JSON_EXTRACT({lhs}, '${path}')");
        if !text {
            ctx.note(leaf, Tier::Exact, "", None)?;
            return Ok(value);
        }
        if lhs.contains('?') {
            return Err(ctx.refuse(
                &format!("{leaf}.parameter"),
                "the document is written twice, and a positional ? binds once",
                &["extract from a column, or in the application"],
            ));
        }
        ctx.note(leaf, Tier::Exact, "", None)?;
        Ok(format!(
            "IF(JSON_TYPE({value}) = 'NULL', NULL, JSON_UNQUOTE({value}))"
        ))
    }

    fn group_by_rollup(&self, keys: &[String], ctx: &mut Ctx) -> R<String> {
        ctx.note("group_by.rollup", Tier::Exact, "", None)?;
        Ok(format!("{} WITH ROLLUP", keys.join(", ")))
    }

    fn distinct_on(&self, ctx: &mut Ctx) -> R<()> {
        // Reached only if a DISTINCT ON survived rewrite_query, which it cannot.
        Err(ctx.refuse("distinct_on", "unexpected DISTINCT ON", &[]))
    }

    fn at_time_zone(&self, ctx: &mut Ctx) -> R<()> {
        Err(ctx.refuse(
            "at_time_zone",
            "MySQL/MariaDB convert zones with CONVERT_TZ, which needs loaded time-zone tables and converts from the session zone, not from timestamptz to a timestamp",
            &["convert in the application, or store UTC"],
        ))
    }

    fn array_subquery(&self, ctx: &mut Ctx) -> R<()> {
        Err(ctx.refuse(
            "array_subquery",
            "MySQL/MariaDB has no array type",
            &["select the rows and collect them in the application"],
        ))
    }

    fn null_safe_eq(&self, lhs: &str, rhs: &str, ctx: &mut Ctx) -> R<String> {
        ctx.note("null_safe_eq", Tier::Exact, "", None)?;
        Ok(format!("{lhs} <=> {rhs}"))
    }

    /// Verified on MySQL 8.4 and MariaDB 11.4 against PostgreSQL's results: year, month, day, hour
    /// and minute are the same fields of the same value; the epoch of a timestamp is
    /// `UNIX_TIMESTAMP` in whole seconds. Other fields (dow, week, second with its fraction ...) and
    /// the epoch of an interval have no verified mapping.
    /// `SYSDATE(3)` is read at the call (not at statement start, unlike `NOW()`), as
    /// `clock_timestamp()` is.
    fn epoch_of_clock(&self, ctx: &mut Ctx) -> R<String> {
        ctx.note("extract.epoch", Tier::Exact, "", None)?;
        Ok("UNIX_TIMESTAMP(SYSDATE(3))".to_string())
    }

    fn extract(&self, field: &str, expr: &str, interval: bool, ctx: &mut Ctx) -> R<String> {
        let leaf = unisql_core::target::extract_leaf(field, interval);
        match field {
            "year" | "month" | "day" | "hour" | "minute" => {
                let (tier, note) = zoned(ctx, "", UTC_SESSION);
                ctx.note(leaf, tier, note, None)?;
                Ok(format!("EXTRACT({} FROM {expr})", field.to_uppercase()))
            }
            // DAYOFWEEK is 1 = Sunday, WEEKDAY is 0 = Monday; WEEK(x, 3) is the ISO 8601 week.
            "dow" | "isodow" | "doy" | "quarter" | "week" => {
                let (tier, note) = zoned(ctx, "", UTC_SESSION);
                ctx.note(leaf, tier, note, None)?;
                Ok(match field {
                    "dow" => format!("(DAYOFWEEK({expr}) - 1)"),
                    "isodow" => format!("(WEEKDAY({expr}) + 1)"),
                    "doy" => format!("DAYOFYEAR({expr})"),
                    "quarter" => format!("QUARTER({expr})"),
                    _ => format!("WEEK({expr}, 3)"),
                })
            }
            "epoch" if !interval => {
                ctx.note(
                    leaf,
                    Tier::Conditional,
                    "UNIX_TIMESTAMP gives whole seconds; PostgreSQL's epoch has the fraction",
                    Some(Allowance::EpochWholeSeconds),
                )?;
                Ok(format!("UNIX_TIMESTAMP({expr})"))
            }
            _ => Err(ctx.refuse(
                &leaf,
                &format!("MySQL/MariaDB: no verified mapping for EXTRACT({field} ..) yet"),
                &["compute the field in the application"],
            )),
        }
    }

    /// Seconds between two timestamps: microsecond difference over a million (the fraction is kept).
    fn epoch_of_difference(&self, a: &str, b: &str, ctx: &mut Ctx) -> R<Option<String>> {
        ctx.note(
            "extract.epoch.interval",
            Tier::Exact,
            "TIMESTAMPDIFF in microseconds",
            None,
        )?;
        Ok(Some(format!(
            "(TIMESTAMPDIFF(MICROSECOND, {b}, {a}) / 1000000)"
        )))
    }

    fn array_literal(&self, _items: &[String], ctx: &mut Ctx) -> R<String> {
        Err(ctx.refuse(
            "array_literal",
            "MySQL/MariaDB has no array type",
            &["use an IN (..) list, or a JSON array"],
        ))
    }

    fn series_as_recursive_cte(&self) -> bool {
        true
    }

    fn table_function(&self, name: &str, ctx: &mut Ctx) -> R<()> {
        Err(ctx.refuse(
            &format!("table_function.{name}"),
            &format!(
                "MySQL/MariaDB has no verified mapping for the table-valued function {name}()"
            ),
            &["generate the rows in the application, or use a recursive CTE for generate_series"],
        ))
    }

    fn data_modifying_cte(&self, ctx: &mut Ctx) -> R<()> {
        Err(ctx.refuse(
            "cte.data_modifying",
            "MySQL/MariaDB has no data-modifying CTE (WITH x AS (INSERT/UPDATE/DELETE ..)): probed, a syntax error",
            &["run the statements separately in one transaction"],
        ))
    }

    /// Probed: MySQL 8.4 has `WITH .. UPDATE|DELETE` but not `WITH .. INSERT` (the WITH goes inside
    /// the INSERT's SELECT there); MariaDB 11.4 has none of the three.
    fn with_statement(&self, kind: StmtKind, ctx: &mut Ctx) -> R<()> {
        let refused = match self.flavor {
            Flavor::MariaDb => true,
            Flavor::MySql => kind == StmtKind::Insert,
        };
        if refused {
            return Err(ctx.refuse(
                unisql_core::target::with_leaf(kind),
                &format!(
                    "{} has no WITH before this statement (probed: a syntax error)",
                    if self.flavor == Flavor::MariaDb {
                        "MariaDB"
                    } else {
                        "MySQL"
                    }
                ),
                &["put the WITH inside the INSERT's SELECT, or use a derived table"],
            ));
        }
        ctx.note(unisql_core::target::with_leaf(kind), Tier::Exact, "", None)
    }

    fn values_row_keyword(&self) -> &'static str {
        match self.flavor {
            Flavor::MySql => "ROW",
            Flavor::MariaDb => "",
        }
    }

    fn shared_lock_clause(&self) -> &'static str {
        if self.flavor == Flavor::MariaDb {
            " LOCK IN SHARE MODE"
        } else {
            " FOR SHARE"
        }
    }

    fn row_lock(&self, lock: &RowLockClause, ctx: &mut Ctx) -> R<()> {
        if self.flavor == Flavor::MariaDb {
            // Probed on MariaDB 11.4: `FOR SHARE` and `FOR UPDATE OF t` are syntax errors there.
            if lock.of.is_some() {
                return Err(ctx.refuse(
                    "row_lock.of",
                    "MariaDB has no OF <table> in a locking clause",
                    &["lock all tables of the query, or split the query"],
                ));
            }
        }
        unisql_core::target::note_row_lock_leaves(lock, ctx)
    }

    fn returning(&self, kind: StmtKind, ctx: &mut Ctx) -> R<()> {
        match (self.flavor, kind) {
            (Flavor::MariaDb, StmtKind::Update) => Err(ctx.refuse(
                "returning.update",
                "MariaDB supports RETURNING on INSERT and DELETE only, not on UPDATE",
                &["run the UPDATE, then SELECT the rows back in the same transaction"],
            )),
            (Flavor::MariaDb, _) => ctx.note(
                "returning",
                Tier::Exact,
                "MariaDB >= 10.5 for INSERT and DELETE",
                None,
            ),
            (Flavor::MySql, _) => Err(ctx.refuse(
                "returning",
                "MySQL has no RETURNING clause",
                &[
                    "select the row back with a second statement",
                    "use MariaDB >= 10.5 for INSERT/DELETE",
                ],
            )),
        }
    }

    fn needs_conflict_key(&self) -> bool {
        false
    }

    fn upsert_where_as_if(&self) -> bool {
        true
    }

    fn replace_keyword(&self) -> Option<&'static str> {
        Some("REPLACE INTO")
    }

    fn upsert_clause(
        &self,
        _conflict_cols: &[String],
        do_nothing: bool,
        set: &str,
        where_: Option<&str>,
        first_insert_col: &str,
        ctx: &mut Ctx,
    ) -> R<String> {
        if where_.is_some() {
            // The printer folds the WHERE into SET (`upsert_where_as_if`) and passes none.
            return Err(ctx.refuse(
                "upsert_where",
                "ON DUPLICATE KEY UPDATE has no WHERE clause",
                &["move the condition into the SET expressions with IF()/CASE"],
            ));
        }
        ctx.note(
            "upsert",
            Tier::Conditional,
            "ON DUPLICATE KEY UPDATE fires on ANY unique key, not the stated conflict target",
            Some(Allowance::UpsertAnyUniqueKey),
        )?;
        if do_nothing {
            if first_insert_col.is_empty() {
                return Err(ctx.refuse(
                    "upsert",
                    "DO NOTHING needs at least one inserted column",
                    &[],
                ));
            }
            Ok(format!(
                " ON DUPLICATE KEY UPDATE {first_insert_col} = {first_insert_col}"
            ))
        } else {
            Ok(format!(" ON DUPLICATE KEY UPDATE {set}"))
        }
    }

    fn excluded_ref(&self, column_quoted: &str) -> String {
        format!("VALUES({column_quoted})")
    }

    fn limit_offset(&self, limit: Option<&str>, offset: Option<&str>, ctx: &mut Ctx) -> R<String> {
        match (limit, offset) {
            (None, None) => Ok(String::new()),
            (Some(l), None) => {
                ctx.note("limit", Tier::Exact, "", None)?;
                Ok(format!(" LIMIT {l}"))
            }
            (Some(l), Some(o)) => {
                ctx.note("limit", Tier::Exact, "", None)?;
                ctx.note("offset", Tier::Exact, "", None)?;
                Ok(format!(" LIMIT {l} OFFSET {o}"))
            }
            (None, Some(o)) => {
                ctx.note(
                    "offset",
                    Tier::Emulated,
                    "MySQL requires LIMIT with OFFSET; 2^64-1 means unbounded",
                    None,
                )?;
                Ok(format!(" LIMIT 18446744073709551615 OFFSET {o}"))
            }
        }
    }

    fn order_item(&self, expr: &str, desc: bool, nulls_first: bool, ctx: &mut Ctx) -> R<String> {
        if ctx.order_non_text {
            ctx.note("order_by", Tier::Exact, "non-text column", None)?;
        } else {
            ctx.note(
                "order_by",
                Tier::Conditional,
                "text ordering follows the column collation",
                Some(Allowance::TextCollation),
            )?;
        }
        let dir = if desc { " DESC" } else { "" };
        // MySQL: NULL is the smallest value (first ascending, last descending).
        if nulls_first == !desc {
            ctx.note("null_ordering", Tier::Exact, "", None)?;
            return Ok(format!("{expr}{dir}"));
        }
        if expr.contains('?') {
            // The expression is printed twice below; a positional `?` would be bound once.
            return Err(ctx.refuse(
                "null_ordering",
                "NULL placement is emulated by repeating the sort expression, which contains a parameter",
                &["write ORDER BY (x IS NULL), x explicitly"],
            ));
        }
        ctx.note(
            "null_ordering",
            Tier::Emulated,
            "NULLS FIRST/LAST emulated with a leading (expr IS NULL) sort key",
            None,
        )?;
        let lead = if nulls_first { " DESC" } else { "" };
        Ok(format!("({expr} IS NULL){lead}, {expr}{dir}"))
    }

    fn binary_override(
        &self,
        op: BinaryOp,
        l: &str,
        r: &str,
        numeric: bool,
        ctx: &mut Ctx,
    ) -> R<Option<String>> {
        match op {
            BinaryOp::Concat => {
                ctx.note(
                    "concat",
                    Tier::Exact,
                    "|| is OR in MySQL, so CONCAT() is used",
                    None,
                )?;
                Ok(Some(format!("CONCAT({l}, {r})")))
            }
            BinaryOp::IntDivide => {
                ctx.note("division_integer", Tier::Exact, "DIV", None)?;
                Ok(Some(format!("{l} DIV {r}")))
            }
            BinaryOp::BitXor => Ok(Some(format!("{l} ^ {r}"))),
            BinaryOp::Xor => Ok(Some(format!("{l} XOR {r}"))),
            // A MySQL/MariaDB source's `/` is already MySQL division (exact decimal).
            BinaryOp::Divide if matches!(ctx.source, "mysql" | "mariadb") => Ok(None),
            BinaryOp::Divide => {
                let _ = numeric;
                let is_fraction = |s: &str| {
                    let s = s
                        .trim()
                        .trim_start_matches('(')
                        .trim_end_matches(')')
                        .trim();
                    s.chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit() || c == '.')
                        && s.contains(['.', 'e', 'E'])
                        && s.parse::<f64>().is_ok()
                };
                if is_fraction(l) || is_fraction(r) {
                    return Err(ctx.refuse(
                        "division_decimal_literal",
                        "a decimal literal operand: DIV would truncate it to an integer",
                        &["cast the operands to the type you want, or write the division for MySQL explicitly"],
                    ));
                }
                ctx.note(
                    "division_integer",
                    Tier::Conditional,
                    "/ yields a DECIMAL in MySQL; DIV is integer division, valid only if both operands are integers",
                    Some(Allowance::IntegerDivisionAssumed),
                )?;
                Ok(Some(format!("{l} DIV {r}")))
            }
            _ => Ok(None),
        }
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
            if matches!(ctx.source, "mysql" | "mariadb") {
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
            return ctx.note("xor", Tier::Exact, "", None);
        }
        match op {
            BinaryOp::Divide | BinaryOp::Modulo => ctx.note(
                "division",
                Tier::Conditional,
                "division/modulo by zero is NULL (with a warning) on MySQL and an error on PostgreSQL",
                Some(Allowance::DivisionByZeroIsNull),
            ),
            BinaryOp::Eq | BinaryOp::NotEq | BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq
                if !numeric =>
            {
                ctx.note(
                    "text_comparison",
                    Tier::Conditional,
                    "text comparison follows the column collation (case-insensitive by default in MySQL)",
                    Some(Allowance::TextCollation),
                )
            }
            _ => Ok(()),
        }
    }

    fn array_membership(
        &self,
        lhs: &str,
        ph: &str,
        negated: bool,
        n: u32,
        ctx: &mut Ctx,
    ) -> R<String> {
        ctx.note(
            "array_param",
            Tier::Conditional,
            "bind the array as JSON text; membership via JSON_CONTAINS(arr, JSON_ARRAY(x)). NULLs are definite",
            Some(Allowance::ArrayNullSemantics),
        )?;
        ctx.bind_array_param(n, ParamBinding::JsonArrayText);
        let not = if negated { "NOT " } else { "" };
        Ok(format!("{not}JSON_CONTAINS({ph}, JSON_ARRAY({lhs}))"))
    }

    fn between(&self, numeric: bool, ctx: &mut Ctx) -> R<()> {
        if numeric {
            return Ok(());
        }
        ctx.note(
            "text_comparison",
            Tier::Conditional,
            "text comparison follows the column collation",
            Some(Allowance::TextCollation),
        )
    }

    fn dml_sources(&self) -> DmlSources {
        DmlSources::Join
    }

    fn dml_limit(&self) -> DmlLimit {
        DmlLimit::Native
    }

    fn nulls_order(&self, _desc: bool, _nulls_first: bool, _ctx: &mut Ctx) -> R<String> {
        Ok(String::new()) // handled in order_item
    }
}
