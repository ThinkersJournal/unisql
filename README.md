<p align="center">
  <img src="https://raw.githubusercontent.com/ThinkersJournal/unisql/main/assets/Unicycle.svg" alt="UniSQL: a unicycle" width="140">
</p>

# UniSQL

Write SQL in one dialect; get it back in another. Pronounced "unicycle".

**Status: pre-release, published to crates.io** (the nine crates in the table below other than `unisql-differential`; a read of the crates.io API on 2026-12-27 gave
0.36.2 for each of them, and `CHANGELOG.md` lists what came after it). Pre-1.0: the second number is the breaking one, and [`CHANGELOG.md`](https://github.com/ThinkersJournal/unisql/blob/main/CHANGELOG.md) states what each
version flips for a consumer. `cargo add unisql`. Rust 1.94 or later. Source: <https://github.com/ThinkersJournal/unisql>. The release work is
recorded in [`docs/PUBLISHING.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/PUBLISHING.md).

At run time (the snippets in this file belong inside a function or a test):

```rust
use unisql::{translate, Options};

let t = translate("SELECT id FROM users WHERE id = $1", "postgres", "sqlite", &Options::default()).unwrap();
assert_eq!(t.sql, r#"SELECT "id" FROM "users" WHERE "id" = ?1"#);
// t.report says, per construct, whether the target gave it exactly, by emulation, or conditionally.
// t.param_order / t.param_bindings say how the caller must bind each parameter on the target
// (for example an array parameter becomes JSON text on SQLite and MySQL).
```

To learn what a statement needs *without choosing a target* (for a gate that derives a program's needs
from its statement catalogue):

```rust
let a = unisql::analyse("SELECT CAST(name AS UUID) FROM users", "postgres").unwrap();
assert!(a.constructs.contains("cast.to_uuid"));     // the leaf ids the matrix files use
assert!(a.refused.contains("cast.to_uuid"));        // this form is refused by some target
```

`constructs` come from the IR (the intermediate representation a statement is read into; [`docs/DESIGN.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/DESIGN.md)) alone; `refused` is the set of leaf ids some registered target refuses,
with every allowance granted (each is also in `constructs`). A target stops at its first refusal, so a statement with
two refused forms reports one per target. `unreadable` names a construct outside the IR.

What it does and does not promise, in one paragraph: a statement is translated only when the target
can give it the source's meaning. Where it is the same only under an assumption (text collation,
`now()` as text, lenient casts), you must name that assumption in `Options`, or you get an error and
**no text**. Where no equivalent exists, you get an error naming the construct and what to do
instead. There is no best-effort mode. A failure is a `unisql::Error` (`UnknownDialect`, `NoReader`, `Read` or
`Untranslatable`). The assumptions you can name are the variants of `unisql::Allowance` (`Allowance::ALL` lists them); each
prints as its `name()`, and the error for a missing one names it. Naming an assumption looks like this:

```rust
use unisql::{translate, Allowance, Options};
let opts = Options::default().with(Allowance::TextCollation);   // prints as `text_collation`
let t = translate("SELECT a FROM t WHERE a < $1", "postgres", "mysql", &opts).unwrap();
// t.sql is "SELECT `a` FROM `t` WHERE `a` < ?". MySQL compares text by its collation, so this needs the
// allowance (naming it says your PostgreSQL uses the `C` locale and your MySQL `utf8mb4_bin`; see "Running the
// differential tests" below); SQLite, the first example's target, does not. Without it you get the error and no text.
```

`CREATE TABLE` is translated for a stated subset of column types: from PostgreSQL to MySQL, MariaDB and SQLite, and from
SQLite, MySQL and MariaDB to PostgreSQL. It has no rows in the matrix files; `CHANGELOG.md` says per version what each type
needs, and `crates/unisql-differential/tests/create_table.rs` runs it on the real engines. For example `json` and `jsonb` go to
MySQL and SQLite as text checked as JSON, behind two allowances (`json_input_limits_differ` and, for `jsonb`,
`jsonb_stored_as_written`: `jsonb` is kept as written, not normalized). These are refused: those columns on MariaDB, and a key
or a default on such a column.

At build time, with `cargo add unisql-macros unisql-embed`, the same translation is done by the compiler and the
text is embedded; a statement a target refuses, or gives only under an assumption you have not named, is a build error ([`docs/MACROS.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/MACROS.md) has every argument). The
targets are named as above (`postgres`, `sqlite`, `mysql`, `mariadb`) and read back as `Target::Postgres`,
`Sqlite`, `Mysql` and `Mariadb`:

```rust
use unisql_embed::{Query, Target};
const Q: Query = unisql_macros::sql!(
    source = postgres,
    targets = [sqlite, mysql],
    allow = [text_collation],   // needed for the mysql target; with only sqlite as a target, leave it out
    "SELECT id FROM users WHERE id = $1"
);   // an item: put it at module level; the lines below go inside a function or a test
let sqlite = Q.for_target(Target::Sqlite).unwrap();   // .sql, .param_order, .param_bindings; `None` only for a target the call did not name
let mysql = Q.for_target(Target::Mysql).unwrap();
```

- [`docs/DESIGN.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/DESIGN.md): scope, approach, tiers, decisions.
- [`docs/MEASUREMENT.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/MEASUREMENT.md): how much of three real codebases' SQL translates (rule-table counts).
- [`docs/DIFFERENTIAL-postgres-sqlite.txt`](https://github.com/ThinkersJournal/unisql/blob/main/docs/DIFFERENTIAL-postgres-sqlite.txt): the latest differential run against real engines.
- [`docs/LICENCES.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/LICENCES.md): licences of the projects we learn from, read from their files.
- [`docs/PUBLISHING.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/PUBLISHING.md): the publish checklist and its findings.
- [`ROADMAP.md`](https://github.com/ThinkersJournal/unisql/blob/main/ROADMAP.md) and [`CHANGELOG.md`](https://github.com/ThinkersJournal/unisql/blob/main/CHANGELOG.md): what is next, and what each version changed.

## Layout

| Crate | Role |
|---|---|
| `unisql` | the `translate` entry point; the only crate most callers need |
| `unisql-core` | the IR, tiers, report, shared printer; knows no dialect |
| `unisql-sqlparser-adapter` | sqlparser AST -> IR, parameterised by per-dialect rules (replaceable) |
| `unisql-dialect-postgres` | PostgreSQL reader and target (+ `matrix-postgres-from-*.tsv`) |
| `unisql-dialect-sqlite` | SQLite reader and target (+ `matrix-sqlite-from-*.tsv`) |
| `unisql-dialect-mysql` | MySQL and MariaDB reader and target (+ `matrix-{mysql,mariadb}-from-*.tsv`) |
| `unisql-macro-core` | the checks and translation behind the compile-time macros ([`docs/MACROS.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/MACROS.md)) |
| `unisql-embed` | what the macros expand to: per-target SQL as `&'static` data, no dependencies |
| `unisql-macros` | `sql!`: check and translate a literal statement for named targets at build time ([`docs/MACROS.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/MACROS.md)) |
| `unisql-differential` | tests that run the real engines and compare results; corpus runner |

Dialects today: sources and targets `postgres`, `sqlite`, `mysql`, `mariadb`. Nine directions are
tested against real engines: postgres->sqlite, sqlite->postgres, postgres->mysql, postgres->mariadb,
mysql->postgres, mysql->sqlite, mariadb->postgres, sqlite->mysql, sqlite->mariadb. The other pairs are not tested against engines.
Statement-level coverage of SQLite as a source (which of its statements translate, and which are not read at all) is measured in
[`docs/SQLITE-STATEMENTS.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/SQLITE-STATEMENTS.md). PostgreSQL as a source is measured the same way in
[`docs/POSTGRESQL-STATEMENTS.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/POSTGRESQL-STATEMENTS.md). MySQL as a source is in
[`docs/MYSQL-STATEMENTS.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/MYSQL-STATEMENTS.md).

Each dialect module ships matrix files in the PersistAnt project's tab-separated row schema (`subject_kind, subject, backend,
version, config, enabled, reason, metadata, note, from`), generated by its differential suites. A row
is a **leaf id** and a fact a test established:

- `enabled=yes`: the leaf translated and matched the real engines (`tier=native|emulated` in
  `metadata`). A divergence a caller may accept is its own leaf `<construct>.<allowance>`
  (`tier=conditional`, `allowance=` first in `note`); the strict leaf is then `enabled=no,
  reason=wrong`, unless the only divergence is the text collation and a known-bad control shows
  that a different collation really diverges, in which case the strict leaf is `yes` under
  `config=collation=utf8mb4_bin` and the control's collation has its own `no/wrong` row.
- `enabled=no, reason=missing`: the translator refuses the form (`cast.to_uuid`, `fn:md5`).
- No row means untested, which is off. `config` is what the fixture engines ran under and ends
  `schema=none`: every row is computed from syntax alone, without a caller `Schema`.

[`docs/LEAF-CONTRACTS.tsv`](https://github.com/ThinkersJournal/unisql/blob/main/docs/LEAF-CONTRACTS.tsv) holds each leaf's written contract (a test checks that every leaf in a
matrix file has one). `unisql::analyse` returns the same ids a statement needs, including the
partial forms (`cast.to_uuid`, `upsert.no_conflict_key`, `returning.update`, `trim.multi_char`,
`fn:<agg>.order_by`, `distinct_on.star_projection`), so a gate that looks only at `constructs`
cannot let a refused form through.

## Checking your own statements on every target (the prepare check)

`unisql-differential` (not published; it links database drivers, which the library never does) has
`prepare_check(&mut engines, source, &targets, &options, &catalogue)`: it translates each `(id, sql)` of your
statement catalogue for each target and `PREPARE`s the text on a real engine opened with your target schema,
returning one row per statement and target (`Prepared`, `Refused(reason)` or `Rejected { sql, error }`).
Nothing is executed. `crates/unisql-differential/tests/prepare_check.rs` is the worked example. Because the
crate is not on crates.io, copy that function and `Engines::prepares` (about 60 lines) into your own test crate
with the drivers you already use; asserting that every row is `Prepared` is the whole check.

## Running the differential tests

They need real engines and fail (never skip) if one is unreachable:

```sh
docker run -d --name unisql-pg -e POSTGRES_PASSWORD=unisql   -e POSTGRES_INITDB_ARGS="--locale=C --encoding=UTF8" -p 127.0.0.1:55432:5432 postgres:16
docker run -d --name unisql-mysql -e MYSQL_ROOT_PASSWORD=unisql -e MYSQL_DATABASE=uni   -p 127.0.0.1:53306:3306 mysql:8.4 --character-set-server=utf8mb4 --collation-server=utf8mb4_bin
docker run -d --name unisql-mariadb -e MARIADB_ROOT_PASSWORD=unisql -e MARIADB_DATABASE=uni   -p 127.0.0.1:53307:3306 mariadb:11.4 --character-set-server=utf8mb4 --collation-server=utf8mb4_bin
cargo test -p unisql-differential
```

`UNISQL_PG_URL`, `UNISQL_MYSQL_URL` and `UNISQL_MARIADB_URL` override the connection strings. The
collations are not incidental: PostgreSQL's `C` locale and MySQL's `utf8mb4_bin` are what make text
ordering and equality agree, which is the premise of the `text_collation` allowance. Versions the
last run used (the commands above name tags; the digests are the images that run pulled): PostgreSQL 16.15, SQLite 3.54.1 (compiled in, not a system library), MySQL 8.4.11
(`sha256:6ea90827b1100f8f2ae306a539f86d2c264a26ed435a2a9f75551dd5c3aeb242`), MariaDB 11.4.13
(`sha256:1292844148b311e4ed4300022a996d39083f415a963e970cf47cad1b3b18e3a6`).

## Licence

`MIT OR Apache-2.0` for the code. The logo in `assets/` is "Unicycle" by GDJ from
[Openclipart](https://openclipart.org/detail/221146/unicycle) (public domain per the site; see
[`docs/LICENCES.md`](https://github.com/ThinkersJournal/unisql/blob/main/docs/LICENCES.md)).
