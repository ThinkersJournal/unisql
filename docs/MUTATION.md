# Mutation runs

What `cargo mutants` was asked to do to this repository, and what it did. A run that did not happen is
listed as not run.

## The refusal code of `FROM ONLY` (`table_factor`, `crates/unisql-sqlparser-adapter/src/lib.rs`)

**Not run.** Read 2026-12-26, source as at `e5b8310`, cargo-mutants 27.1.0, Windows 11.

- Command (fourth try; the first three used `--test-workspace`, `--test-package` with `--package`, and
  `test_package` in `.cargo/mutants.toml`):
  `cargo mutants -p unisql-sqlparser-adapter --test-package unisql --file crates/unisql-sqlparser-adapter/src/lib.rs --re table_factor --exclude-re 'in insert' --cargo-test-arg=--test --cargo-test-arg=refused_syntax -j1`
- Listed: 28 mutants (`--list`, the control: more than zero).
- Tested: 0. The baseline failed: cargo-mutants ran
  `cargo test --verbose --package=unisql-sqlparser-adapter@0.37.1 --test refused_syntax`, and that package has
  no `refused_syntax` target (the test is in package `unisql`, `crates/unisql/tests/refused_syntax.rs`). The
  option that selects another package's tests had no effect in this version.
- What holds the refusal instead: hand-made breaks, each shown red by name with a clean control before and
  after (not mutation counts): a relabelled `table_option` for `FROM ONLY`, for `INDEXED BY`, and the
  `BY NAME`, `STRICT, WITHOUT ROWID`, `USING .. AS`, `OVERRIDING`, `ON CONFLICT .. WHERE`, `ON CLUSTER`
  refusals; each makes `unexpressible_syntax_is_refused` fail and names the case.
- Note on reach: cargo-mutants makes no mutant on the condition `inheritance.is_some()` itself (it has no
  operator to replace); the 28 mutants are the function body, operators and `!` inside `table_factor`, and
  most lie in the table-valued-function branch, which `refused_syntax` does not exercise.

## `crates/unisql-macro-core/src/lib.rs` (the macro checks and expansion)

**Run.** Started 2026-12-26 04:26Z, source as at `e5b8310` (worktree at `7107bc6`, docs only since), cargo-mutants
27.1.0, Windows 11, own target directory, `-j1`.

- Command: `cargo mutants -p unisql-macro-core --file crates/unisql-macro-core/src/lib.rs -j1`
- Listed: 38 mutants (`--list`, the control: more than zero). Baseline passed (42 s build, 1 s test).
- Result: 38 tested in 4 minutes: **32 caught, 0 missed, 0 timed out, 6 unviable**. The unviable ones do not
  compile (`Default::default()` for `Problem`, `Vec<Problem>`, `Expansion`): `problem` (line 84),
  `syntax_problem` (101), `catalog` (166), `SchemaChecker::check` (193), `expand` (274), `expand_with` (281).
- The tests that ran are the package's own (`unisql-macro-core`: `tests/expand.rs`, `schema.rs`, `snapshot.rs`,
  `cost.rs`).

## `crates/unisql/tests/table_factor.rs` (the table-valued-function branch of `table_factor`)

**What it is.** Four tests that run without an engine: a function with plain arguments is read and printed
(PostgreSQL); the same call is expanded for MySQL and SQLite; options on a table or a function are refused by
name (`WITH ORDINALITY`, a named argument, a qualified function name, `TABLESAMPLE` on a table and on a function,
`PARTITION`, `INDEXED BY`); a MySQL index hint is refused for PostgreSQL without its allowance. Before this file
the branch was reached by no engine-free test (the differential `generate_series` cases need engines and run only
in CI). Run by hand instead of by cargo-mutants, which cannot run this package's tests against the adapter (first entry).

**Method.** Each break edits one line of `crates/unisql-sqlparser-adapter/src/lib.rs` in a throwaway worktree
(detached at `7107bc6`, test file copied in), runs `cargo test -p unisql --test table_factor`, and restores the line.
A clean run of all four tests came before and after each of the three tickets, all passing (4 of 4).

| Break | Result (red = a test failed, named) |
| --- | --- |
| B1 `nm.0.len() == 1` to `!= 1` | red: the plain-arguments, expansion and options tests |
| B2 drop `&& !with_ordinality` (function) | red: the options test |
| B3 drop `&& sample.is_none()` (function) | red: the options test (green before the `generate_series ... TABLESAMPLE` case was added) |
| B4 drop `\|\| sample.is_some()` (table) | red: the options test |
| B5 drop `\|\| with_ordinality` (table) | red: the options test |
| B6 drop `\|\| !partitions.is_empty()` (table) | red: the options test |
| B7 plain-argument arm never taken (first of two identical arms, the function branch) | red: the plain-arguments and expansion tests |
| B8 `rules().name != "mysql"` to `==` (index directives) | red: the index-hint test |
| B9 `drop_hint("index_hint")` removed | red: the index-hint test |

B1, B2, B4, B5, B6 and B9 ran in the first ticket (2026-12-26 04:49Z), B3 and B8 in the second (05:3xZ), B7 in the
third (05:47Z), the last with a tightened anchor after two earlier ones matched twice or not at all (not applied,
not counted).

**Not covered.** Of the 28 listed mutants (first entry), those on the conditions above have a case. The `json_path`
and `settings` conditions have none reachable: `SETTINGS` after a function is a syntax error to the parser, and none
of my cases reach `json_path`. They stay unscored; the earlier "no mutant on the `FROM ONLY` refusal" note
still holds.

## Source files with no run

No run exists for any other source file. The adapter, the three dialect crates and `unisql-core` have no tests
of their own (their tests are in `unisql` and `unisql-differential`), and cargo-mutants 27.1.0 here ran only the
mutated package's tests, so it cannot score them (see the first entry). `unisql-macros`, `unisql-embed`,
`unisql` and `unisql-differential` were not run either: later commits.

## The `jsonb` change in `CREATE TABLE` (report.rs, the MySQL and SQLite `create.rs`)

**Run.** 2026-12-27, cargo-mutants 27.1.0, Windows 11, `-j1`, own target directory, source as at `ae9f5c5`
(before the batch's last test). Mutants only on the lines `git diff 5481637 ae9f5c5` changed in
`crates/unisql-core/src`, `crates/unisql-dialect-mysql/src` and `crates/unisql-dialect-sqlite/src`
(`--in-diff`), against real PostgreSQL 16, MySQL 8.4 and MariaDB 11.4 containers.

- Command, per file:
  `cargo mutants --in-diff <that diff> --file <file> --cargo-test-arg=--workspace --cargo-test-arg=--test --cargo-test-arg=create_table --cargo-test-arg=--test --cargo-test-arg=jsonb_columns -j1 --timeout 900 --build-timeout 900`
- First attempt (10:13Z, no `--workspace`): **tested 0**. Every baseline failed with `no test target named
  create_table in <the mutated package>`: cargo-mutants runs `cargo test --package=<mutated package>`, and those
  packages do not hold the tests; `--test-workspace=true` did not change that. `--workspace` as a test argument
  did.
- Listed (`--list`, the control: more than zero): 2, 14 and 10 mutants (26).

| File | Listed | Caught | Missed | Timed out | Unviable |
| --- | --- | --- | --- | --- | --- |
| `crates/unisql-core/src/report.rs` | 2 | 2 | 0 | 0 | 0 |
| `crates/unisql-dialect-mysql/src/create.rs` | 14 | 6 | **1** | 0 | 7 |
| `crates/unisql-dialect-sqlite/src/create.rs` | 10 | 3 | 0 | 0 | 7 |

The unviable mutants do not compile (a replaced function body that cannot be built). The tests that ran are the
workspace's `create_table` and `jsonb_columns` test targets.

- **Survivor:** `crates/unisql-dialect-mysql/src/create.rs:42:11`, `replace || with && in create_table`: the `||`
  that joins the `matches!(c.ty, Text | Varchar(None) | Json | Jsonb)` test to the unbounded-`bytea` test in `long`. With
  `&&` no `text` or `bytea` key or default was refused for MySQL and MariaDB, and none of those two test targets
  said so. Not an equivalent mutant.
- **Kill test:** `mysql_refuses_a_long_column_as_a_key_or_with_a_default` (`crates/unisql-differential/tests/create_table.rs`):
  with every allowance granted, `text PRIMARY KEY`, `text UNIQUE`, `text DEFAULT 'x'` and `bytea PRIMARY KEY` are
  refused for MySQL and MariaDB, naming `create_table.long_column_key_or_default`. Shown: it passed on the clean
  source, and failed (at `create_table.rs:663`) with that one line changed to `&&`. The run after restoring the line
  also failed, because the restore (`mv`) kept the file's old modification time and cargo did not rebuild; with a
  `touch` after the restore it passed. A second run's "before" and "break" rows also failed, on the leftover mutant
  build in the same target directory: they are not independent evidence and are not counted.
- **After:** the same command on the MySQL file at `b191621` (the batch with the kill test), 13:33Z: 14 listed,
  baseline ok, **14 tested: 7 caught, 0 missed, 7 unviable**.

**Not covered.** Mutants on lines outside that diff; the MariaDB path of the same file beyond what those two test
targets run; any condition cargo-mutants makes no operator for (it makes none on a bare `is_some()` test, for
example). This is a count of what these mutants and these tests did, not a statement that the change has no
untested behaviour.
