# unisql-diesel

Run a [UniSQL](https://github.com/ThinkersJournal/unisql) translation through Diesel. SQLite only so
far, plus a `postgres` module that builds the query for PostgreSQL, and not published. The
PostgreSQL module uses Diesel's pure-Rust `postgres_backend` feature, so it builds the query but links no
connection: run it on any Diesel PostgreSQL connection (for example `diesel-async`). Diesel's own
connections for PostgreSQL and MySQL link C client libraries and are not wired up; MySQL is not started.

`translate` turns one statement written in a source dialect into a `Statement`; `Statement::query`
binds the values, given in source order (`$1` first), onto `diesel::sql_query`, and refuses a value
that does not fit the way the translation says the parameter must be bound. A column listed by
`Statement::epoch_columns` comes back as integer unix seconds, which the caller decodes. A parameter
of a JSON-text column takes `Value::Json`; a column listed by `Statement::json_columns` comes back as
text for the caller to parse.

The crate does not choose how SQLite is linked: enable `libsqlite3-sys`'s `bundled` feature, or link
a system library.
