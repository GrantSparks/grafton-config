//! `${key.path}` references.

use std::{collections::BTreeMap, fmt::Write as _};

use grafton_config::{Error, Loader};
use serde::Deserialize;
use toml::{Value, value::Datetime};

use crate::support::{extract, files, message};

type Values = BTreeMap<String, Value>;

fn text(config: &str, key: &str) -> String {
    extract::<Values>(config).unwrap()[key]
        .as_str()
        .expect("a string")
        .to_owned()
}

#[test]
fn derived_values_follow_overrides() {
    let files = files(&[
        (
            "default.toml",
            "host = 'dev'\nport = 1\nurl = 'http://${host}:${port}/'",
        ),
        ("prod.toml", "host = 'prod'"),
    ]);
    let config = files
        .loader()
        .run_mode("prod")
        .env_prefix("APP")
        .env([("APP_PORT", "2")])
        .load()
        .unwrap();
    assert_eq!(
        config.extract_at::<String>("url").unwrap(),
        "http://prod:2/"
    );
}

#[test]
fn a_whole_reference_keeps_the_type() {
    #[derive(Debug, Deserialize, PartialEq)]
    struct App {
        port: u16,
        debug: bool,
        ratio: f64,
        started: Datetime,
        backups: Vec<String>,
    }
    let app: App = extract(
        "a = 80\nb = true\nc = 0.5\nd = 2024-01-02T03:04:05Z\ne = ['x', 'y']\n\
         port = '${a}'\ndebug = '${b}'\nratio = '${c}'\nstarted = '${d}'\nbackups = '${e}'",
    )
    .unwrap();
    let started = "2024-01-02T03:04:05Z".parse().unwrap();
    assert_eq!(
        app,
        App {
            port: 80,
            debug: true,
            ratio: 0.5,
            started,
            backups: vec!["x".into(), "y".into()]
        }
    );
}

#[test]
fn values_are_inserted_into_text() {
    let config =
        "s = 'a'\ni = -5\nf = 1.0\nb = false\nd = 2024-01-02\nall = '${s} ${i} ${f} ${b} ${d}'";
    assert_eq!(text(config, "all"), "a -5 1.0 false 2024-01-02");
}

#[test]
fn keys_missing_from_the_type_can_be_referenced() {
    #[derive(Deserialize)]
    struct App {
        url: String,
    }
    let app: App =
        extract("url = 'https://${vars.domain}/'\n[vars]\ndomain = 'example.com'").unwrap();
    assert_eq!(app.url, "https://example.com/");
}

#[test]
fn numeric_and_quoted_keys_and_indexes_work() {
    assert_eq!(
        text("x = '${ports.8080}'\n[ports]\n8080 = 'web'", "x"),
        "web"
    );
    assert_eq!(
        text(
            "x = \"${clients.'example.com'.id}\"\n[clients.'example.com']\nid = 'c1'",
            "x"
        ),
        "c1"
    );
    assert_eq!(
        text(
            "x = '${servers.1.host}'\n[[servers]]\nhost = 'a'\n[[servers]]\nhost = 'b'",
            "x"
        ),
        "b"
    );
}

#[test]
fn references_reach_through_references() {
    let config = "host = '${replica.host}'\nreplica = '${primary}'\n[primary]\nhost = '${name}.example.com'\n[other]\n";
    let config = format!("name = 'a'\n{config}");
    assert_eq!(text(&config, "host"), "a.example.com");
}

#[test]
fn references_reach_into_variables() {
    let load = |hosts: &str| {
        files(&[(
            "default.toml",
            "first = '${hosts.0}'\nall = 'all of ${hosts}'",
        )])
        .loader()
        .env_prefix("APP")
        .env([("APP_HOSTS", hosts)])
        .load()
    };
    let config = load("['a', 'b']").unwrap();
    let text = |key| config.extract_at::<String>(key).unwrap();
    assert_eq!(text("first"), "a");
    assert_eq!(text("hosts.1"), "b");
    assert_eq!(text("all"), "all of ['a', 'b']");
    assert_eq!(
        load("a, b").unwrap_err().to_string(),
        r#"environment variable APP_HOSTS: `hosts`: expected a TOML array such as ["a", "b"] or table such as { a = 1 }"#
    );
}

#[test]
fn the_text_of_a_variable_is_inserted_exactly() {
    for (default, text) in [
        ("1.2", "1.10"),
        ("123", "012"),
        ("2024-01-02", "2024-01-02 03:04:05"),
        ("'x'", " padded "),
        ("'x'", "[1, { a = 2 }]"),
    ] {
        let default = format!("v = {default}\nall = 'v=${{v}}'");
        let config = files(&[("default.toml", &default)])
            .loader()
            .env_prefix("APP")
            .env([("APP_V", text)])
            .load()
            .unwrap();
        let all: String = config.extract_at("all").unwrap();
        assert_eq!(all, format!("v={text}"));
        // That used all of it.
        config.deny_unused().unwrap();
    }
}

#[test]
fn a_wrong_value_is_reported_where_it_was_written() {
    let files = files(&[(
        "default.toml",
        "port = '${ports.web}'\nports = { web = 80 }",
    )]);
    let port = |loader: Loader| loader.load().unwrap().extract_at::<u16>("port");
    assert_eq!(port(files.loader()).unwrap(), 80);
    let loader = files
        .loader()
        .env_prefix("APP")
        .env([("APP_PORTS__WEB", "x")]);
    assert_eq!(
        port(loader).unwrap_err().to_string(),
        "environment variable APP_PORTS__WEB: `port`: expected u16, found a string"
    );
}

#[test]
fn literals_survive() {
    assert_eq!(
        text("app = 'web'\nx = 'C:\\logs\\${app}'", "x"),
        r"C:\logs\web"
    );
    assert_eq!(text("x = '$${not.a.reference}'", "x"), "${not.a.reference}");
    assert_eq!(text("x = '$${y}'\ny = '${x}'", "y"), "${y}");
}

#[test]
fn undefined_references_are_errors() {
    let error = extract::<Values>("host = 'h'\nurl = 'https://${hsot}/'");
    assert_eq!(
        message(error),
        "default.toml:2:7: `url` refers to `hsot`, which is not defined"
    );
    for config in [
        "x = '${a.b}'\na = 1",
        "x = '${a.2}'\na = [1]",
        "x = '${a.b}'\na = 'text'",
    ] {
        assert!(
            matches!(
                extract::<Values>(config),
                Err(Error::UndefinedReference { .. })
            ),
            "{config}"
        );
    }
}

#[test]
fn malformed_references_are_errors() {
    for config in [
        "x = '${ a }'\na = 1",
        "x = '${a'\na = 1",
        "x = '${a${a}}'\na = 1",
        "x = '${}'",
    ] {
        assert!(
            message(extract::<Values>(config)).starts_with("default.toml:1:5: a reference is"),
            "{config}"
        );
    }
}

#[test]
fn tables_and_arrays_cannot_be_text() {
    let error = extract::<Values>("x = 'see ${server}'\n[server]\npassword = 'hunter2'");
    assert_eq!(
        message(error),
        "default.toml:1:5: `x` puts `server` inside text, but it is a table"
    );
    let error = extract::<Values>("x = 'see ${hosts}'\nhosts = []");
    assert_eq!(
        message(error),
        "default.toml:1:5: `x` puts `hosts` inside text, but it is an array"
    );
}

#[test]
fn loops_are_reported_without_their_values() {
    let error = extract::<Values>("a = 'postgres://user:hunter2@${b}'\nb = '${c}'\nc = '${b}'");
    assert_eq!(
        message(error),
        "default.toml:2:5: references form a loop: `b` -> `c` -> `b`"
    );
    for config in [
        "a = '${a}${a}'",
        "a = '${b}${b}'\nb = '${a}${a}'",
        "[s]\nx = '${s}'",
        "a = ['${a.0}']",
    ] {
        assert!(
            matches!(extract::<Values>(config), Err(Error::ReferenceCycle { .. })),
            "{config}"
        );
    }
}

#[test]
fn long_chains_and_fan_out_resolve() {
    let mut chain = String::from("k5000 = 'x'\n");
    let mut fan = String::from("k0 = 'x'\n");
    for i in 1..=5000 {
        writeln!(chain, "k{} = '${{k{}}}'", i - 1, i).unwrap();
    }
    for i in 1..=20 {
        writeln!(fan, "k{i} = '${{k{0}}}${{k{0}}}'", i - 1).unwrap();
    }
    assert_eq!(text(&chain, "k0"), "x");
    assert_eq!(text(&fan, "k20").len(), 1 << 20);
}
