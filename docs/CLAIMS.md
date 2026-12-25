# Claims register

Every document that makes factual claims, what holds each claim, and what does not. **Read, not run**:
the mapping below was made by reading the documents and the tests at `bf79a4c`; no claim here was
checked by running anything beyond the runs the commit messages record. "Test by name" is a `#[test]`
that fails if the claim stops being true, or a `trybuild` case under `crates/unisql-macros/tests/ui/`.
`UNTESTED` is a statement nothing in the repository checks. The README is itemised in
`docs/README-CLAIMS-CENSUS.md` and is not repeated here.

## docs/MACROS.md

| Claim (section) | Held by |
|---|---|
| 1.1 syntax is checked at build time | `unisql-macros/tests/ui`: `fail_syntax`; `unisql-macro-core` `expand.rs`: `syntax_error`, `a_syntax_error_shows_its_line_and_a_caret` |
| 1.2 placeholders are contiguous, counted at compile time, argument count checked | `ui`: `fail_placeholder_gap`, `fail_args_count`, `fail_args_too_many`, `fail_params_count`, `fail_params_args`; `expand.rs`: `skipped_placeholder`; `unisql-macros` `expand.rs`: `arguments_come_back_as_a_tuple_after_the_count_is_checked` |
| 1.3 the embedded text is what `translate` gives, for every target | `unisql-macros` `expand.rs`: `embedded_text_equals_translate_for_every_target`; `unisql-macro-core` `expand.rs`: `a_clean_call_embeds_the_same_text_translate_gives` |
| 1.4 a refusal is a build error naming target and leaf; a conditional builds only with its allowance named | `ui`: `fail_refused`, `fail_needs_allowance`; `expand.rs`: `a_refusal_names_the_target_and_each_refusing_target_is_reported`, `a_conditional_needs_its_allowance_named` |
| 1.5 `requires` and `forbids` assert the construct ids | `ui`: `fail_requires`, `fail_forbids`; `expand.rs`: `requires_and_forbids_check_the_construct_ids` |
| 3 `Query` is `const`-constructible; an unnamed target is `None` | `unisql-macros` `expand.rs`: `the_value_is_a_const`, `an_unnamed_target_is_absent` |
| 3 `ParamBinding` in `unisql-embed` equals `unisql_core::ParamBinding` ("checked equal by a test in the macro crate") | no test by that description found by name; UNTESTED (the macro-crate tests listed compare embedded text, not the two enums) |
| 3 the `crate = path` argument redirects the expansion path | `unisql-macros` `expand.rs`: `the_crate_argument_redirects_the_expansion_path` |
| 4 omitting `targets`, an unknown or duplicate target is an error | `ui`: `fail_no_targets`, `fail_unknown_target`; `expand.rs`: `no_targets_unknown_and_duplicate_targets` |
| 4 timings (dialect crates 2.8 s, 1.7 s, 2.6 s of 96 s) | UNTESTED; dated measurements (2026-10-20, 0.24.18) |
| 5 an unknown allowance error lists the known ones | `ui`: `fail_unknown_allowance`; `expand.rs`: `unknown_allowance_lists_the_known_ones` |
| 5 stable proc macros cannot warn | UNTESTED; a property of rustc, not of this repository |
| 6 `schema = path` / `schema_ddl` feed the checks and the translator; the file is `include_str!`-tracked | `unisql-macros` `expand.rs`: `a_schema_file_feeds_the_checks_and_the_translator`, `an_inline_schema_works_the_same`, `a_json_schema_is_read_as_a_snapshot`; `ui`: `fail_schema_both`, `fail_schema_file_missing`; the rebuild-on-change effect itself: UNTESTED |
| 6 schema checks (row width, missing column, NULL into NOT NULL) | `ui`: `fail_schema_row_width`, `fail_schema_missing_column`, `fail_schema_null_not_null`; `unisql-macro-core` `schema.rs`: `a_row_of_the_wrong_width`, `every_wrong_row_is_reported_not_the_first`, `a_column_the_table_lacks_and_a_column_listed_twice`, `a_literal_null_for_a_not_null_column`, `what_the_schema_does_not_state_is_not_reported` |
| 6 cost: about 1.4 ms per four-target call; schema reading linear in size | `unisql-macro-core` `cost.rs`: `a_call_for_four_targets_costs_milliseconds`, `reading_a_schema_is_linear_in_its_size` (bounds, not the quoted figures; the figures are UNTESTED dated measurements) |
| 6 the parsed schema is cached for the life of the compiler process | UNTESTED by name |
| 6 MSRV follows the workspace (`rust-version` 1.94); `unisql-embed` is `#![no_std]` | MSRV: CI job "MSRV (rust-version in Cargo.toml)"; `Cargo.toml` line 29 reads 1.94 and `unisql-embed/src/lib.rs` line 6 reads `#![no_std]` (read, not a test) |
| 7 a caller's `Checker` runs after syntax and before translation, and is told the declared parameter types | `schema.rs`: `a_checker_of_the_callers_runs_after_syntax_and_before_translation`, `a_checker_is_told_the_declared_parameter_types` |
| 7 snapshot format: round trip, newer format refused, unknown fields ignored | `unisql-macro-core` `snapshot.rs`: `a_snapshot_round_trips_and_is_stable`, `a_newer_format_is_refused_before_its_shape_is_read`, `missing_optional_fields_read_as_unknown_and_extra_fields_are_ignored` |
| 2 `unisql` (the facade) does not depend on the macro crates | `crates/unisql/Cargo.toml` names no `unisql-macro*` crate (read; a cycle would fail to build, so the claim is held by the build, not by a named test) |
| 2 names free on crates.io on 2026-10-18 | UNTESTED; a dated reading (the crates are published now) |

## docs/SQLITE-STATEMENTS.md, POSTGRESQL-STATEMENTS.md, MYSQL-STATEMENTS.md

Generated. Held by `unisql-differential` `sqlite_statements.rs`: `sqlite_statement_document_is_current`,
`postgresql_statement_document_is_current`, `mysql_statement_document_is_current` (a stale document
fails; `UNISQL_BLESS=1` rewrites). The tables are held to the `.tsv` inputs; the claims that the
statement lists equal the vendor's lists ("185 entries", read 2026-12-05), and that the examples parse
on PostgreSQL 16.16, are UNTESTED dated readings.
The MySQL corpus verdicts are held by `mysql_corpus.rs`: `mysql_source_corpus`.

## docs/DESIGN.md, ROADMAP.md, CHANGELOG.md

Design decisions, plans and a history. Not claims about behaviour that a test could check as a whole:
UNTESTED as documents. Where DESIGN.md or ROADMAP.md names a behaviour, the test for it is the leaf
contract (`docs/LEAF-CONTRACTS.tsv`), held by `leaf_contracts.rs`:
`every_matrix_leaf_has_a_contract_and_every_contract_a_leaf`.

## docs/MEASUREMENT.md, PUBLISHING.md, LICENCES.md

Dated records of what was read and done (corpus counts at named SHAs; crates.io readings of 2026-10-14;
licence files of the projects learned from; the logo's provenance). UNTESTED, by design: each is a past
observation and says so. MEASUREMENT.md states what it does not establish (its last section).

## Crate READMEs (`crates/*/README.md`)

Short descriptions. `unisql-sqlx` and `unisql-diesel` READMEs describe adapters with tests of their own
(`crates/unisql-sqlx/tests/sqlite.rs`, `crates/unisql-differential/tests/sqlx_postgres.rs`,
`crates/unisql-diesel/tests/{postgres,sqlite}.rs`); the other READMEs are one-paragraph roles. Read, not
mapped sentence by sentence: UNTESTED.

## Gaps this register shows

1. The `ParamBinding` equality claim in MACROS.md section 3 has no test by name.
2. Nothing tests that `cargo` rebuilds when a schema file changes, or that the parsed schema is cached.
3. Every dated measurement and registry reading (timings, crates.io, vendor lists) is a past fact with
   no check.
