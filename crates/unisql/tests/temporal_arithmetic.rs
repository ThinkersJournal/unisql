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

#[test]
fn a_fraction_of_a_month_is_refused_on_sqlite() {
    let mut options = unisql::Options::default();
    options.allow = vec![unisql::Allowance::TimestampArithmeticAsText]
        .into_iter()
        .collect();
    let whole = "SELECT at + interval '1 month' FROM e";
    unisql::translate(whole, "postgres", "sqlite", &options).unwrap();
    for sql in [
        "SELECT at + interval '1.5 months' FROM e",
        "SELECT at - interval '0.5 years' FROM e",
    ] {
        let err = unisql::translate(sql, "postgres", "sqlite", &options).unwrap_err();
        assert!(
            err.to_string().contains("fn:make_interval.month_year"),
            "{sql}: {err}"
        );
    }
}

#[test]
fn the_epoch_of_a_shifted_timestamp_is_not_a_difference() {
    let mut options = unisql::Options::default();
    options.allow = vec![
        unisql::Allowance::TimestampArithmeticAsText,
        unisql::Allowance::EpochWholeSeconds,
    ]
    .into_iter()
    .collect();
    let sql = "SELECT EXTRACT(EPOCH FROM at - interval '1 day') FROM e";
    let out = unisql::translate(sql, "postgres", "sqlite", &options).unwrap();
    assert!(out.sql.contains("strftime('%s', datetime("), "{}", out.sql);
}
