// SPDX-License-Identifier: MIT OR Apache-2.0
//! The shared printer: IR -> SQL text for any [`Target`].

use crate::ast::*;
use crate::report::{Allowance, Codec, Options, ParamBinding, Tier, Translation, Untranslatable};
use crate::target::{Ctx, DmlLimit, DmlSources, Escape, StmtKind, Target};
use std::collections::{BTreeMap, BTreeSet};

type R<T> = Result<T, Untranslatable>;

/// Dialects whose engines read a byte literal the same way.
fn dialect_family(dialect: &str) -> &str {
    match dialect {
        "mariadb" => "mysql",
        other => other,
    }
}

fn is_byte_literal(e: &Expr) -> bool {
    match e {
        Expr::Nested(x) => is_byte_literal(x),
        Expr::Literal(l) => matches!(l, Literal::Bytes(_)),
        _ => false,
    }
}

/// A call that returns bytes on the engine it was read from.
fn is_byte_function(e: &Expr) -> bool {
    match e {
        Expr::Nested(x) => is_byte_function(x),
        Expr::Function(f) => matches!(f.name.as_str(), "unhex" | "zeroblob"),
        _ => false,
    }
}

/// True when every operand is a byte literal, a call that returns bytes, or a column the schema
/// says holds bytes.
fn all_bytes(operands: &[&Expr], c: &Ctx) -> bool {
    operands
        .iter()
        .all(|e| is_byte_literal(e) || is_byte_function(e) || c.scopes.is_bytes_column(e))
}

/// Translate one statement for `target`. `source` names the dialect the IR was read from (used in
/// the refusal error and the report only).
pub fn write(
    stmt: &Statement,
    source: &str,
    target: &dyn Target,
    opts: &Options,
) -> Result<Translation, Untranslatable> {
    let mut ctx = Ctx::new(opts, source, target.name());
    let coded = check_codecs(stmt, &ctx, opts)?;
    // A verified coded statement can hold `now()` only where `filter_params` accepted it.
    ctx.epoch_now = ctx.source != ctx.target
        && crate::needs::table_names(stmt).iter().any(|t| {
            opts.codecs
                .keys()
                .any(|(coded, _)| coded.eq_ignore_ascii_case(t))
        });
    let sql = Printer { t: target }.statement(stmt, &mut ctx)?;
    // Every leaf the statement needs and the target accepted without noting a divergence is exact:
    // a hook that diverges says so (Conditional/Emulated) where it prints. Recording the rest keeps
    // the report equal to what `needs::constructs` names, so a gate that requires every leaf of a
    // statement that translates finds each of them (it was too strict before: SQLite compares text
    // bytewise, which no hook had cause to mention).
    let have: std::collections::BTreeSet<String> = ctx
        .report
        .entries
        .iter()
        .map(|e| e.construct.clone())
        .collect();
    for need in crate::needs::constructs(stmt) {
        if !have.contains(&need) {
            ctx.report.push(crate::report::Entry {
                construct: need,
                tier: crate::report::Tier::Exact,
                note: String::new(),
                allowance: None,
            });
        }
    }
    if let Some(n) = ctx
        .array_params
        .keys()
        .find(|n| ctx.scalar_params.contains(n))
    {
        return Err(ctx.refuse(
            "array_param",
            &format!("parameter ${n} is used both as an array and as a single value"),
            &[],
        ));
    }
    for (n, codec) in coded.params {
        let binding = match codec {
            Codec::EpochSeconds => ParamBinding::EpochSeconds,
            Codec::JsonText => ParamBinding::JsonText,
        };
        ctx.array_params.insert(n, binding);
    }
    let param_bindings = (1..=ctx.max_param)
        .map(|n| {
            ctx.array_params
                .get(&n)
                .copied()
                .unwrap_or(ParamBinding::Scalar)
        })
        .collect();
    Ok(Translation {
        sql,
        param_count: ctx.max_param,
        param_order: ctx.param_order,
        param_bindings,
        epoch_columns: coded.epoch_columns,
        json_columns: coded.json_columns,
        report: ctx.report,
    })
}

/// Fail closed on declared codecs. The verified positions, all PostgreSQL written for SQLite,
/// MySQL or MariaDB, are a
/// value of `INSERT .. VALUES` or `UPDATE .. SET` and a comparison in the `WHERE` of `UPDATE`,
/// `DELETE` or a plain `SELECT` of uncoded columns (see [`epoch_insert_params`],
/// [`epoch_update_params`], [`epoch_delete_params`] and [`epoch_select_params`]);
/// returns the parameters the caller must then bind by their column's codec and the result columns
/// it must decode. A JSON column is verified only as a written value or a selected column.
fn check_codecs(stmt: &Statement, ctx: &Ctx, opts: &Options) -> R<Coded> {
    if opts.codecs.is_empty() || ctx.source == ctx.target {
        return Ok(Default::default());
    }
    let tables = crate::needs::table_names(stmt);
    let Some(((t, c), codec)) = opts
        .codecs
        .iter()
        .find(|((t, _), _)| tables.contains(&t.to_ascii_lowercase()))
    else {
        return Ok(Default::default());
    };
    if ctx.source == "postgres" && matches!(ctx.target, "sqlite" | "mysql" | "mariadb") {
        let dml = epoch_insert_params(stmt, opts)
            .or_else(|| epoch_update_params(stmt, opts))
            .or_else(|| epoch_delete_params(stmt, opts))
            .map(|params| Coded {
                params,
                ..Coded::default()
            });
        if let Some(found) = dml.or_else(|| epoch_select_params(stmt, opts)) {
            return Ok(found);
        }
    }
    Err(ctx.refuse(
        codec.leaf(),
        &format!(
            "column `{t}.{c}` has a declared codec and no rewrite for it is verified here: the \
             translated text could give different results"
        ),
        &[],
    ))
}

/// What a verified coded statement asks of the caller.
#[derive(Default)]
struct Coded {
    params: Params,
    epoch_columns: Vec<usize>,
    json_columns: Vec<usize>,
}

/// Coded parameters and the codec each must be bound with.
type Params = BTreeMap<u32, Codec>;

/// `Some` only when no parameter is used both for a coded column and for an uncoded one.
/// `HIGH_PRIORITY STRAIGHT_JOIN ..` after `SELECT`, each followed by a space; empty when none is set.
fn select_modifier_words(m: &SelectModifiers) -> String {
    let mut out = String::new();
    for (on, word) in [
        (m.high_priority, "HIGH_PRIORITY"),
        (m.straight_join, "STRAIGHT_JOIN"),
        (m.small_result, "SQL_SMALL_RESULT"),
        (m.big_result, "SQL_BIG_RESULT"),
        (m.buffer_result, "SQL_BUFFER_RESULT"),
        (m.no_cache, "SQL_NO_CACHE"),
    ] {
        if on {
            out.push_str(word);
            out.push(' ');
        }
    }
    out
}

/// `LOW_PRIORITY QUICK ` after `INSERT`, `UPDATE` or `DELETE`, each followed by a space.
fn dml_option_words(options: &[DmlOption]) -> String {
    options
        .iter()
        .map(|o| match o {
            DmlOption::LowPriority => "LOW_PRIORITY ",
            DmlOption::HighPriority => "HIGH_PRIORITY ",
            DmlOption::Quick => "QUICK ",
        })
        .collect()
}

fn separate(coded: Params, plain: &BTreeSet<u32>) -> Option<Params> {
    coded.keys().all(|n| !plain.contains(n)).then_some(coded)
}

/// `Some` only for a plain `INSERT INTO t (columns) VALUES ..` (no `REPLACE`, `ON CONFLICT` or
/// `RETURNING`) whose every value is a parameter or a literal, where each value of a coded column of
/// `t` is `NULL` or a parameter used only for columns of that one codec.
fn epoch_insert_params(stmt: &Statement, opts: &Options) -> Option<Params> {
    let Statement::Insert(i) = stmt else {
        return None;
    };
    let InsertSource::Values(rows) = &i.source else {
        return None;
    };
    if i.replace || i.on_conflict.is_some() || !i.returning.is_empty() || i.columns.is_empty() {
        return None;
    }
    let table = i.table.0.last()?;
    let codecs: Vec<Option<Codec>> = i
        .columns
        .iter()
        .map(|column| column_codec(opts, table, column))
        .collect();
    let (mut coded, mut plain) = (Params::new(), BTreeSet::new());
    for row in rows {
        if row.len() != codecs.len() {
            return None;
        }
        for (value, codec) in row.iter().zip(&codecs) {
            stored_value(*codec, value, &mut coded, &mut plain)?;
        }
    }
    separate(coded, &plain)
}

/// `Some` only for a plain `UPDATE t SET .. [WHERE ..]` (no alias, `FROM`, `ORDER BY`, `LIMIT` or
/// `RETURNING`) whose assigned values follow the rule of [`epoch_insert_params`] and whose `WHERE`
/// follows [`filter_params`].
fn epoch_update_params(stmt: &Statement, opts: &Options) -> Option<Params> {
    let Statement::Update(u) = stmt else {
        return None;
    };
    if u.alias.is_some()
        || !u.from.is_empty()
        || !u.order_by.is_empty()
        || u.limit.is_some()
        || !u.returning.is_empty()
    {
        return None;
    }
    let table = u.table.0.last()?;
    let (mut coded, mut plain) = (Params::new(), BTreeSet::new());
    for a in &u.set {
        let codec = column_codec(opts, table, &a.column);
        stored_value(codec, &a.value, &mut coded, &mut plain)?;
    }
    if let Some(filter) = &u.where_ {
        filter_params(filter, opts, table, &mut coded, &mut plain)?;
    }
    separate(coded, &plain)
}

/// `Some` only for a plain `DELETE FROM t [WHERE ..]` (no alias, `USING`, `ORDER BY`, `LIMIT` or
/// `RETURNING`) whose `WHERE` follows [`filter_params`].
fn epoch_delete_params(stmt: &Statement, opts: &Options) -> Option<Params> {
    let Statement::Delete(d) = stmt else {
        return None;
    };
    if d.alias.is_some()
        || !d.using.is_empty()
        || !d.order_by.is_empty()
        || d.limit.is_some()
        || !d.returning.is_empty()
    {
        return None;
    }
    let table = d.table.0.last()?;
    let (mut coded, mut plain) = (Params::new(), BTreeSet::new());
    if let Some(filter) = &d.where_ {
        filter_params(filter, opts, table, &mut coded, &mut plain)?;
    }
    separate(coded, &plain)
}

/// `Some` only for a plain `SELECT columns FROM t [WHERE ..]` (one table without alias; no `WITH`,
/// `DISTINCT`, grouping, locking, ordering or limit) whose every selected item is a column that is
/// uncoded or coded and whose `WHERE` follows [`filter_params`]. Also returns the positions of the
/// coded items.
fn epoch_select_params(stmt: &Statement, opts: &Options) -> Option<Coded> {
    let Statement::Query(q) = stmt else {
        return None;
    };
    if !q.with.is_empty() || !q.order_by.is_empty() || q.limit.is_some() || q.offset.is_some() {
        return None;
    }
    let SetExpr::Select(s) = &q.body else {
        return None;
    };
    if s.distinct != Distinct::No
        || !s.group_by.is_empty()
        || s.group_by_rollup
        || s.having.is_some()
        || s.lock.is_some()
    {
        return None;
    }
    let [
        TableRef::Table {
            name, alias: None, ..
        },
    ] = s.from.as_slice()
    else {
        return None;
    };
    let table = name.0.last()?;
    let mut found = Coded::default();
    for (position, item) in s.projection.iter().enumerate() {
        let SelectItem::Expr {
            expr: Expr::Column(column),
            ..
        } = item
        else {
            return None;
        };
        match column_codec(opts, table, column.0.last()?) {
            None => {}
            Some(Codec::EpochSeconds) => found.epoch_columns.push(position),
            Some(Codec::JsonText) => found.json_columns.push(position),
        }
    }
    let (mut coded, mut plain) = (Params::new(), BTreeSet::new());
    if let Some(filter) = &s.where_ {
        filter_params(filter, opts, table, &mut coded, &mut plain)?;
    }
    found.params = separate(coded, &plain)?;
    Some(found)
}

fn is_plain_now(e: &Expr) -> bool {
    matches!(e, Expr::Function(f) if f.name == "now"
        && f.args.is_empty()
        && !f.distinct
        && !f.star
        && f.filter.is_none()
        && f.over.is_none()
        && f.order_by.is_empty())
}

fn column_codec(opts: &Options, table: &str, column: &str) -> Option<Codec> {
    opts.codecs
        .iter()
        .find(|((t, c), _)| t.eq_ignore_ascii_case(table) && c.eq_ignore_ascii_case(column))
        .map(|(_, codec)| *codec)
}

/// One value written to a column: sorts its parameter into `epoch` or `plain`, `None` if unverified.
fn stored_value(
    codec: Option<Codec>,
    value: &Expr,
    coded: &mut Params,
    plain: &mut BTreeSet<u32>,
) -> Option<()> {
    match (codec, value) {
        (None, Expr::Param(n)) => {
            plain.insert(*n);
        }
        (None, Expr::Literal(_)) | (Some(_), Expr::Literal(Literal::Null)) => {}
        (Some(codec), Expr::Param(n)) => {
            if coded.insert(*n, codec).is_some_and(|other| other != codec) {
                return None;
            }
        }
        _ => return None,
    }
    Some(())
}

/// `AND`/`OR` of comparisons `column <op> value`, the value being a parameter or literal for an
/// uncoded column and, for an `EpochSeconds` column, a parameter (integers order as instants do) or
/// `now()` after `>` or `<=`.
fn filter_params(
    e: &Expr,
    opts: &Options,
    table: &str,
    coded: &mut Params,
    plain: &mut BTreeSet<u32>,
) -> Option<()> {
    use BinaryOp::{And, Eq, Gt, GtEq, Lt, LtEq, NotEq, Or};
    let Expr::Binary { op, left, right } = e else {
        return None;
    };
    match op {
        And | Or => {
            filter_params(left, opts, table, coded, plain)?;
            filter_params(right, opts, table, coded, plain)
        }
        Eq | NotEq | Lt | LtEq | Gt | GtEq => {
            let Expr::Column(name) = &**left else {
                return None;
            };
            let codec = column_codec(opts, table, name.0.last()?);
            // Stored JSON text does not compare as a JSON document does.
            if codec == Some(Codec::JsonText) {
                return None;
            }
            // `column = NULL` is never true on either side; only a bound value is verified.
            if codec.is_some() && !matches!(**right, Expr::Param(_)) {
                // For an integer `e`, `e > now()` and `e <= now()` are exactly the comparisons with
                // the whole seconds of now; `<`, `>=` and equality are not.
                return (codec == Some(Codec::EpochSeconds)
                    && matches!(op, Gt | LtEq)
                    && is_plain_now(right))
                .then_some(());
            }
            stored_value(codec, right, coded, plain)
        }
        _ => None,
    }
}

struct Printer<'t> {
    t: &'t dyn Target,
}

impl Printer<'_> {
    fn id(&self, s: &str) -> String {
        self.t.quote_ident(s)
    }

    fn name(&self, n: &Name) -> String {
        n.0.iter().map(|p| self.id(p)).collect::<Vec<_>>().join(".")
    }

    fn statement(&self, s: &Statement, c: &mut Ctx) -> R<String> {
        match s {
            Statement::Query(q) => {
                c.top_select = q.with.is_empty() && matches!(q.body, SetExpr::Select(_));
                self.query(q, c)
            }
            Statement::With(w) => {
                let kind = match &*w.stmt {
                    Statement::Insert(_) => StmtKind::Insert,
                    Statement::Update(_) => StmtKind::Update,
                    _ => StmtKind::Delete,
                };
                self.t.with_statement(kind, c)?;
                let head = self.with_clause(w.recursive, &w.ctes, c)?;
                Ok(format!("{head}{}", self.statement(&w.stmt, c)?))
            }
            Statement::Insert(i) => self.insert(i, c),
            Statement::Update(u) => self.update(u, c),
            Statement::Delete(d) => self.delete(d, c),
            Statement::CreateTable(t) => self.t.create_table(t, c),
        }
    }

    /// `WITH [RECURSIVE] name [(cols)] AS (..), ..` followed by a space.
    fn with_clause(&self, recursive: bool, ctes: &[Cte], c: &mut Ctx) -> R<String> {
        let mut out = String::from("WITH ");
        if recursive {
            self.t.feature("recursive_cte", c)?;
            out.push_str("RECURSIVE ");
        }
        let mut parts = Vec::new();
        for cte in ctes {
            let cols = if cte.columns.is_empty() {
                String::new()
            } else {
                format!(
                    " ({})",
                    cte.columns
                        .iter()
                        .map(|x| self.id(x))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            let inner = match &cte.body {
                CteBody::Query(q) => self.query(q, c)?,
                CteBody::Dml(st) => {
                    self.t.data_modifying_cte(c)?;
                    self.statement(st, c)?
                }
            };
            parts.push(format!("{}{} AS ({inner})", self.id(&cte.name), cols));
        }
        out.push_str(&parts.join(", "));
        out.push(' ');
        Ok(out)
    }

    fn query(&self, q: &Query, c: &mut Ctx) -> R<String> {
        // A subquery's own columns are not the upserted row's: leave upsert spelling for its scope.
        let saved = (c.in_upsert, c.upsert_table.take());
        c.in_upsert = false;
        let out = self.query_inner(q, c);
        (c.in_upsert, c.upsert_table) = saved;
        out
    }

    fn query_inner(&self, q: &Query, c: &mut Ctx) -> R<String> {
        if let Some(q2) = self.t.rewrite_query(q, c)? {
            return self.query(&q2, c);
        }
        let mut out = String::new();
        if !q.with.is_empty() {
            out.push_str(&self.with_clause(q.recursive, &q.with, c)?);
        }
        out.push_str(&self.set_expr(&q.body, c)?);
        if !q.order_by.is_empty() {
            out.push_str(" ORDER BY ");
            // ORDER BY of a plain SELECT sees that SELECT's FROM tables (the scope was left with it).
            let from = match &q.body {
                SetExpr::Select(sel) => Some(&sel.from),
                SetExpr::SetOp { .. } | SetExpr::Values(_) => None,
            };
            if let Some(f) = from {
                c.scopes.push_from(f);
            }
            let items = self.order_items(&q.order_by, c);
            if from.is_some() {
                c.scopes.pop();
            }
            out.push_str(&items?);
        }
        let limit = q.limit.as_ref().map(|e| self.expr(e, c)).transpose()?;
        let offset = q.offset.as_ref().map(|e| self.expr(e, c)).transpose()?;
        out.push_str(
            &self
                .t
                .limit_offset(limit.as_deref(), offset.as_deref(), c)?,
        );
        if let SetExpr::Select(sel) = &q.body
            && let Some(l) = &sel.lock
        {
            out.push_str(&self.lock_clause(l, c)?);
        }
        Ok(out)
    }

    /// ` FOR UPDATE|SHARE [OF t] [NOWAIT|SKIP LOCKED]`. It ends the query: it comes after ORDER BY,
    /// LIMIT and OFFSET on every engine, so `query` prints it, not `select`.
    fn lock_clause(&self, l: &RowLockClause, c: &mut Ctx) -> R<String> {
        self.t.row_lock(l, c)?;
        let mut out = String::from(match l.strength {
            RowLock::Update => " FOR UPDATE",
            RowLock::Share => self.t.shared_lock_clause(),
        });
        if let Some(of) = &l.of {
            let parts: Vec<String> = of.0.iter().map(|p| self.id(p)).collect();
            out.push_str(&format!(" OF {}", parts.join(".")));
        }
        out.push_str(match l.wait {
            LockWait::Block => "",
            LockWait::NoWait => " NOWAIT",
            LockWait::SkipLocked => " SKIP LOCKED",
        });
        Ok(out)
    }

    /// A comparison or ordering on a text column whose stated collation is not bytewise: when the
    /// target is another dialect this is a divergence the caller must accept by name.
    fn collation_note(&self, construct: &str, operands: &[&Expr], c: &mut Ctx) -> R<()> {
        if c.source == c.target {
            return Ok(());
        }
        for e in operands {
            if let Some(name) = c.scopes.non_bytewise_collation(e) {
                c.note(
                    construct,
                    Tier::Conditional,
                    format!(
                        "the column's collation `{name}` compares and orders text by locale rules; \
                         the target compares bytes"
                    ),
                    Some(Allowance::SourceCollationNotBytewise),
                )?;
            }
        }
        Ok(())
    }

    fn order_items(&self, items: &[OrderItem], c: &mut Ctx) -> R<String> {
        let mut parts = Vec::new();
        for it in items {
            self.collation_note("order_by", &[&it.expr], c)?;
            let e = self.expr(&it.expr, c)?;
            // The reader fills in the source default, so `nulls_first` is always `Some` here; a
            // hand-built IR with `None` is treated as the PostgreSQL default.
            let nf = it.nulls_first.unwrap_or(it.desc);
            c.order_non_text = c.scopes.is_non_text_column(&it.expr);
            let item = self.t.order_item(&e, it.desc, nf, c);
            c.order_non_text = false;
            parts.push(item?);
        }
        Ok(parts.join(", "))
    }

    /// `(a, b), (c, d)`, each row preceded by `keyword`.
    fn value_rows(&self, keyword: &str, rows: &[Vec<Expr>], c: &mut Ctx) -> R<String> {
        let mut out = Vec::new();
        for r in rows {
            let es = r.iter().map(|e| self.expr(e, c)).collect::<R<Vec<_>>>()?;
            out.push(format!("{keyword}({})", es.join(", ")));
        }
        Ok(out.join(", "))
    }

    fn set_expr(&self, s: &SetExpr, c: &mut Ctx) -> R<String> {
        match s {
            SetExpr::Select(sel) => self.select(sel, c),
            SetExpr::Values(rows) => {
                c.note("values_query", Tier::Exact, "", None)?;
                let row = self.t.values_row_keyword();
                Ok(format!("VALUES {}", self.value_rows(row, rows, c)?))
            }
            SetExpr::SetOp {
                op,
                all,
                left,
                right,
            } => {
                let kw = match op {
                    SetOp::Union => "UNION",
                    SetOp::Intersect => "INTERSECT",
                    SetOp::Except => "EXCEPT",
                };
                Ok(format!(
                    "{} {}{} {}",
                    self.set_expr(left, c)?,
                    kw,
                    if *all { " ALL" } else { "" },
                    self.set_expr(right, c)?
                ))
            }
        }
    }

    fn select(&self, s: &Select, c: &mut Ctx) -> R<String> {
        let top = std::mem::take(&mut c.top_select);
        c.scopes.push_from(&s.from);
        let r = self.select_in_scope(s, top, c);
        c.scopes.pop();
        r
    }

    fn select_in_scope(&self, s: &Select, top: bool, c: &mut Ctx) -> R<String> {
        let mut out = String::from("SELECT ");
        match &s.distinct {
            Distinct::No => {}
            Distinct::Yes => out.push_str("DISTINCT "),
            Distinct::On(exprs) => {
                self.t.distinct_on(c)?;
                let e = exprs
                    .iter()
                    .map(|e| self.expr(e, c))
                    .collect::<R<Vec<_>>>()?;
                out.push_str(&format!("DISTINCT ON ({}) ", e.join(", ")));
            }
        }
        out.push_str(&select_modifier_words(&s.modifiers));
        c.bytes_ok = top;
        let items = self.select_items(&s.projection, c);
        c.bytes_ok = false;
        out.push_str(&items?);
        if !s.from.is_empty() {
            let f = s
                .from
                .iter()
                .map(|t| self.table_ref(t, c))
                .collect::<R<Vec<_>>>()?;
            out.push_str(&format!(" FROM {}", f.join(", ")));
        }
        if let Some(w) = &s.where_ {
            out.push_str(&format!(" WHERE {}", self.expr(w, c)?));
        }
        if !s.group_by.is_empty() {
            let g = s
                .group_by
                .iter()
                .map(|e| self.expr(e, c))
                .collect::<R<Vec<_>>>()?;
            if s.group_by_rollup {
                out.push_str(&format!(" GROUP BY {}", self.t.group_by_rollup(&g, c)?));
            } else {
                out.push_str(&format!(" GROUP BY {}", g.join(", ")));
            }
        }
        if let Some(h) = &s.having {
            out.push_str(&format!(" HAVING {}", self.expr(h, c)?));
        }
        Ok(out)
    }

    fn select_items(&self, items: &[SelectItem], c: &mut Ctx) -> R<String> {
        let mut parts = Vec::new();
        for it in items {
            parts.push(match it {
                SelectItem::Wildcard => "*".to_string(),
                SelectItem::QualifiedWildcard(n) => format!("{}.*", self.name(n)),
                SelectItem::Expr { expr, alias } => {
                    let saved = c.bytes_ok;
                    c.bytes_ok = saved && is_byte_literal(expr);
                    let e = self.expr(expr, c);
                    c.bytes_ok = saved;
                    let e = e?;
                    match alias {
                        Some(a) => format!("{e} AS {}", self.id(a)),
                        None => e,
                    }
                }
            });
        }
        Ok(parts.join(", "))
    }

    /// `generate_series(a, b[, step]) AS g` over integer literals as a derived table on a recursive CTE,
    /// for a target that opts in. `None`: not this shape, or the target does not map it.
    fn series_cte(
        &self,
        name: &str,
        args: &[Expr],
        alias: Option<&str>,
        c: &mut Ctx,
    ) -> R<Option<String>> {
        if !name.eq_ignore_ascii_case("generate_series") || !self.t.series_as_recursive_cte() {
            return Ok(None);
        }
        let Some(alias) = alias else {
            return Err(c.refuse(
                "table_function.generate_series.alias",
                "generate_series() without an alias names its column generate_series",
                &["add an alias: generate_series(1, 3) AS g"],
            ));
        };
        let (start, stop, step) = match series_bounds(args) {
            Some(b) => b,
            None => {
                return Err(c.refuse(
                    "table_function.generate_series.args",
                    "generate_series() is mapped only for two or three integer literal arguments, step not 0",
                    &["write the bounds as integer literals, or generate the rows in the application"],
                ));
            }
        };
        c.note(
            "table_function.generate_series",
            Tier::Emulated,
            "-> a derived table over WITH RECURSIVE, integer literal bounds only",
            None,
        )?;
        self.t.feature("recursive_cte", c)?;
        let g = self.id(alias);
        let (cmp, keep) = if step > 0 { ("<", "<=") } else { (">", ">=") };
        Ok(Some(format!(
            "(WITH RECURSIVE {g} ({g}) AS (SELECT {start} UNION ALL SELECT {g} + ({step}) FROM {g}              WHERE {g} {cmp} {stop}) SELECT {g} FROM {g} WHERE {g} {keep} {stop}) AS {g}"
        )))
    }

    fn table_ref(&self, t: &TableRef, c: &mut Ctx) -> R<String> {
        match t {
            TableRef::Table {
                name,
                alias,
                index_hints,
            } => {
                let mut s = match alias {
                    Some(a) => format!("{} AS {}", self.name(name), self.id(a)),
                    None => self.name(name),
                };
                for h in index_hints {
                    s.push(' ');
                    s.push_str(&self.index_hint(h));
                }
                Ok(s)
            }
            TableRef::Subquery {
                query,
                alias,
                lateral,
            } => {
                if *lateral {
                    self.t.feature("lateral", c)?;
                }
                Ok(format!(
                    "{}({}) AS {}",
                    if *lateral { "LATERAL " } else { "" },
                    self.query(query, c)?,
                    self.id(alias)
                ))
            }
            TableRef::Function { name, args, alias } => {
                if let Some(s) = self.series_cte(name, args, alias.as_deref(), c)? {
                    return Ok(s);
                }
                self.t.table_function(name, c)?;
                let a = args
                    .iter()
                    .map(|x| self.expr(x, c))
                    .collect::<R<Vec<_>>>()?;
                let call = format!("{}({})", name.to_uppercase(), a.join(", "));
                Ok(match alias {
                    Some(al) => format!("{call} AS {}", self.id(al)),
                    None => call,
                })
            }
            TableRef::Join {
                left,
                right,
                kind,
                on,
                using,
                natural,
                straight,
            } => {
                let kw = match kind {
                    JoinKind::Inner => "INNER JOIN",
                    JoinKind::Left => "LEFT JOIN",
                    JoinKind::Right => "RIGHT JOIN",
                    JoinKind::Full => "FULL JOIN",
                    JoinKind::Cross => "CROSS JOIN",
                };
                if *natural {
                    c.note("join.natural", Tier::Exact, "", None)?;
                }
                if !using.is_empty() {
                    c.note("join.using", Tier::Exact, "", None)?;
                }
                c.note(
                    format!("join:{}", kw.to_lowercase().replace(' ', "_")),
                    self.t.join_tier(*kind),
                    "",
                    None,
                )?;
                let kw = if *straight {
                    "STRAIGHT_JOIN".to_string()
                } else if *natural {
                    // `NATURAL INNER JOIN` is spelled `NATURAL JOIN`.
                    format!("NATURAL {}", kw.replace("INNER ", ""))
                } else {
                    kw.to_string()
                };
                let mut s = format!(
                    "{} {} {}",
                    self.table_ref(left, c)?,
                    kw,
                    self.table_ref(right, c)?
                );
                if let Some(on) = on {
                    s.push_str(&format!(" ON {}", self.expr(on, c)?));
                }
                if !using.is_empty() {
                    let cols = using.iter().map(|u| self.id(u)).collect::<Vec<_>>();
                    s.push_str(&format!(" USING ({})", cols.join(", ")));
                }
                Ok(s)
            }
        }
    }

    fn index_hint(&self, h: &IndexHint) -> String {
        let kind = match h.kind {
            IndexHintKind::Use => "USE",
            IndexHintKind::Force => "FORCE",
            IndexHintKind::Ignore => "IGNORE",
        };
        let scope = match h.scope {
            None => "",
            Some(IndexHintScope::Join) => " FOR JOIN",
            Some(IndexHintScope::OrderBy) => " FOR ORDER BY",
            Some(IndexHintScope::GroupBy) => " FOR GROUP BY",
        };
        let names = h.names.iter().map(|n| self.id(n)).collect::<Vec<_>>();
        format!("{kind} INDEX{scope} ({})", names.join(", "))
    }

    fn returning(&self, items: &[SelectItem], kind: StmtKind, c: &mut Ctx) -> R<String> {
        if items.is_empty() {
            return Ok(String::new());
        }
        self.t.returning(kind, c)?;
        Ok(format!(" RETURNING {}", self.select_items(items, c)?))
    }

    fn insert(&self, i: &Insert, c: &mut Ctx) -> R<String> {
        // REPLACE INTO: native where the target has it, else an upsert from the schema (below).
        let replace_native = if i.replace {
            self.t.replace_keyword()
        } else {
            None
        };
        let head = replace_native.unwrap_or("INSERT INTO");
        let head = match head.split_once(' ') {
            Some((verb, rest)) if !i.options.is_empty() => {
                format!("{verb} {}{rest}", dml_option_words(&i.options))
            }
            _ => head.to_string(),
        };
        let mut out = format!("{head} {}", self.name(&i.table));
        if !i.columns.is_empty() {
            out.push_str(&format!(
                " ({})",
                i.columns
                    .iter()
                    .map(|x| self.id(x))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        match &i.source {
            InsertSource::DefaultValues => out.push_str(" DEFAULT VALUES"),
            InsertSource::Query(q) => out.push_str(&format!(" {}", self.query(q, c)?)),
            InsertSource::Values(rows) => {
                let mut all = Vec::new();
                for r in rows {
                    let mut es = Vec::new();
                    for (n, e) in r.iter().enumerate() {
                        let column = i.columns.get(n).map_or("", String::as_str);
                        es.push(self.stored(e, &i.table, column, c)?);
                    }
                    all.push(format!("({})", es.join(", ")));
                }
                out.push_str(&format!(" VALUES {}", all.join(", ")));
            }
        }
        if i.replace && replace_native.is_some() {
            c.note("replace_into", Tier::Exact, "", None)?;
        } else if i.replace {
            // No native form: every column is set from EXCLUDED over the table's only unique key.
            let table_cols = c.scopes.complete_columns(&i.table);
            let key = match c.scopes.unique_keys(&i.table) {
                Some([k]) => Some(k),
                _ => None,
            };
            let (Some(all), Some(key)) = (table_cols, key) else {
                return Err(c.refuse(
                    "replace_into",
                    "REPLACE INTO deletes conflicting rows; this target has no such statement. It can be \
                     written as an upsert only when the schema states the table's complete column list and \
                     exactly one unique key",
                    &["give the schema the table (schema_from_ddl)", "or write the upsert yourself"],
                ));
            };
            c.note(
                "replace_into",
                Tier::Conditional,
                "written as an upsert setting every column: the old row is updated in place, not deleted",
                Some(Allowance::ReplaceIsUpsert),
            )?;
            let cols: Vec<String> = key.iter().map(|x| self.id(x)).collect();
            let set: Vec<String> = all
                .iter()
                .filter(|col| !key.iter().any(|k| k == *col))
                .map(|col| {
                    let q = self.id(col);
                    format!("{q} = {}", self.t.excluded_ref(&q))
                })
                .collect();
            let first = i.columns.first().map(|x| self.id(x)).unwrap_or_default();
            out.push_str(&self.t.upsert_clause(
                &cols,
                set.is_empty(),
                &set.join(", "),
                None,
                &first,
                c,
            )?);
        }
        if let Some(oc) = &i.on_conflict {
            let mut cols: Vec<String> = oc.target.iter().map(|x| self.id(x)).collect();
            // MySQL's ON DUPLICATE KEY UPDATE names no key; a target that needs one takes the
            // table's sole unique key from the schema (with several, or none stated, it refuses).
            if oc.target.is_empty()
                && matches!(oc.action, ConflictAction::DoUpdate { .. })
                && self.t.needs_conflict_key()
                && let Some([key]) = c.scopes.unique_keys(&i.table)
            {
                cols = key.iter().map(|x| self.id(x)).collect();
                c.note(
                    "upsert.key_from_schema",
                    Tier::Exact,
                    "conflict key taken from the schema's only unique key of the table",
                    None,
                )?;
            }
            let first = i.columns.first().map(|x| self.id(x)).unwrap_or_default();
            let (do_nothing, set, where_) = match &oc.action {
                ConflictAction::DoNothing => (true, String::new(), None),
                ConflictAction::DoUpdate {
                    set,
                    where_: Some(w),
                } if self.t.upsert_where_as_if() => {
                    c.in_upsert = true;
                    c.upsert_table = Some(self.id(i.table.last()));
                    c.scopes.push_upsert(&i.table);
                    let s = self.upsert_set_if(&i.table, set, w, c);
                    c.scopes.pop();
                    c.in_upsert = false;
                    c.upsert_table = None;
                    (false, s?, None)
                }
                ConflictAction::DoUpdate { set, where_ } => {
                    c.in_upsert = true;
                    c.upsert_table = Some(self.id(i.table.last()));
                    c.scopes.push_upsert(&i.table);
                    let s = self.assignments(&i.table, set, None, c);
                    let w = where_.as_ref().map(|w| self.expr(w, c)).transpose();
                    c.scopes.pop();
                    c.in_upsert = false;
                    c.upsert_table = None;
                    (false, s?, w?)
                }
            };
            out.push_str(&self.t.upsert_clause(
                &cols,
                do_nothing,
                &set,
                where_.as_deref(),
                &first,
                c,
            )?);
        }
        out.push_str(&self.returning(&i.returning, StmtKind::Insert, c)?);
        Ok(out)
    }

    /// An upsert's `SET` with its `WHERE` folded in: `col = IF(cond, new, col)` for each column.
    /// MySQL evaluates the assignments left to right and a later one reads the columns an earlier one
    /// already changed, so the one column the condition reads is assigned last; a condition that reads
    /// two assigned columns has no such order and is refused. The condition is printed once per column,
    /// so a parameter in it is bound once per column too (`param_order` records each).
    fn upsert_set_if(&self, table: &Name, set: &[Assignment], w: &Expr, c: &mut Ctx) -> R<String> {
        c.note(
            "upsert_where",
            Tier::Conditional,
            "ON DUPLICATE KEY UPDATE has no WHERE: written as IF() in each SET expression; rows affected is 1 inserted, 2 updated, 0 kept or unchanged",
            Some(Allowance::UpsertWhereAsIf),
        )?;
        let mark = c.param_order.len();
        let probe = self.expr(w, c)?;
        c.param_order.truncate(mark);
        let (read, rest): (Vec<_>, Vec<_>) = set
            .iter()
            .partition(|a| probe.contains(&self.id(&a.column)));
        if read.len() > 1 {
            return Err(c.refuse(
                "upsert_where.two_columns",
                "the WHERE reads more than one column the upsert sets; MySQL assigns left to right, so no order keeps each condition on the old row",
                &["make the condition read one assigned column", "or run an UPDATE .. WHERE in the same transaction"],
            ));
        }
        let mut parts = Vec::new();
        for a in rest.into_iter().chain(read) {
            let col = self.id(&a.column);
            let cond = self.expr(w, c)?;
            let new = self.stored(&a.value, table, &a.column, c)?;
            parts.push(format!("{col} = IF({cond}, {new}, {col})"));
        }
        Ok(parts.join(", "))
    }

    /// `SET` assignments; `qualifier` is written before each column where the statement has more
    /// than one table in scope (MySQL's multi-table form), since an unqualified column is ambiguous.
    fn assignments(
        &self,
        table: &Name,
        set: &[Assignment],
        qualifier: Option<&str>,
        c: &mut Ctx,
    ) -> R<String> {
        let mut parts = Vec::new();
        for a in set {
            let col = match qualifier {
                Some(q) => format!("{}.{}", self.id(q), self.id(&a.column)),
                None => self.id(&a.column),
            };
            let value = self.stored(&a.value, table, &a.column, c)?;
            parts.push(format!("{col} = {value}"));
        }
        Ok(parts.join(", "))
    }

    fn update(&self, u: &Update, c: &mut Ctx) -> R<String> {
        c.scopes.push_target(&u.table, u.alias.as_deref(), &u.from);
        let r = self.update_in_scope(u, c);
        c.scopes.pop();
        r
    }

    fn update_in_scope(&self, u: &Update, c: &mut Ctx) -> R<String> {
        let mut out = format!(
            "UPDATE {}{}",
            dml_option_words(&u.options),
            self.name(&u.table)
        );
        if let Some(a) = &u.alias {
            out.push_str(&format!(" AS {}", self.id(a)));
        }
        let join_form = !u.from.is_empty() && self.t.dml_sources() == DmlSources::Join;
        let sources = if u.from.is_empty() {
            Vec::new()
        } else {
            c.note("update_from", Tier::Exact, "", None)?;
            u.from
                .iter()
                .map(|t| self.table_ref(t, c))
                .collect::<R<Vec<_>>>()?
        };
        if join_form {
            out.push_str(&format!(", {}", sources.join(", ")));
        }
        let qualifier = if join_form {
            u.alias.as_deref().or(u.table.0.last().map(String::as_str))
        } else {
            None
        };
        out.push_str(&format!(
            " SET {}",
            self.assignments(&u.table, &u.set, qualifier, c)?
        ));
        if !sources.is_empty() && !join_form {
            out.push_str(&format!(" FROM {}", sources.join(", ")));
        }
        out.push_str(&self.dml_filter(
            "update_limit",
            &u.table,
            u.alias.as_deref(),
            u.from.is_empty(),
            u.where_.as_ref(),
            &u.order_by,
            u.limit.as_ref(),
            c,
        )?);
        out.push_str(&self.returning(&u.returning, StmtKind::Update, c)?);
        Ok(out)
    }

    fn delete(&self, d: &Delete, c: &mut Ctx) -> R<String> {
        c.scopes.push_target(&d.table, d.alias.as_deref(), &d.using);
        let r = self.delete_in_scope(d, c);
        c.scopes.pop();
        r
    }

    fn delete_in_scope(&self, d: &Delete, c: &mut Ctx) -> R<String> {
        let mut out = String::new();
        if d.using.is_empty() {
            out.push_str(&format!(
                "DELETE {}FROM {}",
                dml_option_words(&d.options),
                self.name(&d.table)
            ));
            if let Some(a) = &d.alias {
                out.push_str(&format!(" AS {}", self.id(a)));
            }
        } else {
            let sources = d
                .using
                .iter()
                .map(|t| self.table_ref(t, c))
                .collect::<R<Vec<_>>>()?;
            match self.t.dml_sources() {
                DmlSources::UpdateFromOnly => {
                    return Err(c.refuse(
                        "delete_using",
                        "this target has no multi-table DELETE",
                        &["rewrite with a subquery: DELETE FROM t WHERE id IN (SELECT ..)"],
                    ));
                }
                DmlSources::FromClause => {
                    c.note("delete_using", Tier::Exact, "", None)?;
                    out.push_str(&format!(
                        "DELETE {}FROM {}",
                        dml_option_words(&d.options),
                        self.name(&d.table)
                    ));
                    if let Some(a) = &d.alias {
                        out.push_str(&format!(" AS {}", self.id(a)));
                    }
                    out.push_str(&format!(" USING {}", sources.join(", ")));
                }
                DmlSources::Join => {
                    c.note("delete_using", Tier::Exact, "", None)?;
                    let target = d.alias.as_deref().or(d.table.0.last().map(String::as_str));
                    out.push_str(&format!(
                        "DELETE {}{} FROM {}",
                        dml_option_words(&d.options),
                        self.id(target.unwrap_or_default()),
                        self.name(&d.table)
                    ));
                    if let Some(a) = &d.alias {
                        out.push_str(&format!(" AS {}", self.id(a)));
                    }
                    out.push_str(&format!(", {}", sources.join(", ")));
                }
            }
        }
        out.push_str(&self.dml_filter(
            "delete_limit",
            &d.table,
            d.alias.as_deref(),
            d.using.is_empty(),
            d.where_.as_ref(),
            &d.order_by,
            d.limit.as_ref(),
            c,
        )?);
        out.push_str(&self.returning(&d.returning, StmtKind::Delete, c)?);
        Ok(out)
    }

    /// The `WHERE [ORDER BY] [LIMIT]` tail of an UPDATE or DELETE. Without ORDER BY and LIMIT it is
    /// the plain WHERE; otherwise the target's [`DmlLimit`] form.
    #[allow(
        clippy::too_many_arguments,
        reason = "each argument is a distinct clause of the statement; a parameter struct would only rename them"
    )]
    fn dml_filter(
        &self,
        leaf: &str,
        table: &Name,
        alias: Option<&str>,
        single_table: bool,
        where_: Option<&Expr>,
        order_by: &[OrderItem],
        limit: Option<&Expr>,
        c: &mut Ctx,
    ) -> R<String> {
        let w = where_.map(|w| self.expr(w, c)).transpose()?;
        if order_by.is_empty() && limit.is_none() {
            return Ok(w.map(|w| format!(" WHERE {w}")).unwrap_or_default());
        }
        let order = if order_by.is_empty() {
            String::new()
        } else {
            format!(" ORDER BY {}", self.order_items(order_by, c)?)
        };
        let lim = match limit {
            Some(l) => format!(" LIMIT {}", self.expr(l, c)?),
            None => String::new(),
        };
        let wh = w.map(|w| format!(" WHERE {w}")).unwrap_or_default();
        match self.t.dml_limit() {
            DmlLimit::Native => {
                if !single_table {
                    return Err(c.refuse(
                        leaf,
                        "ORDER BY/LIMIT on a statement with FROM/USING tables",
                        &["pick the rows in a subquery: WHERE id IN (SELECT id FROM .. ORDER BY .. LIMIT n)"],
                    ));
                }
                c.note(leaf, Tier::Exact, "", None)?;
                Ok(format!("{wh}{order}{lim}"))
            }
            DmlLimit::RowIdSubquery(id) => {
                if !single_table {
                    return Err(c.refuse(
                        leaf,
                        "ORDER BY/LIMIT on a statement with FROM/USING tables",
                        &["pick the rows in a subquery: WHERE id IN (SELECT id FROM .. ORDER BY .. LIMIT n)"],
                    ));
                }
                if limit.is_none() {
                    // ORDER BY alone does not change which rows a write touches.
                    c.note(leaf, Tier::Exact, "", None)?;
                    return Ok(wh);
                }
                c.note(
                    leaf,
                    Tier::Emulated,
                    format!(
                        "no direct form: rows are picked by `{id}` in a subquery, which needs an                          ordinary table with a physical row identifier"
                    ),
                    None,
                )?;
                let a = alias
                    .map(|a| format!(" AS {}", self.id(a)))
                    .unwrap_or_default();
                Ok(format!(
                    " WHERE {id} IN (SELECT {id} FROM {}{a}{wh}{order}{lim})",
                    self.name(table)
                ))
            }
        }
    }

    /// An operand of a binary/unary/predicate: parenthesise anything that is not atomic, so the
    /// output never depends on the target's precedence table.
    /// An operand that may be a byte literal; `ok` says everything it meets is bytes too.
    fn bytes_operand(&self, e: &Expr, ok: bool, c: &mut Ctx) -> R<String> {
        let saved = std::mem::replace(&mut c.bytes_ok, ok && is_byte_literal(e));
        let out = self.operand(e, c);
        c.bytes_ok = saved;
        out
    }

    /// A value stored in `column` of `table`.
    fn stored(&self, e: &Expr, table: &Name, column: &str, c: &mut Ctx) -> R<String> {
        let ok = is_byte_literal(e)
            && c.opts
                .schema
                .as_ref()
                .and_then(|s| s.get(table, column))
                .is_some_and(crate::schema::Column::is_bytes);
        let saved = std::mem::replace(&mut c.bytes_ok, ok);
        let out = self.expr(e, c);
        c.bytes_ok = saved;
        out
    }

    fn operand(&self, e: &Expr, c: &mut Ctx) -> R<String> {
        let s = self.expr(e, c)?;
        Ok(match e {
            Expr::Binary { .. }
            | Expr::Unary { .. }
            | Expr::IsNull { .. }
            | Expr::IsBool { .. }
            | Expr::InList { .. }
            | Expr::InSubquery { .. }
            | Expr::Between { .. }
            | Expr::Regexp { .. }
            | Expr::Like { .. } => format!("({s})"),
            Expr::Nested(inner) => self.operand(inner, c)?,
            _ => s,
        })
    }

    fn window(&self, w: &Window, c: &mut Ctx) -> R<String> {
        let mut parts = Vec::new();
        if !w.partition_by.is_empty() {
            let p = w
                .partition_by
                .iter()
                .map(|e| self.expr(e, c))
                .collect::<R<Vec<_>>>()?;
            parts.push(format!("PARTITION BY {}", p.join(", ")));
        }
        if !w.order_by.is_empty() {
            parts.push(format!("ORDER BY {}", self.order_items(&w.order_by, c)?));
        }
        if let Some(f) = &w.frame {
            let u = match f.units {
                FrameUnits::Rows => "ROWS",
                FrameUnits::Range => "RANGE",
                FrameUnits::Groups => "GROUPS",
            };
            let b = |x: &FrameBound, c: &mut Ctx| -> R<String> {
                Ok(match x {
                    FrameBound::CurrentRow => "CURRENT ROW".to_string(),
                    FrameBound::Preceding(None) => "UNBOUNDED PRECEDING".to_string(),
                    FrameBound::Following(None) => "UNBOUNDED FOLLOWING".to_string(),
                    FrameBound::Preceding(Some(e)) => format!("{} PRECEDING", self.expr(e, c)?),
                    FrameBound::Following(Some(e)) => format!("{} FOLLOWING", self.expr(e, c)?),
                })
            };
            let s = match &f.end {
                None => format!("{u} {}", b(&f.start, c)?),
                Some(e) => format!("{u} BETWEEN {} AND {}", b(&f.start, c)?, b(e, c)?),
            };
            parts.push(s);
        }
        Ok(parts.join(" "))
    }

    fn expr(&self, e: &Expr, c: &mut Ctx) -> R<String> {
        Ok(match e {
            Expr::Column(n) if c.in_upsert && n.0.len() == 2 && n.0[0] == "excluded" => {
                self.t.excluded_ref(&self.id(&n.0[1]))
            }
            // MySQL writes the existing row's column unqualified in ON DUPLICATE KEY UPDATE.
            Expr::Column(n)
                if c.in_upsert
                    && n.0.len() == 1
                    && matches!(c.source, "mysql" | "mariadb")
                    && c.upsert_table.is_some() =>
            {
                format!(
                    "{}.{}",
                    c.upsert_table.as_deref().unwrap_or(""),
                    self.id(&n.0[0])
                )
            }
            Expr::Column(n) => self.name(n),
            Expr::DefaultValue => self.t.default_value(c)?,
            Expr::Literal(l) => match l {
                Literal::Null => "NULL".to_string(),
                Literal::Bool(b) => self.t.bool_literal(*b, c)?,
                Literal::Number(n) => n.clone(),
                Literal::String(s) => self.t.string_literal(s),
                Literal::Bytes(b) => {
                    if !c.bytes_ok && dialect_family(c.source) != dialect_family(c.target) {
                        return Err(c.refuse(
                            "byte_literal",
                            "engines read a byte literal differently next to a number or text: MySQL takes it as the number or the string, SQLite never equates it with either, PostgreSQL stores it in a text column as `\\x..`",
                            &[
                                "compare or assign it only with a column the schema declares as blob, binary or bytea",
                                "or bind the bytes as a parameter",
                            ],
                        ));
                    }
                    self.t.bytes_literal(b)
                }
            },
            Expr::Param(n) => {
                c.max_param = c.max_param.max(*n);
                c.param_order.push(*n);
                c.scalar_params.insert(*n);
                self.t.placeholder(*n)
            }
            Expr::AnyParam {
                expr,
                param,
                negated,
            } => {
                let lhs = self.operand(expr, c)?;
                c.max_param = c.max_param.max(*param);
                c.param_order.push(*param);
                let ph = self.t.placeholder(*param);
                self.t.array_membership(&lhs, &ph, *negated, *param, c)?
            }
            Expr::Nested(inner) => self.expr(inner, c)?,
            Expr::Unary { op, expr } => {
                let o = self.operand(expr, c)?;
                match op {
                    UnaryOp::Not => format!("NOT {o}"),
                    UnaryOp::Minus => format!("-{o}"),
                    UnaryOp::Plus => format!("+{o}"),
                }
            }
            Expr::Binary {
                op: op @ (BinaryOp::JsonPath | BinaryOp::JsonPathText),
                left,
                right,
            } => {
                let l = self.operand(left, c)?;
                let r = self.operand(right, c)?;
                self.t
                    .json_path_access(*op == BinaryOp::JsonPathText, &l, &r, c)?
            }
            Expr::Binary {
                op: op @ (BinaryOp::JsonGet | BinaryOp::JsonGetText),
                left,
                right,
            } => {
                let l = self.operand(left, c)?;
                let r = self.operand(right, c)?;
                self.t
                    .json_access(*op == BinaryOp::JsonGetText, &l, &r, c)?
            }
            Expr::Binary {
                op: op @ (BinaryOp::Plus | BinaryOp::Minus),
                left,
                right,
            } if matches!(&**right, Expr::Function(f) if f.name == "make_interval") => {
                let Expr::Function(f) = &**right else {
                    unreachable!()
                };
                let mut parts = Vec::new();
                for a in &f.args {
                    match a {
                        FunctionArg::Named { name, value } => {
                            parts.push((name.clone(), self.expr(value, c)?))
                        }
                        FunctionArg::Expr(_) => {
                            return Err(c.refuse(
                                "fn:make_interval",
                                "positional make_interval arguments are not in the IR; use named notation",
                                &[],
                            ));
                        }
                    }
                }
                let l = self.operand(left, c)?;
                let minus = *op == BinaryOp::Minus;
                match self.t.interval_arith(minus, &l, &parts, c)? {
                    Some(text) => text,
                    None => {
                        c.interval_notation = true;
                        let r = self.expr(right, c);
                        c.interval_notation = false;
                        let r = r?;
                        format!("{l} {} {r}", if minus { "-" } else { "+" })
                    }
                }
            }
            Expr::Binary {
                op: BinaryOp::NullSafeEq,
                left,
                right,
            } => {
                let ok = all_bytes(&[left, right], c);
                let l = self.bytes_operand(left, ok, c)?;
                let r = self.bytes_operand(right, ok, c)?;
                let text = self.t.null_safe_eq(&l, &r, c)?;
                format!("({text})")
            }
            Expr::Binary { op, left, right } => {
                // `date + 1` or `timestamp - timestamp` is accepted by every engine and means
                // something different in each, so the operator is not carried across.
                if matches!(op, BinaryOp::Plus | BinaryOp::Minus)
                    && c.source != c.target
                    && !(matches!(c.source, "mysql" | "mariadb")
                        && matches!(c.target, "mysql" | "mariadb"))
                    && (c.scopes.is_temporal(left) || c.scopes.is_temporal(right))
                {
                    return Err(c.refuse(
                        "temporal_arithmetic",
                        "+ and - on a date or time mean different things in the two engines",
                        &["add or subtract an interval, or compute it in the application"],
                    ));
                }
                let sym = match op {
                    BinaryOp::Eq => "=",
                    BinaryOp::NotEq => "<>",
                    BinaryOp::Lt => "<",
                    BinaryOp::LtEq => "<=",
                    BinaryOp::Gt => ">",
                    BinaryOp::GtEq => ">=",
                    BinaryOp::And => "AND",
                    BinaryOp::Or => "OR",
                    BinaryOp::Plus => "+",
                    BinaryOp::Minus => "-",
                    BinaryOp::Multiply => "*",
                    BinaryOp::Divide => "/",
                    BinaryOp::Modulo => "%",
                    BinaryOp::Concat => "||",
                    BinaryOp::IntDivide => "/",
                    BinaryOp::BitAnd => "&",
                    BinaryOp::BitOr => "|",
                    BinaryOp::BitXor => "#",
                    BinaryOp::ShiftLeft => "<<",
                    BinaryOp::ShiftRight => ">>",
                    BinaryOp::Xor => "<>",
                    BinaryOp::JsonGet
                    | BinaryOp::JsonGetText
                    | BinaryOp::JsonPath
                    | BinaryOp::JsonPathText => unreachable!("handled above"),
                    BinaryOp::NullSafeEq => unreachable!("handled above"),
                };
                let numeric = is_numeric(left)
                    || is_numeric(right)
                    || c.scopes.is_non_text_column(left)
                    || c.scopes.is_non_text_column(right);
                if !numeric
                    && matches!(
                        op,
                        BinaryOp::Eq
                            | BinaryOp::NotEq
                            | BinaryOp::Lt
                            | BinaryOp::LtEq
                            | BinaryOp::Gt
                            | BinaryOp::GtEq
                    )
                {
                    self.collation_note("text_comparison", &[left, right], c)?;
                }
                self.t.binary_op(*op, numeric, c)?;
                let ok = matches!(
                    op,
                    BinaryOp::Eq
                        | BinaryOp::NotEq
                        | BinaryOp::Lt
                        | BinaryOp::LtEq
                        | BinaryOp::Gt
                        | BinaryOp::GtEq
                ) && all_bytes(&[left, right], c);
                let l = self.bytes_operand(left, ok, c)?;
                let r = self.bytes_operand(right, ok, c)?;
                match self.t.binary_override(*op, &l, &r, numeric, c)? {
                    Some(text) => text,
                    None => format!("{l} {sym} {r}"),
                }
            }
            Expr::IsNull { expr, negated } => {
                format!(
                    "{} IS {}NULL",
                    self.operand(expr, c)?,
                    if *negated { "NOT " } else { "" }
                )
            }
            Expr::IsBool {
                expr,
                value,
                negated,
            } => {
                format!(
                    "{} IS {}{}",
                    self.operand(expr, c)?,
                    if *negated { "NOT " } else { "" },
                    if *value { "TRUE" } else { "FALSE" }
                )
            }
            Expr::InList {
                expr,
                list,
                negated,
            } => {
                let all: Vec<&Expr> = std::iter::once(&**expr).chain(list).collect();
                let ok = all_bytes(&all, c);
                let l = list
                    .iter()
                    .map(|x| match is_byte_literal(x) {
                        true => self.bytes_operand(x, ok, c),
                        false => self.expr(x, c),
                    })
                    .collect::<R<Vec<_>>>()?;
                format!(
                    "{} {}IN ({})",
                    self.bytes_operand(expr, ok, c)?,
                    if *negated { "NOT " } else { "" },
                    l.join(", ")
                )
            }
            Expr::InSubquery {
                expr,
                query,
                negated,
            } => format!(
                "{} {}IN ({})",
                self.operand(expr, c)?,
                if *negated { "NOT " } else { "" },
                self.query(query, c)?
            ),
            Expr::Between {
                expr,
                low,
                high,
                negated,
            } => {
                if !(is_numeric(low)
                    || is_numeric(high)
                    || is_numeric(expr)
                    || c.scopes.is_non_text_column(low)
                    || c.scopes.is_non_text_column(high)
                    || c.scopes.is_non_text_column(expr))
                {
                    self.collation_note("text_comparison", &[expr, low, high], c)?;
                }
                self.t.between(
                    is_numeric(low)
                        || is_numeric(high)
                        || is_numeric(expr)
                        || c.scopes.is_non_text_column(low)
                        || c.scopes.is_non_text_column(high)
                        || c.scopes.is_non_text_column(expr),
                    c,
                )?;
                let ok = all_bytes(&[expr, low, high], c);
                format!(
                    "{} {}BETWEEN {} AND {}",
                    self.bytes_operand(expr, ok, c)?,
                    if *negated { "NOT " } else { "" },
                    self.bytes_operand(low, ok, c)?,
                    self.bytes_operand(high, ok, c)?
                )
            }
            Expr::Like {
                expr,
                pattern,
                negated,
                case_insensitive,
                escape,
                binary,
            } => {
                // A binary match compares bytes on the source too: its collation does not apply.
                if !*binary {
                    self.collation_note("like", &[expr], c)?;
                }
                let l = self.operand(expr, c)?;
                let r = self.operand(pattern, c)?;
                let esc_txt = match escape {
                    Some(e) if !is_backslash(e) => Some(self.expr(e, c)?),
                    _ => None,
                };
                let esc = match (escape, &esc_txt) {
                    (None, _) => Escape::None,
                    (Some(e), _) if is_backslash(e) => Escape::Default,
                    (Some(_), Some(t)) => Escape::Custom(t),
                    (Some(_), None) => Escape::None,
                };
                if *binary {
                    self.t
                        .like_binary(&l, pattern, &r, *negated, escape.as_deref(), esc, c)?
                } else {
                    self.t.like(&l, &r, *negated, *case_insensitive, esc, c)?
                }
            }
            Expr::Regexp {
                expr,
                pattern,
                negated,
            } => {
                let l = self.operand(expr, c)?;
                let r = self.operand(pattern, c)?;
                self.t.regexp(&l, &r, *negated, c)?
            }
            Expr::Case {
                operand,
                branches,
                else_,
            } => {
                let mut s = String::from("CASE");
                if let Some(o) = operand {
                    s.push_str(&format!(" {}", self.operand(o, c)?));
                }
                for (w, t) in branches {
                    s.push_str(&format!(
                        " WHEN {} THEN {}",
                        self.expr(w, c)?,
                        self.expr(t, c)?
                    ));
                }
                if let Some(e) = else_ {
                    s.push_str(&format!(" ELSE {}", self.expr(e, c)?));
                }
                s.push_str(" END");
                s
            }
            Expr::Cast { expr, ty } => {
                let inner = self.expr(expr, c)?;
                self.t.cast(&inner, ty, c)?
            }
            Expr::Function(f) => {
                let mut args = Vec::new();
                for a in &f.args {
                    args.push(match a {
                        FunctionArg::Expr(e) => self.expr(e, c)?,
                        FunctionArg::Named { name, value } => {
                            if !c.interval_notation {
                                self.t.feature("named_arg", c)?;
                            }
                            format!("{} => {}", self.id(name), self.expr(value, c)?)
                        }
                    });
                }
                if !f.order_by.is_empty() {
                    c.agg_order = Some(self.order_items(&f.order_by, c)?);
                }
                // Two or more arguments make SQLite's min/max a scalar function. No other
                // dialect has that spelling, so it is only written back to SQLite.
                if matches!(f.name.as_str(), "min" | "max")
                    && f.args.len() > 1
                    && !(c.source == "sqlite" && self.t.name() == "sqlite")
                {
                    return Err(c.refuse(
                        &format!("fn:{}.scalar", f.name),
                        "min/max of two or more arguments is SQLite's scalar function; elsewhere these names are aggregates of one",
                        &["write it as a CASE expression that states what a NULL argument gives"],
                    ));
                }
                let s = self.t.function(f, &args, c);
                if c.agg_order.take().is_some() && s.is_ok() {
                    return Err(c.refuse(
                        &format!("fn:{}.order_by", f.name),
                        "this target cannot honour an ORDER BY inside this aggregate",
                        &["order in a subquery", "use string_agg, which is translated"],
                    ));
                }
                let mut s = s?;
                if !f.order_by.is_empty() {
                    c.note(format!("fn:{}.order_by", f.name), Tier::Exact, "", None)?;
                }
                if let Some(flt) = &f.filter {
                    self.t.feature("filter_clause", c)?;
                    s.push_str(&format!(" FILTER (WHERE {})", self.expr(flt, c)?));
                }
                if let Some(w) = &f.over {
                    self.t.feature("window_function", c)?;
                    s.push_str(&format!(" OVER ({})", self.window(w, c)?));
                }
                s
            }
            Expr::Trim { expr, side, chars } => {
                let e = self.expr(expr, c)?;
                let ch = chars.as_ref().map(|x| self.expr(x, c)).transpose()?;
                self.t.trim(*side, &e, ch.as_deref(), c)?
            }
            Expr::Extract { field, expr } => {
                if field == "epoch" && is_clock_call(expr) {
                    return self.t.epoch_of_clock(c);
                }
                if field == "epoch"
                    && let Some((a, b)) = difference_operands(expr)
                {
                    let (l, r) = (self.operand(a, c)?, self.operand(b, c)?);
                    if let Some(text) = self.t.epoch_of_difference(&l, &r, c)? {
                        return Ok(text);
                    }
                }
                let e = self.expr(expr, c)?;
                self.t.extract(field, &e, is_difference(expr), c)?
            }
            Expr::ArrayLiteral(items) => {
                let parts = items
                    .iter()
                    .map(|x| self.expr(x, c))
                    .collect::<R<Vec<_>>>()?;
                self.t.array_literal(&parts, c)?
            }
            Expr::AtTimeZone { expr, zone } => {
                self.t.at_time_zone(c)?;
                format!(
                    "({} AT TIME ZONE {})",
                    self.expr(expr, c)?,
                    self.expr(zone, c)?
                )
            }
            Expr::ArraySubquery(q) => {
                self.t.array_subquery(c)?;
                format!("ARRAY({})", self.query(q, c)?)
            }
            Expr::Subquery(q) => format!("({})", self.query(q, c)?),
            Expr::Exists { query, negated } => format!(
                "{}EXISTS ({})",
                if *negated { "NOT " } else { "" },
                self.query(query, c)?
            ),
        })
    }
}

/// True when the expression is *syntactically* numeric, so comparing it involves no text collation.
/// Conservative: a bare column or parameter is unknown and returns false.
pub(crate) fn is_numeric(e: &Expr) -> bool {
    match e {
        Expr::Literal(Literal::Number(_)) => true,
        Expr::Nested(x) => is_numeric(x),
        Expr::Unary {
            op: UnaryOp::Minus | UnaryOp::Plus,
            expr,
        } => is_numeric(expr),
        Expr::Binary {
            op:
                BinaryOp::Plus
                | BinaryOp::Minus
                | BinaryOp::Multiply
                | BinaryOp::Divide
                | BinaryOp::Modulo,
            ..
        } => true,
        Expr::Function(f) => matches!(
            f.name.as_str(),
            "count" | "sum" | "avg" | "length" | "char_length" | "abs"
        ),
        Expr::Cast { ty, .. } => matches!(
            ty,
            SqlType::SmallInt
                | SqlType::Integer
                | SqlType::BigInt
                | SqlType::Real
                | SqlType::Double
                | SqlType::Numeric { .. }
        ),
        _ => false,
    }
}

/// A (possibly parenthesised) interval literal: `ts +/- it` has the type of `ts`.
fn is_interval(e: &Expr) -> bool {
    match e {
        Expr::Nested(x) => is_interval(x),
        Expr::Function(f) => f.name == "make_interval",
        _ => false,
    }
}

/// The operands of a (possibly parenthesised) subtraction of anything but an interval literal.
fn difference_operands(e: &Expr) -> Option<(&Expr, &Expr)> {
    match e {
        Expr::Nested(x) => difference_operands(x),
        Expr::Binary {
            op: BinaryOp::Minus,
            left,
            right,
        } if !is_interval(right) => Some((left, right)),
        _ => None,
    }
}

/// `clock_timestamp()`: the wall clock at the call.
pub(crate) fn is_clock_call(e: &Expr) -> bool {
    match e {
        Expr::Nested(x) => is_clock_call(x),
        Expr::Function(f) => {
            f.name == "clock_timestamp"
                && f.args.is_empty()
                && !f.distinct
                && !f.star
                && f.filter.is_none()
                && f.over.is_none()
        }
        _ => false,
    }
}

/// A (possibly parenthesised) subtraction: for a timestamp operand this is an interval. Shifting by
/// an interval literal keeps the type of the left side.
pub(crate) fn is_difference(e: &Expr) -> bool {
    match e {
        Expr::Nested(x) => is_difference(x),
        Expr::Binary {
            op: BinaryOp::Plus | BinaryOp::Minus,
            left,
            right,
        } if is_interval(right) => is_difference(left),
        Expr::Binary {
            op: BinaryOp::Minus,
            ..
        } => true,
        _ => false,
    }
}

fn is_backslash(e: &Expr) -> bool {
    matches!(e, Expr::Literal(Literal::String(s)) if s == "\\")
}
