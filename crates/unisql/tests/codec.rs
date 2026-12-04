// SPDX-License-Identifier: MIT OR Apache-2.0
//! Declared column codecs fail closed: no text for a statement that touches a coded table.

use unisql::{Codec, Error, Options, translate};

fn opts() -> Options {
    Options::default().with_codec("tok", "expires_at", Codec::EpochSeconds)
}

#[test]
fn every_position_of_a_coded_table_is_refused() {
    for sql in [
        "SELECT id FROM tok",
        "SELECT id FROM public.TOK",
        "SELECT 1 FROM u WHERE EXISTS (SELECT 1 FROM tok)",
        "SELECT (SELECT max(expires_at) FROM tok) FROM u",
        "SELECT 1 FROM u WHERE u.id IN (SELECT id FROM tok)",
        "SELECT 1 FROM u JOIN tok ON tok.id = u.id",
        "SELECT coalesce((SELECT id FROM tok), 0)",
        "SELECT id FROM u UNION SELECT id FROM tok",
        "SELECT id FROM u ORDER BY (SELECT id FROM tok)",
        "WITH x AS (SELECT id FROM tok) SELECT id FROM x",
        "SELECT CASE WHEN id = (SELECT id FROM tok) THEN 1 END FROM u",
        "INSERT INTO tok (id, expires_at) VALUES (1, $1)",
        "INSERT INTO u (id) SELECT id FROM tok",
        "UPDATE tok SET id = 2",
        "UPDATE u SET id = (SELECT id FROM tok)",
        "DELETE FROM tok",
        "DELETE FROM u WHERE id IN (SELECT id FROM tok)",
    ] {
        match translate(sql, "postgres", "sqlite", &opts()) {
            Err(Error::Untranslatable(u)) => {
                assert_eq!(u.construct, "codec.epoch_seconds", "{sql}")
            }
            other => panic!("{sql}: expected a codec refusal, got {other:?}"),
        }
    }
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
fn json_codec_names_its_own_leaf() {
    let o = Options::default().with_codec("docs", "data", Codec::JsonText);
    match translate("SELECT id FROM docs", "postgres", "mysql", &o) {
        Err(Error::Untranslatable(u)) => assert_eq!(u.construct, "codec.json_text"),
        other => panic!("expected a codec refusal, got {other:?}"),
    }
}
