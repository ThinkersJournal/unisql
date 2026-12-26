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
and `settings` conditions have none reachable: `SETTINGS` after a function is a syntax error to the parser, and no
statement we read reaches `json_path`. They stay unscored; the earlier "no mutant on the `FROM ONLY` refusal" note
still holds.

## Source files with no run

No run exists for any other source file. The adapter, the three dialect crates and `unisql-core` have no tests
of their own (their tests are in `unisql` and `unisql-differential`), and cargo-mutants 27.1.0 here ran only the
mutated package's tests, so it cannot score them (see the first entry). `unisql-macros`, `unisql-embed`,
`unisql` and `unisql-differential` were not run either: later commits.
