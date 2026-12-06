# unisql-sqlx

Run a [UniSQL](https://github.com/ThinkersJournal/unisql) translation through sqlx. SQLite (`translate`) and
PostgreSQL (`postgres::translate`) so far, and not published.

`translate` turns one statement written in a source dialect into a `Statement`; `Statement::query`
binds the values, given in source order (`$1` first), and refuses a value that does not fit the way the
translation says the parameter must be bound. A column listed by `Statement::epoch_columns` comes back
as integer unix seconds, which the caller decodes. A parameter of a JSON-text column takes
`Value::Json`; a column listed by `Statement::json_columns` comes back as text for the caller to parse.
