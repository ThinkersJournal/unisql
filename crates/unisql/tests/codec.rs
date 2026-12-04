// SPDX-License-Identifier: MIT OR Apache-2.0
//! Declared column codecs fail closed: no text for a statement that touches a coded table.

use unisql::{Codec, Error, Options, ParamBinding, translate};

fn opts() -> Options {
    Options::default().with_codec("tok", "expires_at", Codec::EpochSeconds)
}

/// The targets with verified codec positions.
const TARGETS: [&str; 3] = ["sqlite", "mysql", "mariadb"];

#[test]
fn every_position_of_a_coded_table_is_refused() {
    for sql in [
        "SELECT * FROM tok",
        "SELECT max(expires_at) FROM tok",
        "SELECT id, expires_at + 1 FROM tok",
        "SELECT count(*) FROM tok",
        "SELECT DISTINCT id FROM tok",
        "SELECT id FROM tok AS t",
        "SELECT id FROM tok ORDER BY id",
        "SELECT id FROM tok LIMIT 1",
        "SELECT id FROM tok GROUP BY id",
        "SELECT id FROM tok FOR UPDATE",
        "SELECT id FROM tok WHERE expires_at < now()",
        "SELECT id FROM tok WHERE expires_at >= now()",
        "SELECT id FROM tok WHERE id > now()",
        "SELECT 1 FROM u WHERE EXISTS (SELECT 1 FROM tok)",
        "SELECT (SELECT max(expires_at) FROM tok) FROM u",
        "SELECT 1 FROM u WHERE u.id IN (SELECT id FROM tok)",
        "SELECT 1 FROM u JOIN tok ON tok.id = u.id",
        "SELECT coalesce((SELECT id FROM tok), 0)",
        "SELECT id FROM u UNION SELECT id FROM tok",
        "SELECT id FROM u ORDER BY (SELECT id FROM tok)",
        "WITH x AS (SELECT id FROM tok) SELECT id FROM x",
        "SELECT CASE WHEN id = (SELECT id FROM tok) THEN 1 END FROM u",
        "INSERT INTO tok (id, expires_at) VALUES (1, now())",
        "INSERT INTO tok (id, expires_at) VALUES (1, '2099-01-01')",
        "INSERT INTO tok (id, expires_at) VALUES ($1, $1)",
        "INSERT INTO tok (id, expires_at) VALUES ((SELECT max(id) FROM tok), $1)",
        "INSERT INTO tok (id, expires_at) VALUES (1, $1) RETURNING id",
        "INSERT INTO tok (id, expires_at) VALUES (1, $1) ON CONFLICT DO NOTHING",
        "INSERT INTO tok VALUES (1, $1)",
        "INSERT INTO tok (id, expires_at) SELECT id, $1 FROM u",
        "INSERT INTO u (id) SELECT id FROM tok",
        "UPDATE tok SET expires_at = now()",
        "UPDATE tok SET expires_at = '2099-01-01'",
        "UPDATE tok SET expires_at = now() WHERE expires_at > now()",
        "DELETE FROM tok WHERE expires_at < '2000-01-01'",
        "DELETE FROM tok WHERE $1 > expires_at",
        "DELETE FROM tok WHERE expires_at = $1 AND id = $1",
        "DELETE FROM tok WHERE expires_at < $1 RETURNING id",
        "UPDATE tok SET expires_at = $1 WHERE id = $1",
        "UPDATE tok SET id = 2 WHERE id IN (SELECT id FROM u)",
        "UPDATE tok SET expires_at = $1 RETURNING id",
        "UPDATE tok SET expires_at = $1 FROM u WHERE tok.id = u.id",
        "UPDATE tok AS t SET expires_at = $1",
        "UPDATE u SET id = (SELECT id FROM tok)",
        "DELETE FROM u WHERE id IN (SELECT id FROM tok)",
    ] {
        for target in TARGETS {
            match translate(sql, "postgres", target, &opts()) {
                Err(Error::Untranslatable(u)) => {
                    assert_eq!(u.construct, "codec.epoch_seconds", "{target}: {sql}")
                }
                other => panic!("{target}: {sql}: expected a codec refusal, got {other:?}"),
            }
        }
    }
}

#[test]
fn an_inserted_parameter_is_reported_as_epoch_seconds() {
    let sql = "INSERT INTO tok (id, Expires_At) VALUES ($1, $2), (7, NULL)";
    let t = translate(sql, "postgres", "sqlite", &opts()).unwrap();
    assert_eq!(
        t.param_bindings,
        [ParamBinding::Scalar, ParamBinding::EpochSeconds]
    );
    for target in TARGETS {
        let t = translate(sql, "postgres", target, &opts()).unwrap();
        assert_eq!(t.param_bindings[1], ParamBinding::EpochSeconds, "{target}");
    }
    // Only PostgreSQL text is a verified source.
    let sql = "DELETE FROM tok WHERE expires_at = ?";
    assert!(translate(sql, "mysql", "sqlite", &opts()).is_err());
}

#[test]
fn an_updated_parameter_is_reported_as_epoch_seconds() {
    let sql = "UPDATE tok SET Expires_At = $1 WHERE id = $2 AND id > 0";
    let t = translate(sql, "postgres", "sqlite", &opts()).unwrap();
    assert_eq!(
        t.param_bindings,
        [ParamBinding::EpochSeconds, ParamBinding::Scalar]
    );
    let mut all = opts();
    all.allow = unisql::Allowance::ALL.iter().copied().collect();
    let t = translate(sql, "postgres", "mysql", &all).unwrap();
    assert_eq!(t.param_bindings[0], ParamBinding::EpochSeconds);
}

#[test]
fn a_compared_parameter_is_reported_as_epoch_seconds() {
    let sql = "DELETE FROM tok WHERE expires_at < $1 AND id > $2";
    // Without a schema an ordered comparison needs this allowance, codec or not.
    let mut o = opts();
    o.allow.insert(unisql::Allowance::TextCollation);
    let t = translate(sql, "postgres", "sqlite", &o).unwrap();
    assert_eq!(
        t.param_bindings,
        [ParamBinding::EpochSeconds, ParamBinding::Scalar]
    );
    assert!(translate(sql, "postgres", "mysql", &o).is_ok());
}

#[test]
fn a_selected_rows_parameter_is_reported_as_epoch_seconds() {
    let sql = "SELECT id FROM tok WHERE expires_at = $1 AND id = $2";
    let t = translate(sql, "postgres", "sqlite", &opts()).unwrap();
    assert_eq!(
        t.param_bindings,
        [ParamBinding::EpochSeconds, ParamBinding::Scalar]
    );
    let mut all = opts();
    all.allow = unisql::Allowance::ALL.iter().copied().collect();
    let t = translate(sql, "postgres", "mariadb", &all).unwrap();
    assert_eq!(t.param_bindings[0], ParamBinding::EpochSeconds);
}

#[test]
fn now_compared_with_a_coded_column_needs_its_allowance() {
    let sql = "SELECT id FROM tok WHERE expires_at > now()";
    let mut o = opts();
    o.allow.insert(unisql::Allowance::TextCollation);
    o.allow.insert(unisql::Allowance::NowAsText);
    assert!(translate(sql, "postgres", "sqlite", &o).is_err());
    o.allow.insert(unisql::Allowance::EpochNowIsStatementStart);
    let t = translate(sql, "postgres", "sqlite", &o).unwrap();
    assert!(t.sql.contains("unixepoch()"), "{}", t.sql);
    for target in ["mysql", "mariadb"] {
        let t = translate(sql, "postgres", target, &o).unwrap();
        assert!(t.sql.contains("UNIX_TIMESTAMP()"), "{}", t.sql);
    }
}

#[test]
fn a_selected_coded_column_is_reported_for_decoding() {
    let sql = "SELECT id, Expires_At AS at, expires_at FROM tok";
    let t = translate(sql, "postgres", "sqlite", &opts()).unwrap();
    assert_eq!(t.epoch_columns, [1, 2]);
    let t = translate(sql, "postgres", "mysql", &opts()).unwrap();
    assert_eq!(t.epoch_columns, [1, 2]);
}

#[test]
fn other_tables_and_the_source_dialect_are_unaffected() {
    translate("SELECT id FROM u", "postgres", "sqlite", &opts()).unwrap();
    translate("SELECT id FROM tok", "postgres", "postgres", &opts()).unwrap();
    // The control: without the declaration the same statement translates.
    translate(
        "SELECT id FROM tok",
        "postgres",
        "sqlite",
        &Options::default(),
    )
    .unwrap();
}

#[test]
fn a_json_column_is_written_and_selected_but_never_compared() {
    let o = Options::default().with_codec("docs", "data", Codec::JsonText);
    for target in TARGETS {
        let sql = "INSERT INTO docs (id, data) VALUES ($1, $2)";
        let t = translate(sql, "postgres", target, &o).unwrap();
        assert_eq!(t.param_bindings[1], ParamBinding::JsonText, "{target}");
        let t = translate("SELECT id, data FROM docs", "postgres", target, &o).unwrap();
        assert_eq!(t.json_columns, [1], "{target}");
        for refused in [
            "SELECT id FROM docs WHERE data = $1",
            "DELETE FROM docs WHERE data <> $1",
            "UPDATE docs SET data = $1 WHERE data = $1",
            "INSERT INTO docs (id, data) VALUES ($1, '{}')",
            "UPDATE docs SET data = $1, id = $1",
        ] {
            assert!(
                translate(refused, "postgres", target, &o).is_err(),
                "{target}: {refused}"
            );
        }
    }
    // One parameter cannot carry both codecs.
    let both = o.with_codec("docs", "at", Codec::EpochSeconds);
    let sql = "UPDATE docs SET data = $1, at = $1";
    assert!(translate(sql, "postgres", "sqlite", &both).is_err());
}

#[test]
fn json_codec_names_its_own_leaf() {
    let o = Options::default().with_codec("docs", "data", Codec::JsonText);
    match translate("SELECT max(data) FROM docs", "postgres", "mysql", &o) {
        Err(Error::Untranslatable(u)) => assert_eq!(u.construct, "codec.json_text"),
        other => panic!("expected a codec refusal, got {other:?}"),
    }
}
