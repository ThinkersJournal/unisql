// SPDX-License-Identifier: MIT OR Apache-2.0
//! What `sql!` embeds equals what `unisql::translate` returns, and the value is usable in `const`.

use unisql::{Allowance, Options};
use unisql_embed::{Binding, Query, Target};
use unisql_macros::sql;

const UPSERT: &str =
    "INSERT INTO kv (k, v) VALUES ($1, $2) ON CONFLICT (k) DO UPDATE SET v = EXCLUDED.v";

const Q: Query = sql!(
    source = postgres,
    targets = [sqlite, mysql, mariadb, postgres],
    allow = [upsert_any_unique_key],
    requires = ["upsert"],
    forbids = ["fn:md5"],
    "INSERT INTO kv (k, v) VALUES ($1, $2) ON CONFLICT (k) DO UPDATE SET v = EXCLUDED.v"
);

const SQLITE: &str = match Q.for_target(Target::Sqlite) {
    Some(r) => r.sql,
    None => "",
};

#[test]
fn embedded_text_equals_translate_for_every_target() {
    let opts = Options::default().with(Allowance::UpsertAnyUniqueKey);
    assert_eq!(Q.params, 2);
    assert_eq!(Q.rendered.len(), 4);
    for r in Q.rendered {
        let t = unisql::translate(UPSERT, "postgres", r.target.name(), &opts).unwrap();
        assert_eq!(r.sql, t.sql, "{:?}", r.target);
        assert_eq!(r.param_order, t.param_order.as_slice());
        assert_eq!(r.param_bindings.len(), t.param_bindings.len());
        assert!(r.param_bindings.iter().all(|b| *b == Binding::Scalar));
    }
    assert!(Q.uses("upsert"));
    assert!(!Q.uses("fn:md5"));
}

#[test]
fn the_value_is_a_const() {
    assert!(SQLITE.contains("ON CONFLICT"), "{SQLITE}");
}

#[test]
fn an_unnamed_target_is_absent() {
    const ONE: Query = sql!(source = postgres, targets = [sqlite], "SELECT 1");
    assert!(ONE.for_target(Target::Sqlite).is_some());
    assert!(ONE.for_target(Target::Mysql).is_none());
}

#[test]
fn the_crate_argument_redirects_the_expansion_path() {
    mod mine {
        pub use unisql_embed::*;
    }
    const R: mine::Query = sql!(
        crate = mine,
        source = postgres,
        targets = [sqlite],
        "SELECT 1"
    );
    assert_eq!(R.params, 0);
}

#[test]
fn arguments_come_back_as_a_tuple_after_the_count_is_checked() {
    let (q, (a, b)) = sql!(
        source = postgres,
        targets = [sqlite],
        allow = [text_collation],
        "SELECT a FROM t WHERE x = $1 AND y = $2",
        7_i64,
        "name"
    );
    assert_eq!((q.params, a, b), (2, 7_i64, "name"));
    // no arguments given: the bare Query, as before
    const BARE: Query = sql!(source = postgres, targets = [sqlite], "SELECT 1");
    assert_eq!(BARE.params, 0);
    // a trailing comma with no arguments is still the bare Query
    let bare: Query = sql!(source = postgres, targets = [sqlite], "SELECT 1",);
    assert_eq!(bare.params, 0);
}

// `schema = ".."` is relative to this crate's manifest directory and read at build time.
#[test]
fn a_schema_file_feeds_the_checks_and_the_translator() {
    // `n` is BIGINT in tests/schema.sql: no `text_collation` is asked for on MySQL
    const Q: Query = sql!(
        source = postgres,
        targets = [mysql],
        schema = "tests/schema.sql",
        "SELECT k FROM kv WHERE n < $1"
    );
    assert_eq!(Q.params, 1);
}

#[test]
fn an_inline_schema_works_the_same() {
    const Q: Query = sql!(
        source = postgres,
        targets = [mysql],
        schema_ddl = "CREATE TABLE kv (k TEXT PRIMARY KEY, n BIGINT NOT NULL);",
        "SELECT k FROM kv WHERE n < $1"
    );
    assert_eq!(Q.params, 1);
}

#[test]
fn a_json_schema_is_read_as_a_snapshot() {
    // `n` is BIGINT in tests/schema.json: no `text_collation` is asked for on MySQL
    const Q: Query = sql!(
        source = postgres,
        targets = [mysql],
        schema = "tests/schema.json",
        "SELECT k FROM kv WHERE n < $1"
    );
    assert_eq!(Q.params, 1);
}

// ---- embed equals core (MACROS.md section 3: `Binding` mirrors `unisql::ParamBinding`)

/// Exhaustive on purpose: a new `unisql::ParamBinding` variant stops this compiling until the embed
/// mirror (and the macro's `binding()` map) learns it.
fn mirror(b: unisql::ParamBinding) -> Binding {
    match b {
        unisql::ParamBinding::Scalar => Binding::Scalar,
        unisql::ParamBinding::NativeArray => Binding::NativeArray,
        unisql::ParamBinding::JsonArrayText => Binding::JsonArrayText,
        unisql::ParamBinding::EpochSeconds => Binding::EpochSeconds,
        unisql::ParamBinding::JsonText => Binding::JsonText,
    }
}

#[test]
fn the_embed_binding_names_equal_the_core_binding_names() {
    use unisql::ParamBinding as P;
    for core in [
        P::Scalar,
        P::NativeArray,
        P::JsonArrayText,
        P::EpochSeconds,
        P::JsonText,
    ] {
        let embed = format!("{:?}", mirror(core)).to_ascii_lowercase();
        assert_eq!(embed, core.name().replace('_', ""), "{core:?}");
    }
}

#[test]
fn the_macro_embeds_the_bindings_translate_reports_for_an_array_parameter() {
    const SQL: &str = "SELECT id FROM users WHERE id = ANY($1)";
    const Q: Query = sql!(
        source = postgres,
        targets = [postgres, sqlite, mysql],
        allow = [array_null_semantics],
        "SELECT id FROM users WHERE id = ANY($1)"
    );
    let opts = Options::default().with(Allowance::ArrayNullSemantics);
    assert_eq!(Q.rendered.len(), 3);
    let mut non_scalar = 0;
    for r in Q.rendered {
        let t = unisql::translate(SQL, "postgres", r.target.name(), &opts).unwrap();
        let want: Vec<Binding> = t.param_bindings.iter().map(|b| mirror(*b)).collect();
        assert_eq!(r.param_bindings, want.as_slice(), "{:?}", r.target);
        non_scalar += want.iter().filter(|b| **b != Binding::Scalar).count();
    }
    // control: the comparison is not vacuous; some target binds the array other than as a scalar
    assert!(non_scalar > 0, "no target reported a non-scalar binding");
}

// ---- a schema file is registered with cargo (MACROS.md section 6)

/// `sql!(schema = "path")` expands to `const _: &str = include_str!(path)`, so rustc lists the file in
/// this test binary's dep-info (`deps/expand-<hash>.d`), which is how cargo knows to rebuild when
/// the file changes. Reading the dep-info is the check: the expansion cannot be inspected from here.
#[test]
fn a_schema_file_named_in_a_call_is_a_dependency_of_the_caller() {
    // keep both calls so this binary names each file
    const _A: Query = sql!(
        source = postgres,
        targets = [mysql],
        schema = "tests/schema.sql",
        "SELECT k FROM kv WHERE n < $1"
    );
    const _B: Query = sql!(
        source = postgres,
        targets = [mysql],
        schema = "tests/schema.json",
        "SELECT k FROM kv WHERE n < $1"
    );
    let exe = std::env::current_exe().unwrap();
    let dep_info = exe.with_extension("d");
    let text = std::fs::read_to_string(&dep_info)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dep_info.display()))
        .replace('\\', "/");
    // control: the dep-info lists this test's own source, so the file was read and has the right shape
    assert!(
        text.contains("tests/expand.rs"),
        "no own source in {}",
        dep_info.display()
    );
    assert!(
        text.contains("tests/schema.sql"),
        "schema.sql is not tracked"
    );
    assert!(
        text.contains("tests/schema.json"),
        "schema.json is not tracked"
    );
}
