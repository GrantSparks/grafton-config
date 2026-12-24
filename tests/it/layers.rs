//! Files, their order, and run modes.

use std::{collections::BTreeMap, error::Error as _, fs};

use grafton_config::{Error, Loader};
use serde::Deserialize;

use crate::support::{Files, files, message};

fn values(loader: &Loader) -> BTreeMap<String, String> {
    loader.load().unwrap().extract().unwrap()
}

fn all_layers() -> Files {
    files(&[
        (
            "default.toml",
            "a = 'default'\nb = 'default'\nc = 'default'\nd = 'default'",
        ),
        ("dev.toml", "b = 'dev'\nc = 'dev'\nd = 'dev'"),
        ("local.toml", "c = 'local'\nd = 'local'"),
    ])
}

#[test]
fn later_layers_win() {
    let files = all_layers();
    let values = values(
        &files
            .loader()
            .env_prefix("APP")
            .env([("RUN_MODE", "dev"), ("APP_D", "env")]),
    );
    assert_eq!(
        [&values["a"], &values["b"], &values["c"], &values["d"]],
        ["default", "dev", "local", "env"]
    );
}

#[test]
fn tables_combine_and_other_values_are_replaced() {
    #[derive(Debug, Deserialize, PartialEq)]
    struct Server {
        host: String,
        port: u16,
        tags: Vec<String>,
    }
    let files = files(&[
        (
            "default.toml",
            "[server]\nhost = 'a'\nport = 1\ntags = ['x', 'y']",
        ),
        ("local.toml", "[server]\nport = 2\ntags = ['z']"),
    ]);
    let server: Server = files.loader().load().unwrap().extract_at("server").unwrap();
    assert_eq!(
        server,
        Server {
            host: "a".into(),
            port: 2,
            tags: vec!["z".into()]
        }
    );
}

#[test]
fn default_toml_is_required() {
    let error = files(&[("local.toml", "")]).loader().load().unwrap_err();
    assert!(
        matches!(&error, Error::MissingDefault { path } if path.ends_with("default.toml")),
        "{error}"
    );
}

#[test]
fn a_selected_run_mode_needs_its_file() {
    let files = all_layers();
    for (loader, origin) in [
        (
            files.loader().env([("RUN_MODE", "prdo")]),
            "environment variable RUN_MODE",
        ),
        (files.loader().run_mode("prdo"), "Loader::run_mode"),
        (
            files.loader().set("run_mode", "prdo", "flag --mode"),
            "flag --mode",
        ),
    ] {
        let error = loader.load().unwrap_err().to_string();
        assert!(
            error.starts_with(&format!("run mode `prdo`, set by {origin}, needs ")),
            "{error}"
        );
    }
}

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
        let values = values(&loader);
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
fn later_files_cannot_set_the_run_mode() {
    let files = files(&[
        ("default.toml", "run_mode = 'dev'"),
        ("dev.toml", ""),
        ("local.toml", "\nrun_mode = 'prod'"),
    ]);
    let error = message(files.loader().load());
    assert_eq!(
        error,
        "local.toml:2:12: `run_mode` belongs in default.toml, because it decides which files are read"
    );
}

#[test]
fn unusable_run_modes_are_rejected() {
    for mode in ["", "default", "local", "Local", "../secrets", "a.b", "[1]"] {
        let result = all_layers().loader().env([("RUN_MODE", mode)]).load();
        assert!(
            matches!(result, Err(Error::InvalidRunMode { .. })),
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
    let error = message(
        files(&[("default.toml", "\u{feff}a = = 1")])
            .loader()
            .load(),
    );
    assert!(error.starts_with("default.toml:1:5: "), "{error}");
}

#[test]
fn a_key_cannot_hold_a_reference() {
    let error = message(
        files(&[("default.toml", "a = 1\n[servers.'${a}']")])
            .loader()
            .load(),
    );
    assert_eq!(
        error,
        "default.toml:2:10: a reference works in a value, not in a key"
    );
    let files = files(&[("default.toml", "'$${a}' = 'text'")]);
    assert_eq!(values(&files.loader())["${a}"], "text");
}

#[test]
fn numbers_must_fit() {
    for number in ["18446744073709551616", "-9223372036854775809", "1e400"] {
        let error = message(
            files(&[("default.toml", &format!("x = {number}"))])
                .loader()
                .load(),
        );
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
        let error = message(files(&[("default.toml", config)]).loader().load());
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
        files(&[("default.toml", &config)]).loader().load()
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
