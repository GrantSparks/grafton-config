//! Overrides from environment variables.

use std::{collections::HashMap, ffi::OsString};

use grafton_config::{Error, Loader};
use serde::Deserialize;
use toml::{Table, value::Datetime};

use crate::support::files;

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct App {
    server: Server,
    password: String,
    level: Option<Level>,
    summary: String,
}

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct Server {
    port: u16,
    debug: bool,
    ratio: Option<f64>,
    ips: Vec<String>,
    limits: HashMap<u8, u32>,
}

#[derive(Debug, Deserialize, PartialEq)]
enum Level {
    Debug,
}

const DEFAULT: &str =
    "summary = '${server.port} ${server.ips.0}'\n[server]\nport = 1\nips = ['file']";

fn load<K: Into<OsString>, V: Into<OsString>>(
    variables: impl IntoIterator<Item = (K, V)>,
) -> Result<App, Error> {
    files(&[("default.toml", DEFAULT)])
        .loader()
        .env_prefix("APP")
        .env(variables)
        .load()?
        .extract()
}

#[test]
fn a_variable_takes_the_type_of_its_field() {
    let app = load([
        ("APP_SERVER__PORT", "8080"),
        ("APP_SERVER__DEBUG", "true"),
        ("APP_SERVER__RATIO", "0.5"),
        ("APP_SERVER__IPS", r#"["10.0.0.1", "10.0.0.2"]"#),
        ("APP_SERVER__LIMITS", "{ 1 = 10 }"),
        ("APP_LEVEL", "Debug"),
    ])
    .unwrap();
    let server = Server {
        port: 8080,
        debug: true,
        ratio: Some(0.5),
        ips: vec!["10.0.0.1".into(), "10.0.0.2".into()],
        limits: HashMap::from([(1, 10)]),
    };
    assert_eq!(
        app,
        App {
            server,
            password: String::new(),
            level: Some(Level::Debug),
            summary: "8080 10.0.0.1".into()
        }
    );
}

#[test]
fn a_table_combines_and_an_array_item_can_be_set() {
    let app = load([
        ("APP_SERVER", "{ port = 2, debug = true }"),
        ("APP_SERVER__IPS__0", "10.0.0.1"),
    ])
    .unwrap();
    assert_eq!((app.server.port, app.server.debug), (2, true));
    assert_eq!(app.server.ips, ["10.0.0.1"]);
}

#[test]
fn a_variable_can_hold_a_variant_or_a_date() {
    #[derive(Debug, Deserialize, PartialEq)]
    enum Store {
        Memory,
        #[serde(rename = "5")]
        Five,
        Size(u64),
        Pair(u8, u8),
    }
    let store = |text: &str| -> Result<Store, Error> {
        files(&[("default.toml", "")])
            .loader()
            .env_prefix("APP_")
            .env([("APP_STORE", text)])
            .load()?
            .extract_at("store")
    };
    assert_eq!(store("Memory").unwrap(), Store::Memory);
    assert_eq!(store("5").unwrap(), Store::Five);
    assert_eq!(store("{ Size = 9 }").unwrap(), Store::Size(9));
    assert!(store("[9]").is_err());

    let config = files(&[("default.toml", "")])
        .loader()
        .env_prefix("APP")
        .env([
            ("APP_AT", "2024-01-02"),
            ("APP_BAD", "hunter2"),
            ("APP_RANGE", "[1, 2, 3]"),
        ])
        .load()
        .unwrap();
    assert_eq!(
        config
            .extract_at::<(u8, u8)>("range")
            .unwrap_err()
            .to_string(),
        "environment variable APP_RANGE: `range`: expected a tuple of size 2, found an array of length 3"
    );
    let at: Datetime = config.extract_at("at").unwrap();
    assert_eq!(at.to_string(), "2024-01-02");
    assert_eq!(
        config
            .extract_at::<Datetime>("bad")
            .unwrap_err()
            .to_string(),
        "environment variable APP_BAD: `bad`: expected a TOML datetime, found a string"
    );
}

#[test]
fn text_is_kept_exactly() {
    for secret in ["12345", "007", "true", "[ab]", "a${b}$${c}", " padded ", ""] {
        assert_eq!(load([("APP_PASSWORD", secret)]).unwrap().password, secret);
    }
}

#[test]
fn mistakes_name_the_variable() {
    let known = "expected one of `port`, `debug`, `ratio`, `ips`, `limits`";
    for (variables, expected) in [
        (
            vec![("APP_SERVER__PORT", "hunter2")],
            "APP_SERVER__PORT: `server.port`: expected u16, found a string",
        ),
        (
            vec![("APP_SERVER__PORT", "70000")],
            "APP_SERVER__PORT: `server.port`: expected u16, found an integer that does not fit",
        ),
        (
            vec![("APP_LEVEL", "hunter2")],
            "APP_LEVEL: `level`: expected one of `Debug`",
        ),
        (
            vec![("APP_SERVER__IPS", "hunter2")],
            "APP_SERVER__IPS: expected a TOML array such as [\"a\", \"b\"] or table such as { a = 1 }",
        ),
        (
            vec![("APP_SERVER__LIMITS", "hunter2")],
            "APP_SERVER__LIMITS: `server.limits`: expected a TOML array such as [\"a\", \"b\"] or table such as { a = 1 }",
        ),
        (
            vec![("APP_SERVER__PROT", "1")],
            &format!("APP_SERVER__PROT: `server.prot`: unknown field `prot`, {known}"),
        ),
        (
            vec![("APP_SERVER", "x"), ("APP_SERVER__PORT", "1")],
            "APP_SERVER__PORT: sets a key inside a value that is not a table",
        ),
        (
            vec![("APP_SUMMARY__X", "1")],
            "APP_SUMMARY__X: sets a key inside a value that is not a table",
        ),
        (
            vec![("APP_SERVER__IPS__1", "x")],
            "APP_SERVER__IPS__1: sets an item that the array does not have",
        ),
        (
            vec![("APP_PASSWORD", "x"), ("APP_password", "y")],
            "APP_password: sets the same value as environment variable APP_PASSWORD",
        ),
        (
            vec![("APP_SERVER____PORT", "1")],
            "APP_SERVER____PORT: has an empty key; separate keys with exactly two underscores",
        ),
        (
            vec![("APP_RUN_MODE", "x")],
            "APP_RUN_MODE: `run_mode` can only be set in default.toml or by RUN_MODE",
        ),
    ] {
        assert_eq!(
            load(variables).unwrap_err().to_string(),
            format!("environment variable {expected}")
        );
    }
}

#[test]
fn other_variables_are_ignored() {
    let app = load([("PATH", "/bin"), ("APPLE", "1"), ("WEBSITE_PORT", "9")]).unwrap();
    assert_eq!(app.server.port, 1);
}

#[cfg(unix)]
#[test]
fn only_our_variables_must_be_utf8() {
    use std::os::unix::ffi::OsStringExt as _;

    let bad = |prefix: &str| OsString::from_vec([prefix.as_bytes(), &[0xff]].concat());
    assert!(load([(bad(""), bad(""))]).is_ok());
    for variable in [(bad("APP_"), "x".into()), ("APP_PASSWORD".into(), bad(""))] {
        assert!(matches!(load([variable]), Err(Error::Syntax { .. })));
    }
}

#[test]
fn a_variable_can_have_any_name() {
    let app = |variables: &[(&'static str, &'static str)]| {
        files(&[("default.toml", DEFAULT)])
            .loader()
            .env_var("LEGACY_PORT", "server.port")
            .env_var("PORT", "server.port")
            .env_var("DB_PASS", "password")
            .env(variables.iter().copied())
            .load()
            .and_then(|config| config.extract::<App>())
    };
    assert_eq!(app(&[("DB_PASS", "12345")]).unwrap().password, "12345");
    assert_eq!(app(&[("PORT", "2")]).unwrap().server.port, 2);
    // The name listed first wins, whatever the other one says.
    assert_eq!(
        app(&[("PORT", "x"), ("LEGACY_PORT", "3")])
            .unwrap()
            .server
            .port,
        3
    );
    assert_eq!(
        app(&[("APP_SERVER__PORT", "4"), ("OTHER", "x")])
            .unwrap()
            .server
            .port,
        1
    );
    assert_eq!(
        app(&[("PORT", "hunter2")]).unwrap_err().to_string(),
        "environment variable PORT: `server.port`: expected u16, found a string"
    );
    // A blank variable is a value, not the absence of one.
    assert_eq!(app(&[("DB_PASS", "")]).unwrap().password, "");
    assert!(app(&[("PORT", "")]).is_err());
}

#[test]
fn the_program_has_the_last_word() {
    let load = |port: &str| {
        files(&[("default.toml", DEFAULT)])
            .loader()
            .env_prefix("APP")
            .env([("APP_SERVER__PORT", "2")])
            .set("server.port", port, "flag --port")
            .load()
            .and_then(|config| config.extract::<App>())
    };
    let app = load("3").unwrap();
    assert_eq!(app.server.port, 3);
    assert!(app.summary.starts_with('3'), "{}", app.summary);
    assert_eq!(
        load("hunter2").unwrap_err().to_string(),
        "flag --port: `server.port`: expected u16, found a string"
    );
    let files = files(&[("default.toml", DEFAULT)]);
    let loader = files.loader();
    let port = |loader: Loader| loader.load()?.extract_at::<u16>("server.port");
    // Unlike variables, calls have an order.
    let twice = loader.clone().set("server.port", "3", "flag --port").set(
        "server",
        "{ port = 4 }",
        "flag --server",
    );
    assert_eq!(port(twice).unwrap(), 4);
    for bad_key in [
        loader.clone().set("a..b", "1", "flag"),
        loader.env_var("X", "a..b"),
    ] {
        assert!(matches!(port(bad_key), Err(Error::InvalidKey { .. })));
    }
}

#[test]
fn a_variable_with_its_own_key_ignores_the_prefix() {
    let app: App = files(&[("default.toml", DEFAULT)])
        .loader()
        .env_prefix("APP")
        .env_var("APP_DB_PASS", "password")
        .env([("APP_DB_PASS", "x"), ("APP_SERVER__PORT", "2")])
        .load()
        .unwrap()
        .extract()
        .unwrap();
    assert_eq!((app.password.as_str(), app.server.port), ("x", 2));
}

#[test]
fn variables_never_replace_each_other() {
    let load = |variables: &[(&'static str, &'static str)]| {
        files(&[("default.toml", DEFAULT)])
            .loader()
            .env_prefix("APP")
            .env_var("PORT", "server.port")
            .env(variables.iter().copied())
            .load()
            .and_then(|config| config.extract::<App>())
    };
    for (variables, later, earlier) in [
        (
            [("APP_SERVER", "{ port = 2 }"), ("APP_SERVER__PORT", "3")],
            "APP_SERVER__PORT",
            "APP_SERVER",
        ),
        (
            [("APP_server", "{ port = 2 }"), ("APP_SERVER__PORT", "3")],
            "APP_server",
            "APP_SERVER__PORT",
        ),
        (
            [("APP_SERVER", "{ port = 2 }"), ("PORT", "3")],
            "APP_SERVER",
            "PORT",
        ),
        ([("APP_SERVER", "x"), ("PORT", "3")], "APP_SERVER", "PORT"),
        (
            [
                ("APP_SERVER", "{ limits = { 1 = 1 } }"),
                ("APP_SERVER__LIMITS", "{ 1 = 2 }"),
            ],
            "APP_SERVER__LIMITS",
            "APP_SERVER",
        ),
        (
            [("APP_SERVER__IPS", "['a']"), ("APP_SERVER__IPS__0", "b")],
            "APP_SERVER__IPS__0",
            "APP_SERVER__IPS",
        ),
    ] {
        assert_eq!(
            load(&variables).unwrap_err().to_string(),
            format!(
                "environment variable {later}: sets the same value as environment variable {earlier}"
            )
        );
    }
    let app = load(&[("APP_SERVER", "{ debug = true }"), ("PORT", "3")]).unwrap();
    assert_eq!((app.server.debug, app.server.port), (true, 3));
}

#[test]
fn a_table_from_a_variable_combines_too() {
    let cache = |variables: &[(&'static str, &'static str)]| {
        files(&[("default.toml", "")])
            .loader()
            .env_prefix("APP")
            .env(variables.iter().copied())
            .set("cache.size", "9", "flag --size")
            .load()?
            .extract_at::<Table>("cache")
    };
    let table = ("APP_CACHE", "{ size = 1, dirs = ['a', 'b'] }");
    assert_eq!(
        cache(&[table, ("APP_CACHE__TTL", "5")]).unwrap(),
        "size = 9\ndirs = ['a', 'b']\nttl = '5'".parse().unwrap()
    );
    assert!(cache(&[table, ("APP_CACHE__SIZE", "2")]).is_err());
    assert_eq!(
        cache(&[("APP_CACHE", "hunter2")]).unwrap_err().to_string(),
        "flag --size: sets a key inside a value that is not a table"
    );
}
