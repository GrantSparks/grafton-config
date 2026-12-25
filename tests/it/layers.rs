//! Files, their order, and run modes.

use std::{collections::BTreeMap, error::Error as _, fs};

use grafton_config::Error;
use serde::Deserialize;

use crate::support::{files, load, message};

#[test]
fn the_run_mode_is_chosen_in_order() {
    let files = files(&[
        ("default.toml", "run_mode = 'dev'\nfile = 'default'"),
        ("dev.toml", "file = 'dev'"),
        ("prod.toml", "file = 'prod'"),
        ("test.toml", "file = 'test'"),
    ]);
    let variable = files.loader().env([("RUN_MODE", "prod")]);
    let own_name = files.loader().env_var("APP_MODE", "run_mode");
    for (loader, mode) in [
        (files.loader(), "dev"),
        (variable.clone(), "prod"),
        (variable.run_mode("test"), "test"),
        // Only the variable that is tied to the key counts.
        (
            own_name
                .clone()
                .env([("APP_MODE", "test"), ("RUN_MODE", "prod")]),
            "test",
        ),
        (own_name.env([("RUN_MODE", "prod")]), "dev"),
        (
            files
                .loader()
                .env_prefix("APP")
                .env([("APP_RUN_MODE", "test")]),
            "test",
        ),
    ] {
        let values: BTreeMap<String, String> = loader.load().unwrap().extract().unwrap();
        assert_eq!([&values["run_mode"], &values["file"]], [mode, mode]);
    }
}

#[test]
fn the_run_mode_can_be_typed_and_referenced() {
    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(rename_all = "lowercase")]
    enum Mode {
        Dev,
        Prod,
    }
    #[derive(Debug, Deserialize, PartialEq)]
    struct App {
        run_mode: Mode,
        log_dir: String,
    }
    let files = files(&[
        ("default.toml", "log_dir = 'logs/${run_mode}'"),
        ("prod.toml", ""),
    ]);
    let app: App = files
        .loader()
        .run_mode("prod")
        .load()
        .unwrap()
        .extract()
        .unwrap();
    assert_eq!(
        app,
        App {
            run_mode: Mode::Prod,
            log_dir: "logs/prod".into()
        }
    );
}

#[test]
fn unusable_run_modes_are_rejected() {
    let files = files(&[("default.toml", "")]);
    for mode in ["", "default", "local", "Local", "../secrets", "a.b", "[1]"] {
        let result = files.loader().env([("RUN_MODE", mode)]).load();
        assert_eq!(
            message(result),
            "environment variable RUN_MODE: a run mode has only ASCII letters, digits, `-` and `_`, and is not `default` or `local`",
            "{mode:?}"
        );
    }
}

#[test]
fn unreadable_files_are_errors() {
    let files = files(&[("default.toml", "")]);
    fs::create_dir(files.path().join("local.toml")).unwrap();
    let error = files.loader().load().unwrap_err();
    assert!(
        matches!(error, Error::Read { .. }) && error.source().is_some(),
        "{error}"
    );
}

#[test]
fn a_byte_order_mark_is_not_a_column() {
    let error = message(load("\u{feff}a = = 1"));
    assert!(error.starts_with("default.toml:1:5: "), "{error}");
}

#[test]
fn a_key_cannot_hold_a_reference() {
    let error = message(load("a = 1\n[servers.'${a}']"));
    assert_eq!(
        error,
        "default.toml:2:10: a reference works in a value, not in a key"
    );
    let config = load("'$${a}' = 'text'").unwrap();
    assert_eq!(config.extract_at::<String>("'${a}'").unwrap(), "text");
}

#[test]
fn numbers_must_fit() {
    for number in ["18446744073709551616", "-9223372036854775809", "1e400"] {
        let error = message(load(&format!("x = {number}")));
        assert_eq!(error, "default.toml:1:5: number is out of range");
    }
}

#[test]
fn columns_count_characters() {
    for (config, position) in [
        ("a = 1\nb = = 2", "2:5"),
        ("'é' = 1\n'ü' = = 2", "2:7"),
        ("x = ['é', 'ü', '${']", "1:16"),
        // At the end of the file.
        ("a = 1\nb =", "2:4"),
    ] {
        let error = message(load(config));
        assert!(
            error.starts_with(&format!("default.toml:{position}: ")),
            "{error}"
        );
    }
}

#[test]
fn nesting_has_a_limit() {
    let header = vec!["a"; 60].join(".");
    let file = |arrays: usize| {
        let config = format!(
            "[{header}]\nb = {}{}",
            "[".repeat(arrays),
            "]".repeat(arrays)
        );
        load(&config)
    };
    file(40).unwrap();
    assert_eq!(
        message(file(41)),
        "default.toml:2:45: too many tables and arrays inside each other"
    );
    let key = |keys: usize| {
        let key = vec!["a"; keys].join(".");
        files(&[("default.toml", "")])
            .loader()
            .set(key, "1", "flag")
            .load()
    };
    key(100).unwrap();
    assert!(message(key(101)).ends_with(".a` is inside too many tables"));
}
