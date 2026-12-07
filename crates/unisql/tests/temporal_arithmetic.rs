// SPDX-License-Identifier: MIT OR Apache-2.0

//! `+` and `-` on dates and timestamps are refused across engines.

#[test]
fn arithmetic_on_a_date_or_time_is_refused() {
    let mut options = unisql::Options::default();
    let ddl = "CREATE TABLE e (d date, t timestamp, n int)";
    options.schema = Some(unisql::schema_from_ddl(ddl, "postgres").unwrap().schema);
    for sql in [
        "SELECT d + 1 FROM e",
        "SELECT d - d FROM e",
        "SELECT t - t FROM e",
        "SELECT d + n FROM e",
        "SELECT (d) - 7 FROM e",
        "SELECT max(d) - min(d) FROM e",
    ] {
        for target in ["mysql", "mariadb", "sqlite"] {
            let err = unisql::translate(sql, "postgres", target, &options).unwrap_err();
            assert!(
                err.to_string().contains("temporal_arithmetic"),
                "{sql} {target}: {err}"
            );
        }
        unisql::translate(sql, "postgres", "postgres", &options).unwrap();
    }
    unisql::translate("SELECT n + 1 FROM e", "postgres", "sqlite", &options).unwrap();
}
