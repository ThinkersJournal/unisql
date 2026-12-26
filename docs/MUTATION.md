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
