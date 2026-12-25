// SPDX-License-Identifier: MIT OR Apache-2.0
//! The MySQL and MariaDB half of "fail (never skip) if an engine is unreachable"
//! (`engine_unreachable_fails.rs` holds the PostgreSQL half). `Engines::open_mysql` connects
//! PostgreSQL first, so where PostgreSQL is also down the error names PostgreSQL; where it is up (CI)
//! the error names MySQL/MariaDB. Both are `cannot reach ...`, and both are errors, never an
//! `Ok`. This file has one test, so the environment change cannot reach another test in its process.

use unisql_differential::Engines;

#[test]
fn an_unreachable_mysql_or_mariadb_is_an_error_not_a_skip() {
    // SAFETY: the only test in this process; nothing else reads or writes the environment.
    unsafe {
        std::env::set_var(
            "UNISQL_MYSQL_URL",
            "mysql://root:unisql@127.0.0.1:1/uni?tcp_connect_timeout_ms=2000",
        );
        std::env::set_var(
            "UNISQL_MARIADB_URL",
            "mysql://root:unisql@127.0.0.1:1/uni?tcp_connect_timeout_ms=2000",
        );
    }
    for maria in [false, true] {
        match Engines::open_mysql("", "", maria) {
            Ok(_) => panic!("opened an engine at a closed port (maria={maria})"),
            Err(m) => assert!(
                m.contains("cannot reach"),
                "maria={maria}: unexpected error: {m}"
            ),
        }
    }
}
