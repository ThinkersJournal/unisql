// SPDX-License-Identifier: MIT OR Apache-2.0
//! `avg()` is double precision on every target but PostgreSQL, so none may report it Exact.

use unisql::{Options, Tier, translate};

#[test]
fn avg_is_not_reported_exact() {
    for target in ["sqlite", "mysql", "mariadb"] {
        let out = translate(
            "SELECT avg(a) FROM t",
            "postgres",
            target,
            &Options::default(),
        )
        .expect(target);
        assert_eq!(
            out.report.tier_of("fn:avg"),
            Some(Tier::Emulated),
            "{target}"
        );
    }
}
