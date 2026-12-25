# README claims census

Each factual claim in `README.md` at `origin/main` ae4d82f (read 2026-12-25), the test that holds it
by name, and the claims nothing holds. "Test by name" means a `#[test]` function that fails if the
claim stops being true. Test files are under `crates/<crate>/tests/`. Differential tests need the
three engine containers (see the README) and fail rather than skip when one is missing.

## Claim -> test by name

| Claim (README) | Test |
|---|---|
| The first code example translates to `SELECT "id" FROM "users" WHERE "id" = ?1` | doc-test of the README, compiled from `crates/unisql/src/lib.rs` (`include_str!("../README.md")`); the copy in `unisql-differential` is held equal by `root_readme_copy_matches_the_root_readme` |
| `analyse` returns `constructs` and `refused`, e.g. `cast.to_uuid` | `unisql` `analyse.rs`: `a_plain_cast_needs_its_leaf_and_nothing_refused`, `a_cast_to_uuid_names_its_own_leaf_as_refused`, `forms_refused_by_some_target_are_listed` |
| `unreadable` names a construct outside the IR | `analyse.rs`: `a_statement_outside_the_ir_is_unreadable_not_an_error` |
| Every need of a translated statement is in `constructs` | `analyse.rs`: `analysis_covers_every_construct_a_report_records`, `every_need_of_a_translated_statement_is_recorded_for_that_target` |
| `analyse` returns partial forms (`cast.to_uuid`, `upsert.no_conflict_key`, `returning.update`, `trim.multi_char`, `fn:<agg>.order_by`, `distinct_on.star_projection`) | `analyse.rs`: `partial_forms_have_their_own_leaves` |
| `param_order` accounts for every placeholder in the text | `param_binding.rs`: `every_placeholder_in_the_text_is_accounted_for_in_param_order`, `the_same_holds_for_mysql_source_statements`, `the_same_holds_for_sqlite_source_statements` |
| An array parameter becomes JSON text on SQLite and MySQL (`param_bindings`) | the differential cases in `postgres_to_sqlite.rs` / `postgres_to_mysql.rs` (run through `postgres_to_sqlite_differential`, `postgres_to_mysql_differential`, `postgres_to_mariadb_differential`) |
| A text-collation assumption must be named in `Options` | `schema_ddl.rs`: `a_non_bytewise_column_collation_needs_its_own_allowance_across_dialects`, `bytewise_collation_names` |
| Where no equivalent exists the error names the construct | `age_passthrough.rs`: `age_is_refused_where_there_is_no_interval`; `humboldt_gaps.rs`: `lateral_is_refused_where_the_target_cannot_refer_leftwards`, `regclass_cast_is_refused_where_there_is_no_catalog`; `temporal_arithmetic.rs`: `arithmetic_on_a_date_or_time_is_refused`; `values_query.rs`: `refusals`; `codec.rs`: `every_position_of_a_coded_table_is_refused` |
| Sources and targets are `postgres`, `sqlite`, `mysql`, `mariadb` | `schema_ddl.rs`: `an_unknown_dialect_is_an_error` holds the negative; the four names are exercised by the differential suites below |
| Directions tested against real engines (the README's seven) | `postgres_to_sqlite_differential`, `sqlite_to_postgres_differential`, `postgres_to_mysql_differential`, `postgres_to_mariadb_differential`, `mysql_to_postgres_differential`, `mysql_to_sqlite_differential`, `mariadb_to_postgres_differential` |
| Every leaf in a matrix file has a written contract, and every contract a leaf | `leaf_contracts.rs`: `every_matrix_leaf_has_a_contract_and_every_contract_a_leaf` (with the control `the_check_can_fail`) |
| `prepare_check` returns `Prepared`, `Refused(reason)` or `Rejected { sql, error }` | `prepare_check.rs`: `a_catalogue_is_translated_and_prepared_on_each_target`, `a_statement_the_target_engine_rejects_is_reported_with_its_text`, `a_refused_statement_is_reported_not_prepared` |
| The differential tests "fail (never skip)" when an engine is unreachable | no test by name; not read in the suites either (listed under the untested claims below) |
| Each published crate carries the root licence texts | `leaf_contracts.rs`: `every_published_crate_carries_the_root_licence_texts` |

## Claims no test holds, by name

Stale or wrong at ae4d82f; items 1-3 are corrected in the same PR as this file (README read again after the edit), the rest remain:

1. **"0.26.0 as the latest"**: a dated crates.io reading that main (0.36.4) has outrun. ("All nine
   crates" holds: 12 workspace crates, 3 with `publish = false`: `unisql-sqlx`, `unisql-diesel`,
   `unisql-differential`.)
2. **"Seven directions are tested against real engines"**: `sqlite_to_mysql.rs` adds
   `sqlite_to_mysql_differential` and `sqlite_to_mariadb_differential`, and `docs/` holds
   `DIFFERENTIAL-sqlite-mysql.txt` and `DIFFERENTIAL-sqlite-mariadb.txt`: nine.
3. **"SQLite 3.53.2 (bundled)"**: the committed run files read `sqlite 3.54.1` (315 occurrences in
   `docs/*.txt` and the matrix files; none read 3.53.2).

True as far as read, but with no test by name:

4. "There is no best-effort mode": no test asserts the absence of a lenient path; it is a design
   claim (`docs/DESIGN.md`).
5. "`enabled=yes` ... `tier=native|emulated` in `metadata`", and the strict-leaf-is-`no/wrong`
   rule for a divergence with an allowance: the matrix files are generated by the differential
   suites, but nothing reads the rule back against the files.
6. "`config` ... ends `schema=none`: every row is computed from syntax alone": no test checks the
   suffix on every row.
7. "No row means untested, which is off": the behaviour of a consumer reading the matrix; no
   consumer is in this repo.
8. The `docker run` commands and image pins (MySQL 8.4.11, MariaDB 11.4.13 digests): a CI
   workflow runs the suites, but no test compares the README's digests with the workflow's.
9. "Fail (never skip)" when an engine is unreachable: no test makes an engine unreachable.
10. The crate-layout table's one-line roles: descriptive; not tested.
