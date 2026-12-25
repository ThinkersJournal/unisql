// SPDX-License-Identifier: MIT OR Apache-2.0
//! `CREATE TABLE`, from PostgreSQL, MySQL / MariaDB and SQLite `STRICT` tables. Acceptance is by reconstruction: the parsed statement must
//! equal one built from just the parts this reader keeps, so any other clause is refused.

use sqlparser::ast as sp;
use sqlparser::ast::helpers::stmt_create_table::CreateTableBuilder;
use unisql_core::ast::*;

use super::{R, data_type_to_ir, ident, no, rules};

pub(super) fn create_table(ct: sp::CreateTable) -> R<Statement> {
    let sqlite = rules().name == "sqlite";
    let mysql = matches!(rules().name, "mysql" | "mariadb");
    let postgres = rules().name == "postgres";
    if !sqlite && !mysql && !postgres {
        return no(
            "create_table.source",
            "no CREATE TABLE reader for this source",
        );
    }
    let strict = ct
        .sqlite_table_options
        .options
        .contains(&sp::SqliteTableOption::Strict);
    if sqlite && !strict {
        return no(
            "create_table.not_strict",
            "a table that is not STRICT stores any value in any column",
        );
    }
    // `ENGINE = InnoDB` is the one table option kept; it is the default.
    let innodb = mysql
        && (ct.table_options.to_string().replace(' ', "")).eq_ignore_ascii_case("ENGINE=InnoDB");
    let options = if innodb {
        ct.table_options.clone()
    } else {
        sp::CreateTableOptions::None
    };
    // Only `STRICT` is rebuilt, so any other option fails the comparison below.
    let mut sqlite_options = sp::SqliteTableOptions::default();
    if sqlite {
        sqlite_options.leading_comma = ct.sqlite_table_options.leading_comma;
        sqlite_options.options = vec![sp::SqliteTableOption::Strict];
    }
    let plain = CreateTableBuilder::new(ct.name.clone())
        .table_options(options)
        .columns(ct.columns.clone())
        .constraints(ct.constraints.clone())
        .if_not_exists(ct.if_not_exists)
        .sqlite_table_options(sqlite_options)
        .build();
    if plain != ct {
        return no("create_table.clause", "a table option or clause");
    }
    let [part] = ct.name.0.as_slice() else {
        return no("create_table.qualified_name", "a schema-qualified name");
    };
    let Some(name) = part.as_ident() else {
        return no("create_table.qualified_name", "a computed name");
    };
    let mut t = CreateTable {
        name: ident(name),
        if_not_exists: ct.if_not_exists,
        columns: Vec::new(),
        primary_key: Vec::new(),
        unique: Vec::new(),
        foreign_keys: Vec::new(),
    };
    for c in &ct.columns {
        let col = if sqlite {
            sqlite_column(c, &mut t)?
        } else if mysql {
            mysql_column(c, &mut t)?
        } else {
            column(c, &mut t)?
        };
        t.columns.push(col);
    }
    for k in &ct.constraints {
        match k {
            sp::TableConstraint::PrimaryKey(p) => {
                let cols = key_columns(&p.columns, "PRIMARY KEY", &k.to_string())?;
                set_primary_key(&mut t, cols)?;
            }
            sp::TableConstraint::Unique(u) => {
                let cols = key_columns(&u.columns, "UNIQUE", &k.to_string())?;
                t.unique.push(cols);
            }
            sp::TableConstraint::ForeignKey(f)
                if (postgres || mysql) && f.name.is_none() && f.index_name.is_none() =>
            {
                let cols = f.columns.iter().map(ident).collect();
                let key = foreign_key(cols, &f.foreign_table, &f.referred_columns, &k.to_string())?;
                t.foreign_keys.push(key);
            }
            sp::TableConstraint::Check(c)
                if postgres && k.to_string() == format!("CHECK ({})", c.expr) =>
            {
                let written = k.to_string();
                let Some(name) = checked_column(&c.expr) else {
                    return no("create_table.constraint", &written);
                };
                let Some(col) = t.columns.iter_mut().find(|col| col.name == name) else {
                    return no("create_table.constraint", &written);
                };
                column_check(col, &c.expr, &written)?;
            }
            other => return no("create_table.constraint", &other.to_string()),
        }
    }
    let named = (t.primary_key.iter())
        .chain(t.unique.iter().flatten())
        .chain(t.foreign_keys.iter().flat_map(|f| &f.columns));
    for k in named {
        if !t.columns.iter().any(|c| &c.name == k) {
            return no("create_table.constraint", "a key names no column");
        }
    }
    // A single `INTEGER PRIMARY KEY` is the rowid: it assigns itself when omitted or `NULL`.
    if sqlite
        && let [key] = t.primary_key.as_slice()
        && (ct.columns.iter()).any(|c| {
            &ident(&c.name) == key && c.data_type.to_string().eq_ignore_ascii_case("INTEGER")
        })
    {
        let key = key.clone();
        for c in t.columns.iter_mut().filter(|c| c.name == key) {
            if c.default.is_some() {
                return no("create_table.column_option", "a rowid with a default");
            }
            c.identity = true;
        }
    }
    let pk = t.primary_key.clone();
    for c in &mut t.columns {
        c.not_null |= pk.contains(&c.name);
    }
    Ok(Statement::CreateTable(t))
}

/// The column names of a key written with nothing but plain names (`written` is the whole constraint).
fn key_columns(cols: &[sp::IndexColumn], keyword: &str, written: &str) -> R<Vec<String>> {
    let list: Vec<String> = cols.iter().map(ToString::to_string).collect();
    let mut names = Vec::new();
    for c in cols {
        match &c.column.expr {
            sp::Expr::Identifier(i) if c.to_string() == i.to_string() => names.push(ident(i)),
            _ => return no("create_table.constraint", written),
        }
    }
    if written != format!("{keyword} ({})", list.join(", ")) {
        return no("create_table.constraint", written);
    }
    Ok(names)
}

fn set_primary_key(t: &mut CreateTable, cols: Vec<String>) -> R<()> {
    if !t.primary_key.is_empty() {
        return no("create_table.constraint", "two primary keys");
    }
    t.primary_key = cols;
    Ok(())
}

fn column(c: &sp::ColumnDef, t: &mut CreateTable) -> R<ColumnDef> {
    let name = ident(&c.name);
    let serial = match c.data_type.to_string().to_ascii_lowercase().as_str() {
        "serial" => Some(SqlType::Integer),
        "bigserial" => Some(SqlType::BigInt),
        "smallserial" => Some(SqlType::SmallInt),
        _ => None,
    };
    let mut col = ColumnDef {
        name: name.clone(),
        identity: serial.is_some(),
        not_null: serial.is_some(),
        ty: match serial {
            Some(ty) => ty,
            None => data_type_to_ir(&c.data_type)?,
        },
        default: None,
        max_bytes: None,
        checks: Vec::new(),
    };
    for o in &c.options {
        if o.name.is_some() {
            return no("create_table.constraint", "a named constraint");
        }
        let written = o.option.to_string();
        match &o.option {
            sp::ColumnOption::Null => {}
            sp::ColumnOption::NotNull => col.not_null = true,
            sp::ColumnOption::PrimaryKey(_) if written == "PRIMARY KEY" => {
                set_primary_key(t, vec![name.clone()])?;
            }
            sp::ColumnOption::Unique(_) if written == "UNIQUE" => t.unique.push(vec![name.clone()]),
            sp::ColumnOption::Default(e) => col.default = Some(literal(e)?),
            _ if written.eq_ignore_ascii_case("GENERATED BY DEFAULT AS IDENTITY") => {
                col.identity = true;
                col.not_null = true;
            }
            sp::ColumnOption::Check(k) if col.ty == SqlType::Bytes && col.max_bytes.is_none() => {
                col.max_bytes = Some(byte_bound(c, &k.expr, &written)?);
            }
            sp::ColumnOption::Check(k) if written == format!("CHECK ({})", k.expr) => {
                column_check(&mut col, &k.expr, &written)?;
            }
            sp::ColumnOption::ForeignKey(f) => {
                let cols = vec![name.clone()];
                let key = foreign_key(cols, &f.foreign_table, &f.referred_columns, &written)?;
                t.foreign_keys.push(key);
            }
            _ => return no("create_table.column_option", &written),
        }
    }
    if col.identity && col.default.is_some() {
        return no("create_table.column_option", "an identity with a default");
    }
    Ok(col)
}

/// A column of a SQLite `STRICT` table. `INT` and `INTEGER` are 64-bit there.
fn sqlite_column(c: &sp::ColumnDef, t: &mut CreateTable) -> R<ColumnDef> {
    let name = ident(&c.name);
    let ty = match c.data_type.to_string().to_ascii_uppercase().as_str() {
        "INT" | "INTEGER" => SqlType::BigInt,
        "REAL" => SqlType::Double,
        "TEXT" => SqlType::Text,
        "BLOB" => SqlType::Bytes,
        other => return no("data_type", other),
    };
    let mut col = ColumnDef {
        name: name.clone(),
        identity: false,
        not_null: false,
        ty,
        default: None,
        max_bytes: None,
        checks: Vec::new(),
    };
    for o in &c.options {
        if o.name.is_some() {
            return no("create_table.constraint", "a named constraint");
        }
        let written = o.option.to_string();
        match &o.option {
            sp::ColumnOption::Null => {}
            sp::ColumnOption::NotNull => col.not_null = true,
            sp::ColumnOption::PrimaryKey(_) if written == "PRIMARY KEY" => {
                set_primary_key(t, vec![name.clone()])?;
            }
            sp::ColumnOption::Unique(_) if written == "UNIQUE" => t.unique.push(vec![name.clone()]),
            sp::ColumnOption::Default(e) => col.default = Some(literal(e)?),
            _ => return no("create_table.column_option", &written),
        }
    }
    Ok(col)
}

/// A MySQL / MariaDB column. Strings must name a binary `NO PAD` collation: the default one
/// ignores case, so keys and comparisons would differ.
fn mysql_column(c: &sp::ColumnDef, t: &mut CreateTable) -> R<ColumnDef> {
    let name = ident(&c.name);
    let written = c
        .data_type
        .to_string()
        .to_ascii_uppercase()
        .replace(' ', "");
    let (base, args) = match written.split_once('(') {
        Some((base, rest)) => (base, rest.strip_suffix(')')),
        None => (written.as_str(), None),
    };
    let number = |s: &str| s.parse::<u32>().ok();
    let ty = match (base, args) {
        ("SMALLINT", None) => Some(SqlType::SmallInt),
        ("INT" | "INTEGER", None) => Some(SqlType::Integer),
        ("BIGINT", None) => Some(SqlType::BigInt),
        ("DOUBLE", None) => Some(SqlType::Double),
        ("DATE", None) => Some(SqlType::Date),
        ("VARCHAR", Some(n)) => number(n).map(|n| SqlType::Varchar(Some(n))),
        ("VARBINARY", Some(n)) if number(n).is_some_and(|n| n > 0) => Some(SqlType::Bytes),
        ("LONGBLOB", None) => Some(SqlType::Bytes),
        ("DECIMAL", Some(a)) => a.split_once(',').and_then(|(p, s)| {
            Some(SqlType::Numeric {
                precision: Some(number(p)?),
                scale: Some(number(s)?),
            })
        }),
        _ => None,
    };
    let Some(ty) = ty else {
        return no("data_type", &written);
    };
    let mut col = ColumnDef {
        name: name.clone(),
        identity: false,
        not_null: false,
        max_bytes: args.filter(|_| base == "VARBINARY").and_then(number),
        ty,
        default: None,
        checks: Vec::new(),
    };
    let mut binary = false;
    for o in &c.options {
        if o.name.is_some() {
            return no("create_table.constraint", "a named constraint");
        }
        let written = o.option.to_string();
        match &o.option {
            sp::ColumnOption::Null => {}
            sp::ColumnOption::NotNull => col.not_null = true,
            sp::ColumnOption::PrimaryKey(_) if written == "PRIMARY KEY" => {
                set_primary_key(t, vec![name.clone()])?;
            }
            sp::ColumnOption::Unique(_) if written == "UNIQUE" => t.unique.push(vec![name.clone()]),
            sp::ColumnOption::Default(e) => col.default = Some(literal(e)?),
            sp::ColumnOption::CharacterSet(s) if s.to_string().eq_ignore_ascii_case("utf8mb4") => {}
            sp::ColumnOption::Collation(s)
                if ["utf8mb4_0900_bin", "utf8mb4_nopad_bin"]
                    .iter()
                    .any(|n| s.to_string().eq_ignore_ascii_case(n)) =>
            {
                binary = true;
            }
            _ if written.eq_ignore_ascii_case("AUTO_INCREMENT")
                && matches!(
                    col.ty,
                    SqlType::SmallInt | SqlType::Integer | SqlType::BigInt
                ) =>
            {
                col.identity = true;
            }
            _ => return no("create_table.column_option", &written),
        }
    }
    if col.identity && col.default.is_some() {
        return no("create_table.column_option", "an identity with a default");
    }
    if matches!(col.ty, SqlType::Varchar(_)) && !binary {
        return no(
            "create_table.collation",
            "a string column needs COLLATE utf8mb4_0900_bin or utf8mb4_nopad_bin",
        );
    }
    Ok(col)
}

/// The leftmost column a `CHECK` expression compares.
fn checked_column(e: &sp::Expr) -> Option<String> {
    match e {
        sp::Expr::Identifier(i) => Some(ident(i)),
        sp::Expr::BinaryOp { left, .. } => checked_column(left),
        sp::Expr::Nested(x) => checked_column(x),
        sp::Expr::Between { expr, .. } | sp::Expr::In { expr, .. } => checked_column(expr),
        _ => None,
    }
}

/// Add the comparisons of `e` (joined by `AND`) to `col`, or refuse the whole constraint.
fn column_check(col: &mut ColumnDef, e: &sp::Expr, written: &str) -> R<()> {
    use sp::BinaryOperator as B;
    let own = |x: &sp::Expr| matches!(x, sp::Expr::Identifier(i) if ident(i) == col.name);
    let integer = matches!(
        col.ty,
        SqlType::SmallInt | SqlType::Integer | SqlType::BigInt
    );
    let string = matches!(col.ty, SqlType::Text | SqlType::Varchar(_));
    let value = |x: &sp::Expr| -> R<Literal> {
        let (minus, x) = match x {
            sp::Expr::UnaryOp {
                op: sp::UnaryOperator::Minus,
                expr,
            } => ("-", expr.as_ref()),
            _ => ("", x),
        };
        if let sp::Expr::Value(v) = x {
            match &v.value {
                sp::Value::Number(n, false) if integer => {
                    let n = format!("{minus}{n}");
                    if n.parse::<i64>().is_ok() {
                        return Ok(Literal::Number(n));
                    }
                }
                sp::Value::SingleQuotedString(s) if string && minus.is_empty() => {
                    return Ok(Literal::String(s.clone()));
                }
                _ => {}
            }
        }
        no("create_table.check", written)
    };
    match e {
        sp::Expr::Nested(x) => return column_check(col, x, written),
        sp::Expr::BinaryOp {
            left,
            op: B::And,
            right,
        } => {
            column_check(col, left, written)?;
            return column_check(col, right, written);
        }
        sp::Expr::BinaryOp { left, op, right } if own(left) => {
            let op = match op {
                B::Eq => "=",
                B::NotEq => "<>",
                B::Lt if integer => "<",
                B::LtEq if integer => "<=",
                B::Gt if integer => ">",
                B::GtEq if integer => ">=",
                _ => return no("create_table.check", written),
            };
            let value = value(right)?;
            col.checks.push(ColumnCheck::Compare { op, value });
        }
        sp::Expr::Between {
            expr,
            negated: false,
            low,
            high,
        } if own(expr) && integer => {
            let (low, high) = (value(low)?, value(high)?);
            for (op, value) in [(">=", low), ("<=", high)] {
                col.checks.push(ColumnCheck::Compare { op, value });
            }
        }
        sp::Expr::In {
            expr,
            target: sp::InTarget::List(list),
            negated: false,
            global: false,
        } if own(expr) && !list.is_empty() => {
            let values = list.iter().map(value).collect::<R<_>>()?;
            col.checks.push(ColumnCheck::In(values));
        }
        _ => return no("create_table.check", written),
    }
    Ok(())
}

/// A foreign key written as exactly `REFERENCES table (columns)`: no `MATCH`, action or deferral.
fn foreign_key(
    columns: Vec<String>,
    table: &sp::ObjectName,
    referred: &[sp::Ident],
    written: &str,
) -> R<ForeignKey> {
    let list = referred.iter().map(ToString::to_string).collect::<Vec<_>>();
    // sqlparser prints the space before the list in one position and not the other.
    let list = list.join(", ");
    let (tight, spaced) = (
        format!("REFERENCES {table}({list})"),
        format!("REFERENCES {table} ({list})"),
    );
    let part = match table.0.as_slice() {
        [part] => part.as_ident(),
        _ => None,
    };
    match part {
        Some(t)
            if referred.len() == columns.len()
                && (written.ends_with(&tight) || written.ends_with(&spaced)) =>
        {
            Ok(ForeignKey {
                columns,
                table: ident(t),
                references: referred.iter().map(ident).collect(),
            })
        }
        _ => no("create_table.constraint", written),
    }
}

/// `n` in exactly `CHECK (octet_length(<this column>) <= n)`, `n` at least 1.
fn byte_bound(c: &sp::ColumnDef, e: &sp::Expr, written: &str) -> R<u32> {
    if let sp::Expr::BinaryOp {
        left,
        op: sp::BinaryOperator::LtEq,
        right,
    } = e
    {
        let (call, bound) = (left.to_string(), right.to_string());
        let named = call.split_once('(').is_some_and(|(f, arg)| {
            f.eq_ignore_ascii_case("octet_length") && arg == format!("{})", c.name)
        });
        if named
            && written == format!("CHECK ({call} <= {bound})")
            && let Ok(n @ 1..) = bound.parse::<u32>()
        {
            return Ok(n);
        }
    }
    no("create_table.column_option", written)
}

fn literal(e: &sp::Expr) -> R<Literal> {
    let sp::Expr::Value(v) = e else {
        return no("create_table.default", "only a literal default is read");
    };
    Ok(match &v.value {
        sp::Value::Number(n, false) => Literal::Number(n.clone()),
        sp::Value::SingleQuotedString(s) => Literal::String(s.clone()),
        sp::Value::Boolean(b) => Literal::Bool(*b),
        sp::Value::Null => Literal::Null,
        _ => return no("create_table.default", "only a literal default is read"),
    })
}
