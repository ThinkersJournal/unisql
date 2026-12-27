// SPDX-License-Identifier: MIT OR Apache-2.0
//! `sql!`: check a literal SQL statement and translate it for each named target at build time.
//!
//! ```
//! const Q: unisql_embed::Query = unisql_macros::sql!(
//!     source = postgres,
//!     targets = [sqlite, mysql],
//!     allow = [text_collation],
//!     requires = ["ordered_comparison"],
//!     forbids = ["fn:md5"],
//!     "SELECT a FROM t WHERE name < $1"
//! );
//! ```
//!
//! The expansion is a `const` expression of type `unisql_embed::Query`: the translated text, parameter
//! order and bindings of every target, as `&'static` data. See `docs/MACROS.md`.
//!
//! * `source` and `targets` are required; there is no default set.
//! * `allow` takes `Allowance` names; a construct that is only conditionally portable builds only when
//!   its allowance is named here.
//! * `schema = "file"` / `schema_ddl = ".."` give the tables the statement runs against: DDL in the
//!   source dialect, or (a `.json` file) a schema snapshot. The path is relative to the crate's manifest
//!   directory. A schema lets the translator and `SchemaChecker` use column facts.
//! * `params = (i64, String)` declares the Rust type of each `$n`, in order. The count must equal the
//!   statement's parameters (and the trailing arguments, when given); a [`Checker`](unisql_macro_core::Checker)
//!   reads the types as `CheckContext::param_types`. UniSQL checks only the count.
//! * `requires` / `forbids` assert construct ids (the ids a `Report` uses).
//! * `crate = path` names the path of `unisql_embed` in the expansion (default `::unisql_embed`), so a
//!   crate that re-exports it can point the macro at its own re-export.
//!
//! The statement is a string literal. It may be followed by one argument per parameter
//! (`sql!(.., "SELECT .. $1 .. $2", a, b)`): the count is checked against the statement's `$n` at build
//! time and the expansion is the tuple `(Query, (a, b))`. Nothing is bound; the driver does that.

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{quote, quote_spanned};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned as _;
use syn::{Expr, Ident, LitStr, Path, Token, bracketed};
use unisql_macro_core::{Input, Kind, expand};

/// Check and translate a statement for the named targets. See the crate documentation.
#[proc_macro]
pub fn sql(input: TokenStream) -> TokenStream {
    let parsed = match syn::parse::<Call>(input) {
        Ok(c) => c,
        Err(e) => return e.to_compile_error().into(),
    };
    run(parsed).into()
}

struct Spanned<T> {
    value: T,
    span: Span,
}

#[derive(Default)]
struct Call {
    source: Option<Spanned<String>>,
    targets: Option<Spanned<Vec<String>>>,
    allow: Option<Spanned<Vec<String>>>,
    requires: Option<Spanned<Vec<String>>>,
    forbids: Option<Spanned<Vec<String>>>,
    schema: Option<Spanned<String>>,
    schema_ddl: Option<Spanned<String>>,
    params: Option<Spanned<Vec<String>>>,
    embed: Option<Path>,
    sql: Option<Spanned<String>>,
    args: Option<Spanned<Vec<Expr>>>,
}

fn idents(input: ParseStream) -> syn::Result<Spanned<Vec<String>>> {
    let content;
    let bracket = bracketed!(content in input);
    let list = Punctuated::<Ident, Token![,]>::parse_terminated(&content)?;
    Ok(Spanned {
        value: list.iter().map(|i| i.to_string()).collect(),
        span: bracket.span.join(),
    })
}

fn strings(input: ParseStream) -> syn::Result<Spanned<Vec<String>>> {
    let content;
    let bracket = bracketed!(content in input);
    let list = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;
    Ok(Spanned {
        value: list.iter().map(|s| s.value()).collect(),
        span: bracket.span.join(),
    })
}

impl Parse for Call {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut call = Call::default();
        while !input.is_empty() {
            if input.peek(LitStr) {
                let lit: LitStr = input.parse()?;
                if call.sql.is_some() {
                    return Err(syn::Error::new(lit.span(), "the statement is given twice"));
                }
                call.sql = Some(Spanned {
                    value: lit.value(),
                    span: lit.span(),
                });
                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                    let rest = Punctuated::<Expr, Token![,]>::parse_terminated(input)?;
                    if !rest.is_empty() {
                        call.args = Some(Spanned {
                            span: rest.span(),
                            value: rest.into_iter().collect(),
                        });
                    }
                }
                break;
            }
            let key: syn::Ident = if input.peek(Token![crate]) {
                input.parse::<Token![crate]>()?;
                Ident::new("crate", Span::call_site())
            } else {
                input.parse()?
            };
            input.parse::<Token![=]>()?;
            let dup = |name: &str| syn::Error::new(key.span(), format!("`{name}` is given twice"));
            match key.to_string().as_str() {
                "source" => {
                    let v: Ident = input.parse()?;
                    if call.source.is_some() {
                        return Err(dup("source"));
                    }
                    call.source = Some(Spanned {
                        value: v.to_string(),
                        span: v.span(),
                    });
                }
                "targets" => {
                    if call.targets.is_some() {
                        return Err(dup("targets"));
                    }
                    call.targets = Some(idents(input)?);
                }
                "allow" => {
                    if call.allow.is_some() {
                        return Err(dup("allow"));
                    }
                    call.allow = Some(idents(input)?);
                }
                "params" => {
                    if call.params.is_some() {
                        return Err(dup("params"));
                    }
                    let content;
                    let paren = syn::parenthesized!(content in input);
                    let list = Punctuated::<syn::Type, Token![,]>::parse_terminated(&content)?;
                    call.params = Some(Spanned {
                        value: list.iter().map(|t| quote!(#t).to_string()).collect(),
                        span: paren.span.join(),
                    });
                }
                "requires" => {
                    if call.requires.is_some() {
                        return Err(dup("requires"));
                    }
                    call.requires = Some(strings(input)?);
                }
                "forbids" => {
                    if call.forbids.is_some() {
                        return Err(dup("forbids"));
                    }
                    call.forbids = Some(strings(input)?);
                }
                "schema" | "schema_ddl" => {
                    let lit: LitStr = input.parse()?;
                    let slot = if key == "schema" {
                        &mut call.schema
                    } else {
                        &mut call.schema_ddl
                    };
                    if slot.is_some() {
                        return Err(dup(&key.to_string()));
                    }
                    *slot = Some(Spanned {
                        value: lit.value(),
                        span: lit.span(),
                    });
                }
                "crate" => {
                    if call.embed.is_some() {
                        return Err(dup("crate"));
                    }
                    call.embed = Some(input.parse()?);
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!(
                            "unknown argument `{other}` (known: source, targets, allow, requires, forbids, schema, schema_ddl, params, crate)"
                        ),
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(call)
    }
}

fn error(span: Span, message: &str) -> TokenStream2 {
    quote_spanned!(span => ::core::compile_error!(#message))
}

fn variant(dialect: &str) -> Ident {
    let name = match dialect {
        "postgres" => "Postgres",
        "sqlite" => "Sqlite",
        "mysql" => "Mysql",
        _ => "Mariadb",
    };
    Ident::new(name, Span::call_site())
}

fn binding(b: unisql_macro_core::ParamBinding) -> &'static str {
    match b {
        unisql_macro_core::ParamBinding::Scalar => "Scalar",
        unisql_macro_core::ParamBinding::NativeArray => "NativeArray",
        unisql_macro_core::ParamBinding::JsonArrayText => "JsonArrayText",
        unisql_macro_core::ParamBinding::EpochSeconds => "EpochSeconds",
        unisql_macro_core::ParamBinding::JsonText => "JsonText",
    }
}

/// The schema a call names, if any, and the absolute path to track when it came from a file.
fn load_schema(
    path: &Option<Spanned<String>>,
    ddl: &Option<Spanned<String>>,
    source: &str,
) -> Result<(Option<unisql::Schema>, Option<String>), TokenStream2> {
    let (text, span, tracked) = match (path, ddl) {
        (None, None) => return Ok((None, None)),
        (Some(p), Some(_)) => {
            return Err(error(p.span, "give `schema` or `schema_ddl`, not both"));
        }
        (None, Some(d)) => (d.value.clone(), d.span, None),
        (Some(p), None) => {
            let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
            let full = std::path::Path::new(&dir).join(&p.value);
            let text = std::fs::read_to_string(&full).map_err(|_| {
                error(
                    p.span,
                    &format!(
                        "cannot read the schema file `{}` (the path is relative to the crate's manifest directory)",
                        p.value
                    ),
                )
            })?;
            (text, p.span, Some(full.to_string_lossy().into_owned()))
        }
    };
    // A `.json` file is a schema snapshot (`unisql::Snapshot`), not DDL.
    let json = tracked.as_deref().is_some_and(|p| p.ends_with(".json"));
    // An unknown source dialect is reported by the checks that follow; there is nothing to read with.
    if !json && !unisql::dialects().contains(&source) {
        return Ok((None, tracked));
    }
    let read = |text: &str| -> Result<unisql::Schema, String> {
        if json {
            unisql::Snapshot::from_json(text)
                .map(|s| s.schema)
                .map_err(|e| e.to_string())
        } else {
            unisql::schema_from_ddl(text, source)
                .map(|d| d.schema)
                .map_err(|e| format!("cannot read the schema: {e}"))
        }
    };
    match cached_schema(json, source, &text, read) {
        Ok(schema) => Ok((Some(schema), tracked)),
        Err(e) => Err(error(span, &e)),
    }
}

type SchemaKey = (bool, String, String);

/// A crate with many `sql!` calls names the same schema in each; the proc-macro library lives for the
/// whole compiler run, so a parsed schema is kept by its (kind, dialect, text), and an edited file
/// is a different key. Only successful reads are kept.
fn cached_schema(
    json: bool,
    source: &str,
    text: &str,
    read: impl FnOnce(&str) -> Result<unisql::Schema, String>,
) -> Result<unisql::Schema, String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<SchemaKey, unisql::Schema>>> = OnceLock::new();
    let key = (json, source.to_string(), text.to_string());
    let cache = CACHE.get_or_init(Mutex::default);
    if let Some(hit) = cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
        return Ok(hit);
    }
    let schema = read(text)?;
    if let Ok(mut c) = cache.lock() {
        c.insert(key, schema.clone());
    }
    Ok(schema)
}

fn run(call: Call) -> TokenStream2 {
    let here = Span::call_site();
    let Some(sql) = call.sql else {
        return error(here, "missing the statement: give a string literal");
    };
    let Some(source) = call.source else {
        return error(sql.span, "missing `source = <dialect>`");
    };
    let Some(targets) = call.targets else {
        return error(
            sql.span,
            "missing `targets = [..]`: a call translates for exactly the targets it lists",
        );
    };
    let (schema, track) = match load_schema(&call.schema, &call.schema_ddl, &source.value) {
        Ok(loaded) => loaded,
        Err(e) => return e,
    };
    let input = Input {
        schema,
        source: source.value,
        targets: targets.value,
        allow: call
            .allow
            .as_ref()
            .map(|a| a.value.clone())
            .unwrap_or_default(),
        requires: call
            .requires
            .as_ref()
            .map(|a| a.value.clone())
            .unwrap_or_default(),
        forbids: call
            .forbids
            .as_ref()
            .map(|a| a.value.clone())
            .unwrap_or_default(),
        sql: sql.value,
        param_types: call.params.as_ref().map(|p| p.value.clone()),
    };
    let e = match expand(&input) {
        Ok(e) => e,
        Err(problems) => {
            return problems
                .iter()
                .map(|p| {
                    let span = match p.kind {
                        Kind::Source => source.span,
                        Kind::Targets => targets.span,
                        Kind::Allow => call.allow.as_ref().map_or(sql.span, |a| a.span),
                        Kind::Requires => call.requires.as_ref().map_or(sql.span, |a| a.span),
                        Kind::Forbids => call.forbids.as_ref().map_or(sql.span, |a| a.span),
                        Kind::Syntax | Kind::Placeholders | Kind::Refused | Kind::Catalog => {
                            sql.span
                        }
                    };
                    error(span, &p.message)
                })
                .collect();
        }
    };
    let embed = call
        .embed
        .map_or_else(|| quote!(::unisql_embed), |p| quote!(#p));
    let params = e.params;
    let constructs = &e.constructs;
    let rendered = e.rendered.iter().map(|r| {
        let target = variant(&r.target);
        let text = &r.sql;
        let order = &r.param_order;
        let epoch_columns = &r.epoch_columns;
        let json_columns = &r.json_columns;
        let bindings = r
            .param_bindings
            .iter()
            .map(|b| Ident::new(binding(*b), here));
        quote! {
            #embed::Rendered {
                target: #embed::Target::#target,
                sql: #text,
                param_order: &[#(#order),*],
                param_bindings: &[#(#embed::Binding::#bindings),*],
                epoch_columns: &[#(#epoch_columns),*],
                json_columns: &[#(#json_columns),*],
            }
        }
    });
    // A schema file is registered with cargo by including it, so editing the file rebuilds the caller.
    let track = track.map(|path| {
        quote!(
            const _: &str = include_str!(#path);
        )
    });
    let query = quote! {
        {
            #track
            #embed::Query {
                params: #params,
                constructs: &[#(#constructs),*],
                rendered: &[#(#rendered),*],
            }
        }
    };
    if let Some(p) = &call.params {
        if p.value.len() as u32 != params {
            return error(
                p.span,
                &format!(
                    "the statement has {params} parameter(s) but `params` declares {}",
                    p.value.len()
                ),
            );
        }
        if let Some(args) = &call.args
            && args.value.len() != p.value.len()
        {
            return error(
                args.span,
                &format!(
                    "`params` declares {} type(s) but {} argument(s) are given",
                    p.value.len(),
                    args.value.len()
                ),
            );
        }
    }
    match call.args {
        None => query,
        Some(args) if args.value.len() as u32 != params => error(
            args.span,
            &format!(
                "the statement has {params} parameter(s) but {} argument(s) are given",
                args.value.len()
            ),
        ),
        Some(args) => {
            let values = args.value.iter();
            quote!((#query, (#(#values,)*)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::cached_schema;

    #[test]
    fn a_schema_is_read_once_per_text_and_dialect() {
        let reads = std::cell::Cell::new(0);
        let read = |text: &str| {
            reads.set(reads.get() + 1);
            unisql::schema_from_ddl(text, "postgres")
                .map(|d| d.schema)
                .map_err(|e| e.to_string())
        };
        let ddl = "CREATE TABLE cache_probe_a (id INT);";
        let first = cached_schema(false, "postgres", ddl, read).unwrap();
        let second = cached_schema(false, "postgres", ddl, read).unwrap();
        assert_eq!((first == second, reads.get()), (true, 1));
        // control: other text, and the same text for another dialect, are read afresh
        cached_schema(
            false,
            "postgres",
            "CREATE TABLE cache_probe_b (id INT);",
            read,
        )
        .unwrap();
        cached_schema(false, "mysql", ddl, read).unwrap();
        assert_eq!(reads.get(), 3);
    }

    #[test]
    fn a_failed_read_is_not_kept() {
        let reads = std::cell::Cell::new(0);
        let fail = |_: &str| -> Result<unisql::Schema, String> {
            reads.set(reads.get() + 1);
            Err("no".into())
        };
        assert!(cached_schema(false, "postgres", "cache_probe_c", fail).is_err());
        assert!(cached_schema(false, "postgres", "cache_probe_c", fail).is_err());
        assert_eq!(reads.get(), 2);
    }
}

// Compiles the README example as a doc-test, so a change that breaks it fails `cargo test`.
#[cfg(doctest)]
mod readme_doctests {
    #[doc = include_str!("../README.md")]
    struct CrateReadme;
}
