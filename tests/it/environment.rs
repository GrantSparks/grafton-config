//! Environment variables, and values from the program.

use std::{collections::HashMap, ffi::OsString, path::Path};

use grafton_config::{Error, Loader};
use serde::{Deserialize, de::DeserializeOwned};
use toml::{Table, Value, value::Datetime};

use crate::support::{NOT_TOML, files, load_with};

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
    load_with(DEFAULT, variables)?.extract()
}

/// Reads `key` from a `default.toml` and variables with the prefix `APP`.
fn read<T: DeserializeOwned>(
    default: &str,
    variables: &[(&str, &str)],
    key: &str,
) -> Result<T, Error> {
    load_with(default, variables.iter().copied())?.extract_at(key)
}

#[test]
fn a_variable_takes_the_type_of_its_field() {
    let app = load([
        ("APP_SERVER__PORT", "8080"),
        ("APP_SERVER__DEBUG", "true"),
        ("APP_SERVER__RATIO", "0.5"),
        ("APP_SERVER__IPS", " ['10.0.0.1', '10.0.0.2']\n"),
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
fn a_variable_can_hold_a_variant_or_a_date() {
    #[derive(Debug, Deserialize, PartialEq)]
    enum Store {
        Memory,
        #[serde(rename = "5")]
        Five,
        Size(u64),
    }
    let store = |text| read::<Store>("", &[("APP_STORE", text)], "store");
    assert_eq!(store("Memory").unwrap(), Store::Memory);
    assert_eq!(store("{ Memory = {} }").unwrap(), Store::Memory);
    assert_eq!(store("5").unwrap(), Store::Five);
    assert_eq!(store("{ Size = 9 }").unwrap(), Store::Size(9));
    store("[9]").unwrap_err();

    let at = |text| read::<Datetime>("", &[("APP_AT", text)], "at");
    assert_eq!(at("2024-01-02").unwrap().to_string(), "2024-01-02");
    assert_eq!(
        at("hunter2").unwrap_err().to_string(),
        "environment variable APP_AT: `at`: expected a TOML datetime, found a string"
    );
    // Only a date type takes a date.
    assert_eq!(
        read::<Server>("", &[("APP_SERVER", "2024-01-02")], "server")
            .unwrap_err()
            .to_string(),
        format!("environment variable APP_SERVER: `server`: {NOT_TOML}")
    );
}

#[test]
fn a_type_that_takes_anything_gets_what_the_text_looks_like() {
    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(untagged)]
    enum Hosts {
        One(String),
        Many(Vec<String>),
    }
    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(tag = "type")]
    enum Store {
        Disk { size: f64, fast: bool },
    }
    let hosts = |default, text| read::<Hosts>(default, &[("APP_HOSTS", text)], "hosts").unwrap();
    assert_eq!(hosts("", "a, b"), Hosts::One("a, b".into()));
    for default in ["", "hosts = 'x'", "hosts = ['x']"] {
        let many = Hosts::Many(vec!["a".into(), "b".into()]);
        assert_eq!(hosts(default, "['a', 'b']"), many);
    }

    let store = |default: &str| {
        let default = format!("[store]\ntype = 'Disk'\n{default}");
        let variables = [("APP_STORE__SIZE", "1.5"), ("APP_STORE__FAST", "true")];
        read::<Store>(&default, &variables, "store")
    };
    // The values in the file show what the texts have to be.
    assert_eq!(
        store("size = 1\nfast = false").unwrap(),
        Store::Disk {
            size: 1.5,
            fast: true
        }
    );
    store("").unwrap_err();
}

#[test]
fn text_becomes_the_kind_of_value_that_it_replaces_in_a_file() {
    let float = Value::Float;
    for (default, text, expected) in [
        ("v = 1", "2", Value::Integer(2)),
        ("v = 1", "0.5", float(0.5)),
        ("v = 1.0", "2", float(2.0)),
        ("v = 1.0", "inf", float(f64::INFINITY)),
        ("v = true", "false", Value::Boolean(false)),
        ("v = 1", "", "".into()),
        // This is a word, although a float could be read from it.
        ("v = 1", "infinity", "infinity".into()),
        ("v = 'x'", "2", "2".into()),
        ("v = [1]", "2", "2".into()),
        ("", "2", "2".into()),
        // What is written as an array becomes one everywhere.
        ("v = 'x'", "[2]", Value::Array(vec![Value::Integer(2)])),
        // References lead to the value in the file.
        ("v = '${a}'\na = '${b}'\nb = 1", "2", Value::Integer(2)),
        (
            "v = '${a.x.y}'\na = '${b}'\n[b.x]\ny = 1",
            "2",
            Value::Integer(2),
        ),
        ("v = '${a} m'\na = 1", "2", "2".into()),
        // These lead nowhere.
        ("v = '${a.b}'\na = 1", "2", "2".into()),
        ("v = '${a}'", "2", "2".into()),
        ("v = '${a}'\na = '${v}'", "2", "2".into()),
        ("v = '${v.v}'", "2", "2".into()),
    ] {
        let files = files(&[("default.toml", default)]);
        let loader = files.loader().env_prefix("APP");
        let value = |loader: Loader| loader.load().unwrap().extract_at::<Value>("v").unwrap();
        assert_eq!(
            value(loader.clone().env([("APP_V", text)])),
            expected,
            "{text:?} over {default:?}"
        );
        // It does not matter what a variable says in between.
        for between in ["", "x", "3"] {
            let loader = loader.clone().env([("APP_V", between)]);
            assert_eq!(
                value(loader.set("v", text, "flag -v")),
                expected,
                "{text:?} over {between:?} over {default:?}"
            );
        }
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
            vec![("APP_SERVER__PORT", "")],
            "APP_SERVER__PORT: `server.port`: expected u16, found a string",
        ),
        (
            vec![("APP_SERVER__PORT", "70000")],
            "APP_SERVER__PORT: `server.port`: expected u16, found an integer that does not fit",
        ),
        (
            vec![("APP_SERVER__PORT", "18446744073709551616")],
            "APP_SERVER__PORT: `server.port`: expected u16, found a number that does not fit",
        ),
        (
            vec![("APP_LEVEL", "hunter2")],
            "APP_LEVEL: `level`: expected one of `Debug`",
        ),
        (
            vec![("APP_SERVER__LIMITS", "hunter2")],
            &format!("APP_SERVER__LIMITS: `server.limits`: {NOT_TOML}"),
        ),
        // `summary` refers to the first item.
        (
            vec![("APP_SERVER__IPS", "a,b")],
            &format!("APP_SERVER__IPS: `server.ips`: {NOT_TOML}"),
        ),
        (
            vec![("APP_SERVER__PROT", "1")],
            &format!("APP_SERVER__PROT: `server.prot`: unknown field `prot`, {known}"),
        ),
        (
            vec![("APP_SERVER", "x"), ("APP_SERVER__PORT", "1")],
            "APP_SERVER__PORT: `server.port` is inside a value that is not a table",
        ),
        (
            vec![("APP_SUMMARY__X", "1")],
            "APP_SUMMARY__X: `summary.x` is inside a value that is not a table",
        ),
        (
            vec![("APP_SERVER__IPS__1", "x")],
            "APP_SERVER__IPS__1: `server.ips.1` is an item that the array does not have",
        ),
        (
            vec![("APP_SERVER__IPS__00", "x")],
            "APP_SERVER__IPS__00: `server.ips.00` is an item that the array does not have",
        ),
        (
            vec![("APP_SERVER____PORT", "1")],
            "APP_SERVER____PORT: the name has an empty key; separate keys with exactly two underscores",
        ),
    ] {
        assert_eq!(
            load(variables).unwrap_err().to_string(),
            format!("environment variable {expected}")
        );
    }
}

#[test]
fn only_our_variables_count() {
    let app = load([("PATH", "/bin"), ("APPLE", "1"), ("WEBSITE_PORT", "9")]).unwrap();
    assert_eq!(app.server.port, 1);
}

#[test]
fn only_windows_ignores_the_case_of_a_name() {
    let port = |variable| {
        files(&[("default.toml", "port = 1")])
            .loader()
            .env_prefix("APP")
            .env_var("PORT", "port")
            .env([(variable, "2")])
            .load()
            .unwrap()
            .extract_at::<u16>("port")
            .unwrap()
    };
    for (exact, other) in [("PORT", "Port"), ("APP_PORT", "App_Port")] {
        assert_eq!(port(exact), 2);
        assert_eq!(port(other), if cfg!(windows) { 2 } else { 1 });
    }
}

#[test]
fn a_prefix_can_end_in_underscores() {
    for (prefix, name) in [
        ("APP", "APP_SERVER__CLÉ"),
        ("APP_", "APP_SERVER__CLÉ"),
        ("APP__", "APP__SERVER__CLÉ"),
    ] {
        let files = files(&[("default.toml", "")]);
        let loader = files.loader().env_prefix(prefix).env([(name, "x")]);
        let text: String = loader.load().unwrap().extract_at("server.'clé'").unwrap();
        assert_eq!(text, "x");
    }
}

#[cfg(unix)]
#[test]
fn only_our_variables_must_be_utf8() {
    use std::os::unix::ffi::OsStringExt as _;

    let bad = |prefix: &str| OsString::from_vec([prefix.as_bytes(), &[0xff]].concat());
    load([(bad(""), bad(""))]).unwrap();
    for (name, text, expected) in [
        (
            bad("APP_"),
            "x".into(),
            "\u{fffd}: the name is not valid UTF-8",
        ),
        (
            "APP_PASSWORD".into(),
            bad(""),
            "PASSWORD: `password` is not valid UTF-8",
        ),
    ] {
        assert_eq!(
            load([(name, text)]).unwrap_err().to_string(),
            format!("environment variable APP_{expected}")
        );
    }
}

#[test]
fn the_real_environment_is_the_default() {
    // Cargo sets this variable for tests. The other name keeps a real `RUN_MODE` out.
    let files = files(&[("default.toml", "")]);
    let config = Loader::new(files.path())
        .env_var("CARGO_MANIFEST_DIR", "dir")
        .env_var("NOT_A_RUN_MODE", "run_mode")
        .load()
        .unwrap();
    let dir: String = config.extract_at("dir").unwrap();
    assert_eq!(dir, env!("CARGO_MANIFEST_DIR"));
}

#[test]
fn without_a_prefix_only_named_variables_count() {
    let files = files(&[("default.toml", "port = 1")]);
    let loader = files.loader().env_var("PORT", "port");
    for (variable, expected) in [("PORT", 2), ("APP_PORT", 1), ("_PORT", 1)] {
        let config = loader.clone().env([(variable, "2")]).load().unwrap();
        assert_eq!(config.extract_at::<u8>("port").unwrap(), expected);
    }
}

#[test]
fn the_program_can_set_a_path() {
    let files = files(&[("default.toml", "")]);
    let loader = files.loader().set("dir", Path::new("a path"), "flag --dir");
    let dir: String = loader.load().unwrap().extract_at("dir").unwrap();
    assert_eq!(dir, "a path");
}

#[test]
fn tables_and_items_combine() {
    let cache = |default, variables: &[(&'static str, &'static str)]| {
        files(&[("default.toml", default)])
            .loader()
            .env_prefix("APP")
            .env_var("NAME", "cache.dirs.0.name")
            .env(variables.iter().copied())
            .set("cache", "{ size = 1 }", "flag --cache")
            .set("cache.ttl", "5", "flag --ttl")
            .set("cache", "{ ttl = 6, kind = 'k' }", "flag --cache")
            .load()
            .unwrap()
            .extract_at::<Table>("cache")
            .unwrap()
    };
    for (default, variables, extra) in [
        ("", vec![], ""),
        // Text that is not a table is replaced.
        ("", vec![("APP_CACHE", "x")], ""),
        ("[cache]\nsize = 9\nx = 'x'", vec![], "x = 'x'"),
        (
            "[cache]\ndirs = [{ name = 'a', path = 'p' }]",
            vec![("NAME", "n")],
            "dirs = [{ name = 'n', path = 'p' }]",
        ),
        (
            "",
            vec![("NAME", "n"), ("APP_CACHE", "{ dirs = [{ path = 'p' }] }")],
            "dirs = [{ name = 'n', path = 'p' }]",
        ),
    ] {
        let expected = format!("{extra}\nsize = 1\nttl = 6\nkind = 'k'");
        assert_eq!(cache(default, &variables), expected.parse().unwrap());
    }
}

#[test]
fn a_value_inside_makes_text_a_table() {
    let files = files(&[("default.toml", "")]);
    let loader = files.loader().set("a", "{ x = 1 }", "flag --a");
    let text = |loader: Loader| loader.load()?.extract_at::<String>("a");
    assert_eq!(text(loader.clone()).unwrap(), "{ x = 1 }");
    assert_eq!(
        text(loader.set("a.y", "2", "flag --y"))
            .unwrap_err()
            .to_string(),
        "flag --a: `a`: expected a string, found a table"
    );
}
