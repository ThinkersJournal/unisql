// SPDX-License-Identifier: MIT OR Apache-2.0
//! A MySQL or MariaDB statement translated to the same dialect keeps its optimizer hints and priorities (the
//! same dialect in and out is the identity); to any other dialect they are left out only behind
//! `optimizer_hint_dropped`.

use unisql::{Allowance, Options, translate};

/// (name, statement, what the same dialect returns)
const KEPT: &[(&str, &str, &str)] = &[
    (
        "use_index",
        "SELECT a FROM t USE INDEX (i)",
        "SELECT `a` FROM `t` USE INDEX (`i`)",
    ),
    (
        "force_index",
        "SELECT a FROM t FORCE INDEX (i)",
        "SELECT `a` FROM `t` FORCE INDEX (`i`)",
    ),
    (
        "ignore_index",
        "SELECT a FROM t IGNORE INDEX (i)",
        "SELECT `a` FROM `t` IGNORE INDEX (`i`)",
    ),
    (
        "straight_join_operator",
        "SELECT u.id FROM u STRAIGHT_JOIN o ON o.x = u.id",
        "SELECT `u`.`id` FROM `u` STRAIGHT_JOIN `o` ON `o`.`x` = `u`.`id`",
    ),
    (
        "select_straight_join",
        "SELECT STRAIGHT_JOIN a FROM t",
        "SELECT STRAIGHT_JOIN `a` FROM `t`",
    ),
    (
        "select_sql_no_cache",
        "SELECT SQL_NO_CACHE a FROM t",
        "SELECT SQL_NO_CACHE `a` FROM `t`",
    ),
    (
        "update_low_priority",
        "UPDATE LOW_PRIORITY t SET a = 1",
        "UPDATE LOW_PRIORITY `t` SET `a` = 1",
    ),
    (
        "insert_high_priority",
        "INSERT HIGH_PRIORITY INTO t (a) VALUES (1)",
        "INSERT HIGH_PRIORITY INTO `t` (`a`) VALUES (1)",
    ),
    // forms the same code reads: every modifier together, a DELETE priority, hints side by side
    (
        "select_modifiers_together",
        "SELECT HIGH_PRIORITY SQL_SMALL_RESULT SQL_BIG_RESULT SQL_BUFFER_RESULT SQL_NO_CACHE a FROM t",
        "SELECT HIGH_PRIORITY SQL_SMALL_RESULT SQL_BIG_RESULT SQL_BUFFER_RESULT SQL_NO_CACHE `a` FROM `t`",
    ),
    (
        "delete_quick",
        "DELETE QUICK FROM t WHERE a = 1",
        "DELETE QUICK FROM `t` WHERE `a` = 1",
    ),
    (
        "two_index_hints",
        "SELECT a FROM t USE INDEX (i) IGNORE INDEX (j, k)",
        "SELECT `a` FROM `t` USE INDEX (`i`) IGNORE INDEX (`j`, `k`)",
    ),
];

fn check(dialect: &str) {
    let mut failures = Vec::new();
    for (name, sql, want) in KEPT {
        match translate(sql, dialect, dialect, &Options::default()) {
            Ok(t) => {
                if t.sql != *want {
                    failures.push(format!("{name}: want `{want}`, got `{}`", t.sql));
                }
                let report = format!("{:?}", t.report);
                if report.contains("OptimizerHintDropped") {
                    failures.push(format!(
                        "{name}: the report says a hint was left out: {report}"
                    ));
                }
            }
            Err(e) => failures.push(format!("{name}: {e:?}")),
        }
    }
    // Every case is tried, so a break names each construct it breaks, not only the first.
    assert!(failures.is_empty(), "{dialect}:\n{}", failures.join("\n"));
}

#[test]
fn mysql_to_mysql_keeps_index_hints() {
    check_only(
        &[
            "use_index",
            "force_index",
            "ignore_index",
            "two_index_hints",
        ],
        "mysql",
    );
}

#[test]
fn mysql_to_mysql_keeps_straight_join() {
    check_only(&["straight_join_operator", "select_straight_join"], "mysql");
}

#[test]
fn mysql_to_mysql_keeps_select_modifiers() {
    check_only(
        &["select_sql_no_cache", "select_modifiers_together"],
        "mysql",
    );
}

#[test]
fn mysql_to_mysql_keeps_data_change_priorities() {
    check_only(
        &[
            "update_low_priority",
            "insert_high_priority",
            "delete_quick",
        ],
        "mysql",
    );
}

#[test]
fn mariadb_to_mariadb_keeps_every_hint_too() {
    check("mariadb");
}

fn check_only(names: &[&str], dialect: &str) {
    let mut failures = Vec::new();
    for (name, sql, want) in KEPT.iter().filter(|(n, _, _)| names.contains(n)) {
        match translate(sql, dialect, dialect, &Options::default()) {
            Ok(t) => {
                if t.sql != *want {
                    failures.push(format!("{name}: want `{want}`, got `{}`", t.sql));
                }
                let report = format!("{:?}", t.report);
                if report.contains("OptimizerHintDropped") {
                    failures.push(format!(
                        "{name}: the report says a hint was left out: {report}"
                    ));
                }
            }
            Err(e) => failures.push(format!("{name}: {e:?}")),
        }
    }
    assert!(failures.is_empty(), "{dialect}:\n{}", failures.join("\n"));
}

#[test]
fn another_dialect_still_needs_the_allowance_and_leaves_the_hint_out() {
    let mut failures = Vec::new();
    for (name, sql, _) in KEPT {
        for target in ["postgres", "sqlite"] {
            match translate(sql, "mysql", target, &Options::default()) {
                Err(_) => {}
                Ok(t) => failures.push(format!(
                    "{name} -> {target}: translated without the allowance: {}",
                    t.sql
                )),
            }
            let allowed = Options::default()
                .with(Allowance::OptimizerHintDropped)
                .with(Allowance::TextCollation);
            match translate(sql, "mysql", target, &allowed) {
                Ok(t) => {
                    for word in [
                        "INDEX",
                        "STRAIGHT_JOIN",
                        "SQL_NO_CACHE",
                        "PRIORITY",
                        "QUICK",
                        "SQL_SMALL_RESULT",
                    ] {
                        if t.sql.contains(word) {
                            failures.push(format!(
                                "{name} -> {target}: the hint `{word}` is in `{}`",
                                t.sql
                            ));
                        }
                    }
                }
                Err(e) => failures.push(format!("{name} -> {target} with the allowance: {e:?}")),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
