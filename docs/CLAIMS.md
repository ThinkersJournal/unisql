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
| 3 `Binding` in `unisql-embed` mirrors `unisql::ParamBinding` ("checked equal by a test in the macro crate") | `unisql-macros/tests/expand.rs`: `the_embed_binding_names_equal_the_core_binding_names`, `the_macro_embeds_the_bindings_translate_reports_for_an_array_parameter` (added on `tests/macro-claims`, not yet run) |
| 3 the `crate = path` argument redirects the expansion path | `unisql-macros` `expand.rs`: `the_crate_argument_redirects_the_expansion_path` |
| 4 omitting `targets`, an unknown or duplicate target is an error | `ui`: `fail_no_targets`, `fail_unknown_target`; `expand.rs`: `no_targets_unknown_and_duplicate_targets` |
| 4 timings (dialect crates 2.8 s, 1.7 s, 2.6 s of 96 s) | UNTESTED; dated measurements (2026-10-20, 0.24.18) |
| 5 an unknown allowance error lists the known ones | `ui`: `fail_unknown_allowance`; `expand.rs`: `unknown_allowance_lists_the_known_ones` |
| 5 stable proc macros cannot warn | UNTESTED; a property of rustc, not of this repository |
| 6 `schema = path` / `schema_ddl` feed the checks and the translator; the file is `include_str!`-tracked | `unisql-macros` `expand.rs`: `a_schema_file_feeds_the_checks_and_the_translator`, `an_inline_schema_works_the_same`, `a_json_schema_is_read_as_a_snapshot`; `ui`: `fail_schema_both`, `fail_schema_file_missing`; the rebuild-on-change effect: `a_schema_file_named_in_a_call_is_a_dependency_of_the_caller` (reads the dep-info rustc writes; added on `tests/macro-claims`, not yet run) |
| 6 schema checks (row width, missing column, NULL into NOT NULL) | `ui`: `fail_schema_row_width`, `fail_schema_missing_column`, `fail_schema_null_not_null`; `unisql-macro-core` `schema.rs`: `a_row_of_the_wrong_width`, `every_wrong_row_is_reported_not_the_first`, `a_column_the_table_lacks_and_a_column_listed_twice`, `a_literal_null_for_a_not_null_column`, `what_the_schema_does_not_state_is_not_reported` |
| 6 cost: about 1.4 ms per four-target call; schema reading linear in size | `unisql-macro-core` `cost.rs`: `a_call_for_four_targets_costs_milliseconds`, `reading_a_schema_is_linear_in_its_size` (bounds, not the quoted figures; the figures are UNTESTED dated measurements) |
| 6 the parsed schema is cached for the life of the compiler process, keyed by (kind, dialect, text); only successful reads are kept | `unisql-macros/src/lib.rs` unit tests: `a_schema_is_read_once_per_text_and_dialect`, `a_failed_read_is_not_kept` |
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

## docs/DESIGN.md (sentence level), ROADMAP.md, CHANGELOG.md

ROADMAP.md and CHANGELOG.md are plans and a history: UNTESTED as documents. Where they name a behaviour, the test
for it is the leaf contract (`docs/LEAF-CONTRACTS.tsv`), held by `leaf_contracts.rs`:
`every_matrix_leaf_has_a_contract_and_every_contract_a_leaf`.

DESIGN.md (463 lines) was read through for sentences that a command could confirm or refute (rationale, history,
plans and dated readings of other projects excluded). A reader list was made by a subagent and each row below was
then checked by me against `origin/main` at `5481637` with `grep`, `ls` and file reads. **These are reads at that
commit, not test runs; "no test" means no test in the repository fails if the sentence stops being true.**

| DESIGN.md claim (lines) | At 5481637 | Held by |
|---|---|---|
| 73, 238: `sqlparser` 0.63.0 | **Contradicted at 5481637; DESIGN.md corrected in the same change**: `crates/unisql-sqlparser-adapter/Cargo.toml` line 16 reads `sqlparser = "0.64"` | nothing; the section is a dated reading, the number is stale |
| 97-99: engines in CI are "service containers" | **Contradicted in wording at 5481637; DESIGN.md corrected in the same change**: `.github/workflows/ci.yml` starts them with `docker run` (lines 116-125), pinned by digest | CI job "Differential suites against real PostgreSQL, SQLite, MySQL, MariaDB" |
| 112: `unisql-core` has "no dialect-specific text in it" | **Contradicted at 5481637; DESIGN.md corrected in the same change**: `grep -li` finds `postgres`, `sqlite`, `mysql` and `mariadb` in 6 files of `crates/unisql-core/src` (for example `target.rs` line 115 matches the source names) | no test |
| 127-129: `unisql` re-exports dialects "behind cargo features (`postgres`, `sqlite`, `mysql`, ...)" | **Contradicted at 5481637; DESIGN.md corrected in the same change**: `crates/unisql/Cargo.toml` `[features]` holds only `serde` | no test |
| 130-131: dialects inherit (MariaDB over MySQL, Redshift over Postgres) | **Partly**: MariaDB is a flavour inside `unisql-dialect-mysql`, with no crate of its own; no Redshift dialect exists | `unisql-differential` MariaDB runs; no inheritance test |
| 195, 455: runs on SQLite 3.53.2 | **Dated; DESIGN.md now names both versions**: the committed differential runs read 3.54.1 (see `docs/README-CLAIMS-CENSUS.md`) | `readme_digests.rs` for the README; nothing for DESIGN.md |
| 159-166: `ParamBinding::{Scalar, NativeArray, JsonArrayText}` | Present at `crates/unisql-core/src/report.rs` line 444 | `unisql-macros/tests/expand.rs`: `the_embed_binding_names_equal_the_core_binding_names` |
| 153-156: `translate_str` exists | Present at `crates/unisql/src/lib.rs` line 169 | the `unisql` tests that call it; not counted here |
| 302-306: no library code queries a target database's catalog; the test fails if it does | The file exists | `unisql-differential/tests/no_target_metadata.rs` |
| 99-102: a refusal test per untranslatable construct | not counted here | `leaf_contracts.rs` for matrix leaves; `refused_syntax.rs` for syntax; no count of refused ids without a test |
| 103-106, 332-340: the capability matrix is a checked-in artifact, untested never native | Matrix files `crates/*/matrix-*.tsv` | `matrix_rows.rs`; CI `git diff --exit-code -- 'crates/*/matrix-*.tsv'` |
| 354: all crates carry one version number | `[workspace.package] version` | no test; a mismatch would show only as a failed `cargo` resolve |
| 430-435, 445: MySQL and MariaDB added; `MIT OR Apache-2.0` | Crate `unisql-dialect-mysql` exists; `LICENSE-MIT` and `LICENSE-APACHE` exist | CI "cargo deny" and "Every source file declares the licence" |

Not checked here, with the blocker: lines 11-13 and 313-354 (PersistAnt ids and its open-time gate) need the
other repository; 401-403 and 226-227 are readings of other projects; the remaining design decisions are not
checkable.

## docs/MEASUREMENT.md, PUBLISHING.md, LICENCES.md

Dated records of what was read and done (corpus counts at named SHAs; crates.io readings of 2026-10-14;
licence files of the projects learned from; the logo's provenance). UNTESTED, by design: each is a past
observation and says so. MEASUREMENT.md states what it does not establish (its last section).

## Crate READMEs (`crates/*/README.md`)

Each README was read sentence by sentence and each checkable sentence was checked against `origin/main` at
`5481637` by `grep`, `ls` and reading the file. **These are reads, not test runs.** None was contradicted.

| README sentence | At 5481637 | Held by |
|---|---|---|
| `unisql`: the `translate` example gives `SELECT "id" FROM "users" WHERE "id" = ?1` | The README is the crate's rustdoc (`crates/unisql/src/lib.rs` line 21, `include_str!("../README.md")`) | The `unisql` doctest of that README block |
| `unisql`: `translate`, `analyse`, `analyse_with`, `schema_from_ddl`, `Options::with_schema` exist | `lib.rs` lines 110, 197, 204; `unisql-core/src/report.rs` line 356 | Compiles; no test of the sentence |
| `unisql`: "PostgreSQL, SQLite, MySQL and MariaDB, any pair" | `dialects()` names the four; the differential suites cover the pairs in `docs/DIFFERENTIAL-*.txt` (nine directions; the README states that) | the matrix files and run logs; `any pair` is not one test |
| `unisql`: "there is no best-effort mode" | Refusals are errors (`Result`) | `leaf_contracts.rs`, `refused_syntax.rs`, `create_table_refuses_what_it_does_not_keep` |
| `unisql-embed`: "No dependencies, `no_std`" | `#![no_std]` at `src/lib.rs` line 6; no `[dependencies]` entries | The macro crate's tests build against it |
| `unisql-macros`: the `sql!` example | The README is compiled as a doctest (`readme_doctests::CrateReadme`, `crates/unisql-macros/src/lib.rs`) | That doctest. Shown red by name: the README's `allow = [upsert_any_unique_key]` changed to `[no_such_allowance]` fails it ("unknown allowance"), with a clean run before and after |
| `unisql-macros`: an untranslatable statement, a syntax error or a skipped `$n` is a compile error | See the MACROS.md rows above | `ui/fail_refused`, `fail_syntax`, `fail_placeholder_gap` |
| `unisql-sqlx`: SQLite (`translate`) and PostgreSQL (`postgres::translate`), not published | `pub mod postgres;` in `src/lib.rs`; `publish = false` | `unisql-sqlx/tests/sqlite.rs`, `unisql-differential/tests/sqlx_postgres.rs` |
| `unisql-sqlx`, `unisql-diesel`: `Statement::epoch_columns`, `json_columns`, `Value::Json` | `unisql-sqlx/src/lib.rs` lines 27, 74, 79; the Diesel crate has the same names | The adapter tests above and `crates/unisql-diesel/tests/{postgres,sqlite}.rs` |
| `unisql-diesel`: "SQLite only so far, plus a `postgres` module"; "MySQL is not started"; not published | `diesel` features `sqlite`, `postgres_backend`, `std` only; `publish = false` | `unisql-diesel/tests/*.rs` |
| `unisql-core`, `unisql-dialect-*`, `unisql-sqlparser-adapter`, `unisql-macro-core`: one-line roles; "depend on the `unisql` crate, not on this one" | A statement of intent | UNTESTED; nothing fails if a consumer depends on them |

## Dated measurements and readings, and how to re-read each

| Claim | Date and ref | Re-read with |
|---|---|---|
| MACROS 4: dialect crates 2.8 s, 1.7 s, 2.6 s; whole macro crate 96 s | 2026-10-20, 0.24.18, clean dev build | `cargo build -p unisql-macros --timings` after `cargo clean -p unisql-macros -p unisql-dialect-sqlite -p unisql-dialect-postgres -p unisql-dialect-mysql` (the report lists per-crate seconds) |
| MACROS 6: 1.4 ms per four-target call; 9 ms for 20 tables, 90 ms for 200 | 2026-10-20, 0.24.17, 32-core Windows 11, unoptimised | `cargo test -p unisql-macro-core --test cost -- --nocapture` (the tests assert bounds; the figures need a local timing print) |
| MACROS 2, PUBLISHING 1: crate names free or taken on crates.io | 2026-10-18; 2026-10-14 | `curl -s -A "<client>" https://crates.io/api/v1/crates/<name>` (HTTP status and `max_version`) |
| README status line: published versions | 2026-12-25, read 0.36.2 | the same crates.io call for `unisql`, `unisql-core`, `unisql-embed`, `unisql-macros`, `unisql-macro-core` |
| *-STATEMENTS: statement lists equal the vendors' (185 for PostgreSQL) | 2026-12-05 | fetch `https://www.postgresql.org/docs/current/sql-commands.html` and count the entries; the SQLite and MySQL lists likewise from their statement indexes |
| *-STATEMENTS: examples parse on PostgreSQL 16.16 | 2026-12-05 | `docker run postgres:16`, then each example through `psql` with `PREPARE` or a parse-only wrapper |
| MEASUREMENT: corpus counts, parse coverage by `sqlparser` 0.63.0 | the SHAs in its "Refs" section | `git show <sha>:<path>` for each ref, then the method in its "Method" section |
| README: engine versions and image digests (MySQL 8.4.11, MariaDB 11.4.13, PostgreSQL 16.15, SQLite 3.54.1) | the differential run files in `docs/DIFFERENTIAL-*.txt` | `docker image inspect <image>@<digest>`; `SELECT version()`; `SELECT sqlite_version()` (the digests are held to CI by `readme_digests.rs`, the versions are not) |

## Measurements taken (re-read with the commands above)

Each line says what was read, at which ref, on which date and machine. They are readings, not claims.

| Reading | Value | Ref, date, machine |
|---|---|---|
| Clean dev build of `unisql-macros`, per-crate seconds (`cargo build -p unisql-macros --timings`, fresh target dir) | `unisql-dialect-sqlite` 0.98, `-postgres` 0.95, `-mysql` 1.35; `unisql-macros` 2.26; whole build 86 s (55 units) | `e5b8310` (0.37.1), 2026-12-26 00:34Z, 32-core Windows 11, rustc 1.100.1. MACROS 4 quoted 2.8, 1.7, 2.6 and 96 s at 0.24.18 |
| `cargo test -p unisql-macro-core --test cost -- --nocapture` | 1.55 ms per four-target call; `schema_from_ddl` 9.5 ms for 20 tables, 82 ms for 200 (both tests pass) | `e5b8310`, 2026-12-26 00:39Z, same machine, unoptimised. MACROS 6 quoted 1.4 ms, 9 ms and 90 ms at 0.24.17 |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --exclude unisql-differential` | exit 0 | `e5b8310`, 2026-12-26 00:39Z, same machine |
| Differential job "Differential suites against real PostgreSQL, SQLite, MySQL, MariaDB" | success; no suite reports a failure; the five engine-free tests named in `tests/refusals-and-claims` read `ok` in its log | CI run 51871221142 on `e5b8310`, finished 2026-12-26 00:38Z. The full suite was **not** run locally (the local PostgreSQL on 55432 is down), so CI is the read |
| Published `max_version` of `unisql`, `unisql-core`, `unisql-embed`, `unisql-macros`, `unisql-macro-core`, `unisql-dialect-sqlite`, `-postgres`, `-mysql` | all 0.36.2 (0.37.x not yet published); control `tokio` 1.55.0; a nonexistent name returns HTTP 404 | crates.io API, 2026-12-26 00:35Z. The names are taken (by us), so "free on 2026-10-18" is a past fact |
| PostgreSQL statement list | 185 entries, equal to the "185" in `POSTGRESQL-STATEMENTS.md` (the page is the PostgreSQL 19 documentation) | `https://www.postgresql.org/docs/current/sql-commands.html`, 2026-12-26 00:35Z, counted by the `refentrytitle` links |
| Examples parse on PostgreSQL 16.16: the 246 examples of `crates/unisql-differential/tests/postgres_statements.tsv`, each run as `BEGIN; <example>; ROLLBACK;`, SQLSTATE 42601 counted as a syntax error | 3 syntax errors (`INSERT .. ON CONFLICT .. DO SELECT`, `REPACK t`, `WAIT FOR LSN`: the three `POSTGRESQL-STATEMENTS.md` names as newer than 16); 188 parsed and then failed on a missing object; 55 ran without error. Control: `SELEKT 1` returns a syntax error | 2026-12-26 02:54Z to 02:58Z, container from local image `postgres:16` (`sha256:dd2bf3ce2dc83a81674cf7f217fcfd8a5009a4b325dda5b843bfee82a06cff6f`, created 2026-11-12), `PostgreSQL 16.16 (Debian 16.16-1.pgdg13+1)`; examples from `e5b8310`; the container was removed by id |
| Edit and rebuild of a crate that names `schema = "schema.sql"` (scratch crate, path dependencies on this worktree, warm target dir) | no edit: 0.7 s, nothing recompiled; column `z` dropped from the schema file: the crate recompiled and failed with ``table `kv` has no column `z` `` (0.8 s); column restored: recompiled and built (1.3 s); first build with a cold crate 69 s | worktree at `81fcf12` (sources as `e5b8310`), 2026-12-26 03:03Z, same machine, `cargo build` (dev) |

Still not read, each with its blocker:

- SQLite "29" and MySQL "117" statements: curated lists ("statements and their main clauses"); the documents state no rule a script could re-apply, so there is nothing to count against.
- MEASUREMENT.md corpus counts: each is tied to a named SHA and method in its own "Refs" section; not repeated here.
- The README engine versions and digests: held to CI by `readme_digests.rs` and the version stamps CI diffs (CI green above); no separate local run.

## Gaps this register shows

1. Every dated measurement and registry reading above is a past fact with no check.
2. MACROS 3 and MACROS 6 (schema file) tests merged at `e5b8310` and ran green in CI; their known-bads
   (K1 to K3) were shown red before the merge.
