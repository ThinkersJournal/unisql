// SPDX-License-Identifier: MIT OR Apache-2.0
//! SQLite's `CURRENT_DATE`, `CURRENT_TIMESTAMP` and `date('now')` are UTC; each translation must
//! say so itself rather than follow the target's session time zone.

use unisql::{Allowance, Options};

#[test]
fn the_sqlite_clock_is_written_as_utc() {
    let all = Allowance::ALL
        .iter()
        .fold(Options::default(), |o, a| o.with(*a));
    let today = "SELECT CAST(NOW() AT TIME ZONE 'UTC' AS DATE)";
    for (target, sql, want) in [
        ("postgres", "SELECT CURRENT_DATE", today),
        ("postgres", "SELECT date('now')", today),
        (
            "postgres",
            "SELECT CURRENT_TIMESTAMP",
            "SELECT DATE_TRUNC('second', NOW() AT TIME ZONE 'UTC')",
        ),
        ("mysql", "SELECT CURRENT_DATE", "SELECT UTC_DATE()"),
        (
            "mysql",
            "SELECT CURRENT_TIMESTAMP",
            "SELECT UTC_TIMESTAMP()",
        ),
        ("mariadb", "SELECT CURRENT_DATE", "SELECT UTC_DATE()"),
        (
            "mariadb",
            "SELECT CURRENT_TIMESTAMP",
            "SELECT UTC_TIMESTAMP()",
        ),
    ] {
        let t = unisql::translate(sql, "sqlite", target, &all).expect(sql);
        assert_eq!(t.sql, want, "{target}: {sql}");
    }
}
