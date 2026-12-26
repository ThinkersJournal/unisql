// SPDX-License-Identifier: MIT OR Apache-2.0
//! The README says the differential tests "fail (never skip) if one [engine] is unreachable".
//! This holds the PostgreSQL half: with the connection string pointing at a closed port,
//! `Engines::open` returns an error naming the engine, and the suites turn that error into a panic
//! (`prepare_check.rs`: "ENGINE UNAVAILABLE (test must not be skipped)"). This file has one test,
//! so the environment change cannot reach another test in its process.

use unisql_differential::Engines;

#[test]
fn an_unreachable_postgres_is_an_error_not_a_skip() {
    // SAFETY: the only test in this process; nothing else reads or writes the environment.
    unsafe {
        std::env::set_var(
            "UNISQL_PG_URL",
            "host=127.0.0.1 port=1 user=postgres password=unisql connect_timeout=2",
        );
    }
    match Engines::open("", "") {
        Ok(_) => panic!("opened an engine at a closed port"),
        Err(m) => assert!(
            m.contains("cannot reach PostgreSQL"),
            "unexpected error: {m}"
        ),
    }
}
