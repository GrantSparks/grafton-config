//! `${key.path}` references.

use std::{collections::BTreeMap, fmt::Write as _};

use grafton_config::{Error, Loader};
use serde::Deserialize;
use toml::{Value, value::Datetime};

use crate::support::{NOT_TOML, extract, files, in_time, load, load_with, message};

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
        let default = "first = '${hosts.0}'\nall = 'all of ${hosts}'";
        load_with(default, [("APP_HOSTS", hosts)])
    };
    let config = load("['a', 'b']").unwrap();
    let text = |key| config.extract_at::<String>(key).unwrap();
    assert_eq!(text("first"), "a");
    assert_eq!(text("hosts.1"), "b");
    assert_eq!(text("all"), "all of ['a', 'b']");
    assert_eq!(
        load("a, b").unwrap_err().to_string(),
        format!("environment variable APP_HOSTS: `hosts`: {NOT_TOML}")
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
        let config = load_with(&default, [("APP_V", text)]).unwrap();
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
fn a_loop_starts_with_a_reference_and_names_its_tables() {
    for (config, position, chain) in [
        ("a = '${b}'\nb = '${a}'", "1:5", "`a` -> `b` -> `a`"),
        ("[s]\nx = '${s}'", "2:5", "`s.x` -> `s` -> `s.x`"),
        ("a = ['${a}']", "1:6", "`a.0` -> `a` -> `a.0`"),
        ("a = ['${a.0}']", "1:6", "`a.0` -> `a.0`"),
        (
            "a = '${b.x}'\nb = '${c}'\n[c]\nx = '${a}'",
            "1:5",
            "`a` -> `b` -> `c` -> `c.x` -> `a`",
        ),
        // Here a table leads back into the loop, and not a reference.
        (
            "a = '${s.y}'\n[s]\ny = { z = '${s}' }",
            "3:11",
            "`s.y.z` -> `s` -> `s.y` -> `s.y.z`",
        ),
    ] {
        assert_eq!(
            message(load(config)),
            format!("default.toml:{position}: references form a loop: {chain}")
        );
    }
}

/// What is said about a value when too much leads to it.
const TOO_DEEP: &str = "is in a chain of more than 100 tables, arrays and references";

/// A file with a chain of `links` values and then `last`. Each of them is written as `link`, in
/// which `NEXT` is the key of the next one. The keys are in the order of the chain or `backwards`.
fn chain(link: &str, links: usize, last: &str, backwards: bool) -> String {
    let key = |i: usize| format!("k{:03}", if backwards { links - i } else { i });
    let mut config = format!("{} = {last}\n", key(links));
    for i in 0..links {
        let link = link.replace("NEXT", &key(i + 1));
        writeln!(config, "{} = {link}", key(i)).unwrap();
    }
    config
}

#[test]
fn references_count_towards_the_nesting_limit() {
    let path = vec!["a"; 70].join(".");
    let mut config = String::from("[k12]\n");
    for i in 0..12 {
        writeln!(config, "[k{i}.{path}]\nnext = '${{k{}}}'", i + 1).unwrap();
    }
    assert_eq!(
        message(extract::<Values>(&config)),
        format!("default.toml:4:59: `k1{}` {TOO_DEEP}", ".a".repeat(28))
    );
}

#[test]
fn a_loop_at_the_limit_is_still_a_loop() {
    // With one more value, this would be too deep.
    let error = message(load(&chain("'${NEXT}'", 99, "'${k000}'", false)));
    let start = "default.toml:2:8: references form a loop: `k000` -> `k001` -> ";
    assert!(error.starts_with(start), "{error}");
    // What `s.a` leads to fits once, but would not fit again after going round.
    let config = chain("'${NEXT}'", 96, "1", false) + "[s]\na = '${k000}'\n";
    load(&config).unwrap();
    assert_eq!(
        message(load(&(config + "x = '${s}'"))),
        "default.toml:100:5: references form a loop: `s.x` -> `s` -> `s.x`"
    );
}

#[test]
fn what_leads_to_a_value_has_a_limit() {
    // How often each of these fits. A table or an array and the reference in it are two steps.
    for (link, most) in [
        ("'${NEXT}'", 99),
        ("'x ${NEXT}'", 99),
        // What is deepest counts, and not what comes last.
        ("'${NEXT} ${low}'", 98),
        ("{ n = '${NEXT}' }", 49),
        ("['${NEXT}']", 49),
        ("[[[['${NEXT}']]]]", 19),
    ] {
        let load = |links, backwards| {
            load(&(chain(link, links, "1", backwards) + "low = '${lowest}'\nlowest = 1"))
        };
        // Values are resolved in the order of their keys, so a target comes after what refers to it
        // or before.
        for backwards in [false, true] {
            let config = load(most, backwards).unwrap();
            // All of these go to the bottom of the tree, on the small stack that a test has.
            let clone = config.clone();
            drop(config);
            clone.extract::<Value>().unwrap();
            clone.deny_unused().unwrap();
            let _ = format!("{clone:?}");

            let error = message(load(most + 1, backwards));
            assert!(error.ends_with(TOO_DEEP), "{link}: {error}");
        }
    }
}

#[test]
fn a_target_counts_with_everything_inside_it() {
    let arrays = |n: usize, value: &str| format!("{}{value}{}", "[".repeat(n), "]".repeat(n));
    for (outer, inner) in [("a", "b"), ("b", "a")] {
        let load = |depth: usize| {
            let reference = arrays(60, &format!("'${{{inner}}}'"));
            // What comes last in the target is not what is deepest.
            let target = format!("[{}, 1]", arrays(depth - 1, "1"));
            load(&format!("{outer} = {reference}\n{inner} = {target}"))
        };
        load(38).unwrap();
        let error = message(load(39));
        assert!(error.ends_with(TOO_DEEP), "{error}");
    }
}

#[test]
fn every_target_is_resolved_once() {
    in_time(|| {
        for (link, last) in [
            // Written out, the first of these has 2^45 items.
            ("['${NEXT}', '${NEXT}']", "1"),
            ("{ a = '${NEXT}', b = '${NEXT}' }", "1"),
            // And this one has nothing in it, 2^45 times.
            ("'${NEXT}${NEXT}'", "''"),
        ] {
            let default = chain(link, 45, last, false) + "top = '${k000}'";
            let files = files(&[("default.toml", &default), ("local.toml", "top = 1")]);
            let config = files.loader().load().unwrap();
            let clone = config.clone();
            drop(config);
            let _ = format!("{clone:?}");
            clone.deny_unused().unwrap_err();
            // The chain counts as read, because the reference to it has been replaced.
            assert_eq!(clone.extract_at::<u8>("top").unwrap(), 1);
            clone.deny_unused().unwrap();
        }
    });
}

#[test]
fn text_has_everything_that_is_put_into_it() {
    let config = chain("'${NEXT}${NEXT}'", 20, "'x'", false);
    assert_eq!(text(&config, "k000").len(), 1 << 20);
}
