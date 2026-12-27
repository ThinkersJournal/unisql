# UniSQL roadmap

Written 2026-10-14 at origin/main 0844289 (0.2.0); updated at e68dc8f (0.3.0) and again after row locks. It records what is *not* done,
in the order the maintainers intend to take it, with the reason and how each item would be verified. It is
not a promise of dates, and the order may change. Direction comes from `docs/DESIGN.md` (sections
0.1, 2.1, 2.2, 5): comprehensive dialect coverage rather than
consumer-driven, dialects modular, the parser replaceable, SQLGlot the primary reference.

Every item ships with a differential test against the real engines (digest-pinned in
`.github/workflows/ci.yml`), a matrix row (leaf id plus contract line in `docs/LEAF-CONTRACTS.tsv`),
and a CHANGELOG entry; a form with no verified mapping is refused, never guessed.

## Next

1. **Corpus-driven reader gaps.** Re-run at the refs the D files were made at (humboldt `b7cd95e7`,
   auth `4582a64f`, lightbulb `34e5432b`) with the `note` field, the `not_in_ir` residual of DML is:
   `Interval` 21 (**done at 0.5.0**: `ts +/- INTERVAL 'n unit'` reads as `make_interval`), `current_date`
   without parentheses 7 (**done**) and `current_user` 1 (**done** as a refusal leaf), `Insert` as a set expression (`WITH .. INSERT`) 6 (**done**),
   `AtTimeZone` 2, `EscapedStringLiteral` 2, a function over a subquery 2 (these three **done**), `Extract` 1, `Array` 1.
   (`data_type` 25 are PostgreSQL catalog types, refused correctly; `statement` 65 and
   `multiple_statements` 34 are DDL and scripts, out of scope.) The PostgreSQL-source DML corpus has no residual the IR cannot read (`current_user`,
   `Extract` and `Array` are read and refused by leaf). The MySQL reader gaps found earlier
   (`<=>`, `INSERT IGNORE`, `||` as OR, `SUBSTRING`) were **done at 0.10.0**. The MySQL-source
   corpus now exists (`crates/unisql-differential/corpus/mysql/`, test `mysql_corpus`); its gap list
   is the next section.
   *Verified by:* the same corpus re-run: `not_in_ir` falls, and each new form has a differential case.
2. **Schema, what is left.** `Schema`, `schema_from_ddl` and collation interpretation are in. The live
   catalog reader is PersistAnt's, in its sqlx driver crate, after its D2-D6. Possible extensions: view
   columns from `CREATE VIEW` (**done at 0.25.10**), `LIKE`/`ILIKE` against a column's collation (**done at 0.26.0**, under the
   allowance comparisons use).

3. **Compile-time macros** (`unisql-macro-core`, `unisql-macros`, `unisql-embed`; design in
   `docs/MACROS.md`, written 2026-10-18 at 0.24.11, status: slices 1 to 5 built at 0.24.18; PersistAnt's catalog `Checker` and its re-export are its own rows; dialect-feature gating decided against, with measurements, in `docs/MACROS.md` section 4). A literal statement is
   syntax-checked, placeholder-checked and translated for each named target at build time; a refusal is
   a build error; PersistAnt layers catalog checks through a `Checker` seam. Slices, each one PR and each
   checked by a `trybuild` compile-fail suite: (1) macro-core and embed, (2) bare `sql!` PostgreSQL to
   SQLite/MySQL, (3) `allow`/`requires`/`forbids` and the argument form, (4) `schema = ` and the
   `Checker` seam agreed with PersistAnt, (5) caching, measured build cost, positions in
   `ReadError::Syntax`. *Verified by:* compile-fail cases per failure kind, and compile-pass cases whose
   embedded text equals `unisql::translate`.

## Dialect coverage priorities (PostgreSQL, MySQL, MariaDB, SQLite)

Ordered 2026-12-05 by what PersistAnt needs first, then by how much of each dialect is unread. The statement-by-statement
measurements are `docs/{POSTGRESQL,MYSQL,SQLITE}-STATEMENTS.md`.

1. **Release the `CREATE TABLE` subset, with types stated per dialect.** A `bytea` key needs a bound stated in the source,
   `CHECK (octet_length(k) <= n)`, which becomes `VARBINARY(n)` (PersistAnt's key/value tables use `VARBINARY(1024)`). *Verified by:* `tests/create_table.rs`, extended to compare stored values.
2. **Column codecs** as PersistAnt's `embed` applies them (their work; ours is what they find missing).
3. **Parameter and result types from a schema**, without sqlx offline records; `schema_from_ddl` is the start.
4. **`CREATE TABLE` from MySQL, MariaDB and SQLite**, and to PostgreSQL (a first MySQL/MariaDB subset done; their `DATE`, table-level foreign keys and `AUTO_INCREMENT` done; booleans stay refused: `BOOLEAN` is an integer type that takes `TRUE` and other values, and no PostgreSQL column keeps both, so a mapping would change which inserts work; revisit when a consumer asks); timestamps (`timestamp` to MySQL/MariaDB done; SQLite `date` and `timestamp` as canonical text done; `timestamptz` open; `uuid` from PostgreSQL done; SQLite `STRICT` tables to PostgreSQL done, rowid keys included), JSON (`json` to MySQL and SQLite done; `jsonb` to MySQL and SQLite done as text kept as written, behind an allowance; MariaDB refused), `CHECK` (foreign keys without actions and one-column comparisons in `CHECK`: done from PostgreSQL).
5. **Targets that are thin:** SQLite as a target for date arithmetic (`concat()` of text done); MySQL/MariaDB and SQLite as sources
   for functions (SQLite date modifiers: whole days, months, years and start of day, month or year and `weekday N`, chained up to three, to PostgreSQL done; to MySQL/MariaDB in `date`, `datetime`, `time`, `unixepoch`, `julianday` and `strftime` (time modifiers not in `date`), for `'now'`, a literal date or a column (allowance `date_operand_is_canonical`), done; other functions and other modifiers open); upsert from MySQL.
6. **Unread data statements and clauses:** multi-table `UPDATE`/`DELETE` (done, see the MySQL-source gap list), index hints and `STRAIGHT_JOIN` (done: kept when the dialect in and out is the same MySQL or MariaDB, left out under an allowance for another target), `JSON_TABLE` (not planned: no consumer),
   `WINDOW` (done for column keys in the select list), `LOCK IN SHARE MODE` and `TABLE` (parser-bound: the parser rejects the text), `VALUES` (done where its column names cannot be referred to, without `ORDER BY`/`LIMIT`).
   Known limits of the kept hints: `STRAIGHT_JOIN` in the source of a multi-table `UPDATE` or `DELETE` is still left out and noted, even in the same dialect;
   `USE KEY`, `FORCE KEY` and `IGNORE KEY` print as `INDEX`; MySQL to MariaDB and MariaDB to MySQL are different dialects here, so those hints are left out under the allowance.
7. **Other statements** (`ALTER`, `DROP`, `CREATE INDEX`, views, transaction control): not planned while D6 keeps
   migrations with the caller; listed so the measured gap is not read as an oversight.

## Later

- **Date and time functions**: built (`date_trunc`, `extract`, `date_part`, `to_char` with a literal format,
  `age` refused with a reason; per-leaf matrices). What stays refused: `fn:date_trunc.decade`, `extract.century`,
  `fn:age` (a calendar interval no target can hold) and `to_char` formats outside the supported pieces
  (`fn:to_char.format`). A new field or format is a new leaf with a verified mapping, not a gap in this row.
- **More verified mappings** (0.27.5 added reverse/repeat/concat_ws/left/right/lpad/rpad to MySQL and MariaDB from engine behaviour, no SQLGlot; `split_part` (0.27.9) and literal-key JSON `->`/`->>` (0.27.10) and integer-index `->`/`->>` (0.27.12) and literal-path `#>`/`#>>` (0.27.13) were added; regexp and JSON paths beyond a key, index or literal key path remain), derived from SQLGlot only with a file+SHA trace and its MIT notice kept
  (`docs/LICENCES.md`): string and regexp functions, JSON paths for MySQL beyond a key, index or literal key path, `substring`/`position` families.
- **Source dialects beyond the four** (SQL Server, Oracle), once target coverage for them is planned:
  the dialect crates are separable, so each is a new crate.
- **The adapter's parser dependency** stays replaceable: a second adapter (or an own reader for one
  dialect) is the test that the seam is real. Not started.
- **`unisql-differential` `corpus` runner as a CI artefact**, so the corpus percentages in the docs
  are regenerated, not hand-copied.

## Not planned here

- **Migrations and DDL beyond `CREATE TABLE`.** Schema management stays with the migration tool (D6, amended
  2026-12-05: a stated `CREATE TABLE` subset is translated).
- **Division with PersistAnt (agreed 2026-12-05).** UniSQL translates one `CREATE TABLE` statement's text and refuses
  the rest. Nothing existing in `persistant-migrate` needs it; the only possible use is a new opt-in authoring step
  (not built, not promised) writing per-dialect `.sql` from PostgreSQL `CREATE TABLE` for the caller to review and
  commit, where a refused statement fails the step. `load_dir`/`up`/`status`/`verify-fresh`/`snapshot --scratch` apply
  file text as written, with no run-time translation (the executed SQL would differ from the checksummed text);
  `snapshot --from-files` stays on `schema_from_ddl`; the `_sqlx_migrations` shape and SHA-384 checksums are unaffected.
- **Executing statements.** UniSQL returns text and bindings; drivers are the caller's.
- **Publishing**: all nine crates are on crates.io (0.26.0 read back 2026-10-24); each later version is an ordinary bump
  (`docs/PUBLISHING.md`).

## MySQL-source corpus: the gap list

Measured by `cargo test -p unisql-differential --test mysql_corpus` (verdicts in
`corpus/mysql/expected.tsv`, regenerated with `UNISQL_BLESS=1`). The corpus is 129 statements: 111
curated MySQL/MariaDB idioms (written from the reference manuals, not from any project; **their
counts say what is reachable, not how common it is**) and 18 DML statements of auth-framework's
MySQL storage backend (read at `881c696d`, real code). Every statement is accepted by MySQL 8.4 or
MariaDB 11.4 (`PREPARE` over the corpus schema); the translation to PostgreSQL, SQLite and MariaDB
runs with all allowances and the schema read from the corpus DDL, and each translated text is
prepared on the PostgreSQL / SQLite engine. What it does *not* do: execute and compare results (that
stays the per-mapping differential cases), and it is only as wide as the idioms listed.

At the first run: 129 statements; to PostgreSQL 57 translated or conditional, 27 refused by leaf,
41 not in the IR, 4 syntax errors (SQLite and MariaDB differ by a few). It found four defects, **fixed**
with the corpus: `schema_from_ddl` panicked on any quoted identifier in DDL; `UPDATE LOW_PRIORITY t`
was written as a table named `low_priority`; `DEFAULT` in `VALUES` was written as the identifier
`"default"`; SQLite `group_concat(DISTINCT x, ',')` is invalid (now `group_concat(DISTINCT x)`, or a
refusal for another separator).

Gaps, by what closing them takes (statement ids in the corpus in parentheses):

- **Reader, done at 0.17.5:** `INSERT .. SET` (a reader desugar to `(cols) VALUES (..)`).
- **Reader, done at 0.18.0 (IR fields, an AST break):** `REPLACE INTO` (native on MySQL/MariaDB and as
  `INSERT OR REPLACE` on SQLite; on PostgreSQL an upsert over every column when the schema states the
  table and its one unique key, allowance `replace_is_upsert`), `JOIN .. USING` and `NATURAL JOIN`.
- **Reader, done at 0.19.0 (IR field `Expr::IsBool`, an AST break):** `IS [NOT] TRUE` / `IS [NOT] FALSE` (`is_true`;
  translated to all three targets, differential cases against PostgreSQL, SQLite, MySQL, MariaDB).
- **Reader, done (IR fields `order_by`/`limit` on `Update`/`Delete`, an AST break):** `UPDATE/DELETE ..
  ORDER BY .. LIMIT` (`update_limit`, `delete_limit`; native on MySQL/MariaDB, a `ctid`/`rowid` subquery
  on PostgreSQL/SQLite).
- **Reader, done:** multi-table `UPDATE t JOIN u ON .. SET ..` / `DELETE t FROM t JOIN u ON ..` (inner and
  cross joins; the ON conditions move into WHERE). Written as `FROM`/`USING` on PostgreSQL, `UPDATE .. FROM` on
  SQLite (no multi-table DELETE there), a comma join on MySQL/MariaDB. Outer joins, `SET` on a joined table and
  `DELETE a, b FROM ..` are refused; the comma form `UPDATE a, b SET ..` is parser-bound.
- **Reader (not in the IR), would be mappable:**
  `LIKE BINARY` (sqlparser reads it as a cast to BINARY,
  `not_in_ir:data_type`), unary `~` (unsigned on
  MySQL), `CONVERT(x USING cs)` and `CAST(x AS CHAR(n))`/`BINARY`, `WITH ROLLUP`, three-argument `LOCATE`, `ROUND`/`POWER`/`SQRT`/`GREATEST`/`LEAST` (types or NULL handling differ), bit literals (hex literals are read). `DATE_ADD`/`DATE_SUB(x, INTERVAL n unit)` are **done** (read as `x +/- INTERVAL`).
- **Reader, parser-bound (sqlparser 0.63.0 rejects the text):** `7 DIV 2`, `LOCK IN SHARE MODE`,
  `SELECT .. INTO OUTFILE`, `TABLE t`. Upstream issues to file if a consumer needs them.
- **Reader, dialect-specific and not worth an IR form:** double-quoted strings (`"alice"`, a MySQL
  default that conflicts with SQL's identifier quoting: needs `ANSI_QUOTES` known), `SQL_CALC_FOUND_ROWS`, user variables (`@x := ..`), `MATCH .. AGAINST`, `VALUES ROW(..)`
  with a column alias list, `IGNORE` and `DELAYED` on data changes (`LOW_PRIORITY`, `HIGH_PRIORITY` and `QUICK` are done).
- **Statements that are not DML** (`SET`, `SHOW`, `EXPLAIN`, `USE`, transactions, `CALL`,
  `TRUNCATE`): out of scope by design (translation is of DML; DDL and session control stay with the
  caller).
- **Target mappings: date/time group done at 0.17.4** (each with differential cases against the
  real engines): `UTC_TIMESTAMP()` / `UTC_TIMESTAMP(6)` (other precisions refused by leaf
  `fn:utc_timestamp.precision`; on SQLite text with millisecond resolution, allowance
  `timestamp_millisecond_resolution`), `UTC_DATE()`, `CURDATE()` (read as `CURRENT_DATE`),
  `DATEDIFF(a, b)`, `DATE(x)`; a MySQL/MariaDB source passes these through to MySQL/MariaDB unchanged.
  Auth-framework's two `UTC_TIMESTAMP(6)` statements now translate. **String group done at 0.18.2** (`CONCAT_WS`, `LEFT`, `RIGHT`, `REPEAT`, and on
  PostgreSQL `LPAD`/`RPAD`/`REVERSE`; SQLite has no `LPAD`/`RPAD`/`REVERSE`). **Still refused by leaf** (a
  verified mapping would close each): `DATE_FORMAT` (to PostgreSQL done for numeric pieces; names and other targets open),
  `UNIX_TIMESTAMP`/`FROM_UNIXTIME` (session time zone), `TIMESTAMPDIFF`, `YEAR`/`MONTH`/`DAY`/`HOUR`
  (map to `EXTRACT`, whose result type differs: numeric on PostgreSQL), `MD5`/`SHA1`/`SHA2`, `FIELD`, `RAND`, `UUID` (v1, not v4),
  `LAST_INSERT_ID`/`ROW_COUNT`/`VERSION`/`SLEEP`, the JSON function family.
- **`ON DUPLICATE KEY UPDATE` to PostgreSQL/SQLite: done at 0.17.3.** `Schema` carries unique keys
  (`Schema::with_unique_key`, or read by `schema_from_ddl` from `PRIMARY KEY`, `UNIQUE`, `CREATE
  UNIQUE INDEX`); a statement with no stated key is written `ON CONFLICT (key)` when the table has
  exactly one stated key (leaf `upsert.key_from_schema`), and still refused (`upsert.no_conflict_key`,
  reason names the schema) for several keys, none, or an index the reader could not express. All 3
  auth-framework upserts translate and are accepted by PostgreSQL and SQLite. Unqualified columns in
  the SET list are written `table.col` (PostgreSQL finds them ambiguous with `EXCLUDED`).
- **`text_collation` on almost everything:** the schema's string columns carry
  `utf8mb4_unicode_ci` (stated), so every comparison needs the allowance by design.

## Integration proposal: auth-framework's storage SQL through UniSQL

Proposal only, no code. Written 2026-10-14 at unisql 0.18.2 from auth-framework `origin/main`
`86de4cdf` (read with `git show`, never a working tree). The numbers below are from the `corpus`
runner over the SQL string literals of the two files named, with every allowance granted and no
schema; they are a classification of the text, not an execution.

**What is there today.** auth-framework has no `unisql` dependency. Its MySQL backend is gone from
`main` (removed because `sqlx-mysql` pulls `rsa`, RUSTSEC-2023-0071; its Cargo.toml says so), so the
statements this repository's MySQL-source corpus was cut from (`881c696d`, `src/storage/mysql.rs`) no
longer ship. Two SQL backends remain, each hand-written: `src/storage/postgres.rs` (sqlx, 29 literals:
20 DML, 9 DDL) and `auth-storage-sqlite/src/lib.rs` (unpublished crate, 28 literals: 22 DML, 6 DDL).
Migrations (DDL) live in `src/migrations`.

**What UniSQL does with them.**

| Direction | DML statements | Result |
|---|---|---|
| PostgreSQL text -> SQLite | 20 | all 20 translate: 11 exact, 9 conditional |
| SQLite text -> PostgreSQL | 22 | all 22 translate: 17 exact, 5 conditional (`text_collation`) |
| PostgreSQL text -> MariaDB/MySQL | 20 | 19 translate; 1 refused: `ON CONFLICT .. DO UPDATE .. WHERE` (no WHERE on `ON DUPLICATE KEY UPDATE`; line 410 of `postgres.rs`) |

Allowances the PostgreSQL -> SQLite set needs: `now_as_text` (9), `text_collation` (9),
`epoch_whole_seconds` (1), `lenient_cast` (1), `like_case_sensitivity_is_connection_setting` (1).
Each is a statement about their data that they can read and grant or not; `text_collation` shrinks
when a `Schema` read from their migrations says which columns are not text.

**What it would take.**

1. **One source of truth.** Keep the PostgreSQL statements (the recommended backend) as the text they
   maintain; derive the SQLite statements with `unisql::translate(sql, "postgres", "sqlite", &opts)`
   once at storage construction and cache the `Translation` (text, `ParamBinding`s). The second
   hand-written copy (`auth-storage-sqlite`) becomes generated, which is where the drift risk is.
2. **A reviewed allowance list** in one place in their crate, with a comment per allowance saying why
   it holds for their data. Anything not granted fails at startup naming the construct, not at query
   time.
3. **A schema.** `schema_from_ddl(<migrations>, "postgres")` into `Options::with_schema`, so non-text
   columns need no collation assumption and `ON CONFLICT`/upsert keys are known.
4. **Parameter binding.** Placeholders are renumbered by the translator; an array parameter
   (`= ANY($1)`) has a per-target binding in the report (`ParamBinding`) that the driver glue must
   follow (a JSON text on SQLite).
5. **Their tests do the proof.** Their existing storage tests run against both engines; the
   `unisql-differential` pattern (run the source text on one engine, the translation on the other,
   compare rows) is the model if they want the proof for each statement rather than a spot check.
6. **Dependencies and versions.** `unisql = "0.18"` from crates.io once it is published
   (0.x: the second number is the breaking one, so pin the minor); its MSRV (1.94) is below theirs
   (1.95). No driver is pulled in.

**What stays theirs.** DDL and migrations (UniSQL does not translate DDL), drivers, row mapping, and
any statement outside the DML the corpus covers (`CREATE TABLE`, `CREATE INDEX`, 15 of the 57 literals).

**MySQL/MariaDB again.** UniSQL would produce MySQL text for 19 of 20 statements, but the blocker that
removed the backend was the driver crate's dependency, not the SQL: a MySQL driver without that
advisory, or an accepted risk, is their decision; the refused statement needs a rewrite of the
`WHERE` into the SET expressions.

**Risks.** Allowances are assumptions, so a wrong one is a silent behavioural difference: that is why
each is named and why they should be granted one by one. UniSQL is pre-1.0 and has no consumer yet;
auth-framework would be the first, so an API change in either direction is cheap now and expensive
later.

## Binding invariant sweep

- **Placeholders vs `param_order`** (0.27.6 fixed a mapping that wrote a parameter twice): `crates/unisql/tests/param_binding.rs` checks a statement list per
  source dialect (PostgreSQL about 80, MySQL about 40, SQLite about 30). *Done* for the three sources at 0.27.7. A new mapping that
  repeats an argument must add a statement with a parameter in that argument to the list; the list covers the mappings that existed at 0.27.7 and is not generated from the mapping table.

## Known gaps (documented, not planned)

- **`ON CONFLICT (cols) WHERE <index predicate> DO ...`** (a partial unique index as the arbiter):
  `sqlparser` 0.63.0 rejects the predicate in the conflict target, in the PostgreSQL and generic dialects,
  so the reader reports a syntax error for it (one Humboldt statement). Upstream:
  [apache/datafusion-sqlparser-rs#2625](https://github.com/apache/datafusion-sqlparser-rs/issues/2625)
  (open) and its fix [#2627](https://github.com/apache/datafusion-sqlparser-rs/pull/2627) (open PR).
  Once released, bump the pin, add `OnConflict.target_where` to the IR (PostgreSQL and SQLite write it;
  MySQL refuses it by leaf) and a differential case. Nothing to do on our side until then.
- **`INSERT OR REPLACE`** is read as `REPLACE INTO` (see the 0.18.0 reader row) and, with a schema stating the one unique key, translates to PostgreSQL as an upsert
  (`replace_is_upsert`; differential cases `or_replace_existing`, `or_replace_new`, 0.27.11). Still open: SQLite replace semantics with no conflict key, which has no schema to name.
- **Table-valued functions in FROM** are read and refused by leaf (`table_function.<name>`) on SQLite and
  MySQL/MariaDB; `generate_series` with integer literal bounds is mapped through a recursive CTE (0.24.8); other table
  functions, and non-literal bounds (which need LATERAL), remain refused.

## From the docs audit (2026-10-24)

Written at origin/main 33d6115 (0.26.3) by reading every spec and design document (`README.md`,
`docs/DESIGN.md`, `docs/MACROS.md`, `docs/MEASUREMENT.md`, `docs/PUBLISHING.md`, `docs/LICENCES.md`, this file)
against this roadmap. Each row is work a document names that no row above covers. **open** = nobody holds it;
**held** = waiting on the named party; **done** = already shipped (the PR or version is given). Nothing here is started.

- **`raw(dialect, "..")` escape hatch** (DESIGN 3.2): a typed pass-through fragment that declares its one dialect
  and is refused by other targets at open time. No code exists. *Held: CireSnave* (does a raw tier belong in a
  library whose rule is "no text on refusal"?).
- **Dialects behind `unisql` cargo features** (DESIGN 2.1.4: `postgres`, `sqlite`, `mysql`): the facade has only a
  `serde` feature and always compiles all three dialect crates. MACROS section 4 decided against gating for the macros
  (a measured 5%). *Held: CireSnave* (amend DESIGN or build the features).
- **`rel.*` composition with PersistAnt** (DESIGN 5.3 to 5.6): the `rel.source_dialect(d)` need, the report's
  construct-to-capability mapping, and an optional dev-dependency drift test against `persistant-core`. `analyse`
  already returns leaf ids (done). *Held: PersistAnt* (vocabulary and row schema are theirs).
- **Prepare check as a shipped mechanism** (DESIGN 6.2, "the recommended first mechanism"): translate a program's
  statement catalogue and `PREPARE`/`EXPLAIN` on each target. *Done by recipe* (0.27.1, PM ruling 2026-10-25):
  `unisql_differential::prepare_check` plus the README recipe; a published crate with driver dependencies is
  revisited only if two consumers ask.
- **`unisql::query!` / `sqlx::query!` hand-off** (DESIGN 6.3, D3 spike): the translate-at-build half is done as
  `sql!` (0.24.14 to 0.24.18). Handing the source text to `sqlx::query!` for the source check, and whether that
  works with `sqlx::Any`, is unverified. *Held: PersistAnt* (the first consumer; typed records are theirs).
- **Integrations with Diesel and sqlx** (DESIGN section 4 table says "a `diesel` feature" and "a `sqlx` feature";
  DESIGN 2.2 says integrations are separate crates that call `translate`). Not designed; the two passages disagree.
  *Spike note done 2026-12-04* (DESIGN 4.1: separate crates; both passages now agree). *Open:* the
  integration crates themselves, sqlx first; nothing was run against either driver yet. Target date 2027-01-16.
  `unisql-sqlx` (SQLite and PostgreSQL, unpublished) binds a translation's parameters, and `unisql-diesel`
  (SQLite, unpublished) does the same for Diesel, with a `postgres` module that builds the query (no connection); MySQL for either is not started.
- **Search for other Rust SQL-transpile crates** (DESIGN section 4 gap: "comes before any further emitter work").
  *Done* 2026-10-25 at README level (DESIGN section 4): no fail-closed multi-target crate found; `sqlt` is best-effort
  with warnings, `sqlquack` is fail-closed for DuckDB only. The source of `sqlglot-rust` and `polyglot-sql` was read 2026-10-25 (spot check): both best-effort by default.
- **`THIRD-PARTY-NOTICES`** (LICENCES.md, PUBLISHING 6): required in the package when anything is derived from SQLGlot;
  belongs to the "More verified mappings" row above. *Open*, with that row. The `sqlparser` licence file was
  byte-read 2026-10-25 and equals upstream's at `v0.63.0` (LICENCES.md "Our own dependency"). *Done.*
- **Column and type codec per target** (MEASUREMENT "The oracle finding": timestamp as text vs epoch, JSONB as
  text, row-as-blob). `Schema` and the `text_collation`/`now_as_text` allowances cover part. A first-class
  "Types" input is not built. *Open;* the consumer side is auth-framework's (proposal above).
  **Design note (2026-12-04).** Types and targets: a timestamp stored as integer unix seconds, and a JSON
  document stored as text; SQLite first, then MySQL/MariaDB. Row-as-blob is a different schema, not a
  column codec, and is out of scope. The caller declares a codec in `Options` (not in `Schema`, so the
  schema snapshot format is unchanged). Known-bad controls, run against PostgreSQL and SQLite
  (`diverge_codec_*`): `expires_at > now()` on epoch storage returns no rows, reading the column returns a
  number, and JSON equality compares text. *Slice 1:* `Options::with_codec` refuses
  (`codec.epoch_seconds`, `codec.json_text`) any translation touching the table. *Later slices* lift one
  position at a time, each with a round-trip differential case: parameter comparison and insert/update
  values (a new `ParamBinding`), comparison with `now()`, selected columns (reported for decoding).
  JSON equality stays refused. Target date for the row: 2027-01-16.
  *Slice 2:* the PostgreSQL `INSERT .. VALUES` parameter position for SQLite (`ParamBinding::EpochSeconds`,
  round-trip case `epoch_codec_insert_round_trips`). Update values are done the same way (`epoch_codec_update_round_trips`). Parameter comparisons in `UPDATE`/`DELETE` are done (`epoch_codec_comparison_round_trips`). A plain `SELECT` of uncoded columns with parameter comparisons is done (`epoch_codec_select_round_trips`). `> now()` and `<= now()` are done (`epoch_codec_now_comparison_round_trips`, allowance `epoch_now_is_statement_start`). Selected epoch columns are reported in `epoch_columns` (`epoch_codec_selected_column_round_trips`). The same positions are done for MySQL and MariaDB (`epoch_codec_mysql_round_trips`, `epoch_codec_mariadb_round_trips`). The JSON codec is done for written values and selected columns on all three targets (`json_codec_round_trips`, `json_codec_mysql_round_trips`, `json_codec_mariadb_round_trips`); comparing the coded column stays refused.
- **Corpus numbers regenerated, not hand-copied** (MEASUREMENT, 2026-10-12 design-phase counts that predate any
  emitter): this is the "`corpus` runner as a CI artefact" row in Later. *Open*, same row.
- **README example compiled** (PUBLISHING 5). *Done* in 0.26.7: both README files are `include_str!`-ed as
  doc-tests in `crates/unisql/src/lib.rs`.
- **Macros, open questions** (MACROS section 9): a `Target` enum in `unisql-embed` and a compile error for a
  target that was not embedded (the ROADMAP's "B", *held: CireSnave*); a project-wide default `targets` list
  (*open*, wrapper macro in the consumer, nothing in this repo); a `query_as`-style typed record (*PersistAnt's*,
  out of UniSQL).
- **Done, for the record:** crate names claimed and published (MACROS 2, PUBLISHING 1 and 7; all nine at 0.26.0);
  `translate_str` (DESIGN 2.2.1, `unisql` 0.2x); first measurement deliverable (DESIGN 7, `docs/MEASUREMENT.md`);
  per-leaf matrix files and contracts (DESIGN 2 item 6, README); logo provenance (0.26.1, `assets/PROVENANCE.md`).
- **Stale text corrected in this change:** README status and "not yet published" lines, the `PUBLISHING` link text,
  and the "Publishing" line above all said 0.16.x or unpublished; the crates.io API gives 0.26.0 for all four
  crates checked. `docs/DESIGN.md` section 3.1 and 11 still call the tier table a "proposal" and
  `RETURNING`/`ON CONFLICT .. WHERE` on SQLite "not run"; the differential suites have since run them. *Done* in 0.27.2: the
  pass over DESIGN's UNVERIFIED list against the matrix files (rows without a leaf stay unverified).
