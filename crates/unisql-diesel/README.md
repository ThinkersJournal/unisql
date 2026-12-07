# unisql-diesel

Run a [UniSQL](https://github.com/ThinkersJournal/unisql) translation through Diesel. SQLite only so
far, and not published. Diesel's PostgreSQL and MySQL backends link the C client libraries, and are
not wired up.

`translate` turns one statement written in a source dialect into a `Statement`; `Statement::query`
binds the values, given in source order (`$1` first), onto `diesel::sql_query`, and refuses a value
that does not fit the way the translation says the parameter must be bound. A column listed by
`Statement::epoch_columns` comes back as integer unix seconds, which the caller decodes. A parameter
of a JSON-text column takes `Value::Json`; a column listed by `Statement::json_columns` comes back as
text for the caller to parse.

The crate does not choose how SQLite is linked: enable `libsqlite3-sys`'s `bundled` feature, or link
a system library.
