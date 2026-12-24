//! Reading a configuration into Rust types.

use std::{collections::BTreeMap, net::IpAddr, thread, time::Duration};

use grafton_config::{Config, Error, Loader};
use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Deserializer, de::Error as _};
use toml::{
    Value,
    value::{Date, Datetime},
};

use crate::support::{NOT_TOML, extract, files, load, load_with, message};

#[test]
fn conversions_run_once_and_nothing_is_serialized() {
    fn seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        let text = String::deserialize(deserializer)?;
        let seconds = text.strip_suffix('s').and_then(|text| text.parse().ok());
        seconds
            .map(Duration::from_secs)
            .ok_or_else(|| D::Error::custom("expected seconds, such as `30s`"))
    }
    fn milliseconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        u64::deserialize(deserializer).map(|seconds| seconds * 1000)
    }
    #[derive(Deserialize)]
    struct App {
        #[serde(deserialize_with = "seconds")]
        timeout: Duration,
        #[serde(deserialize_with = "milliseconds")]
        delay: u64,
        password: SecretString,
        #[serde(default, skip_serializing)]
        token: String,
    }
    let app: App =
        extract("timeout = '30s'\ndelay = 5\npassword = 'hunter2'\ntoken = 'hunter3'").unwrap();
    assert_eq!((app.timeout.as_secs(), app.delay), (30, 5000));
    assert_eq!(
        (app.password.expose_secret(), app.token.as_str()),
        ("hunter2", "hunter3")
    );
}

#[test]
fn common_shapes_are_supported() {
    #[derive(Debug, Deserialize, PartialEq)]
    enum Store {
        Memory,
        Disk { path: String },
        Pair(u8, u8),
        Size(u64),
    }
    #[derive(Debug, Deserialize, PartialEq)]
    struct Port(u16);
    #[derive(Debug, Deserialize, PartialEq)]
    struct App {
        stores: Vec<Store>,
        port: Port,
        range: (i64, f64),
        address: IpAddr,
        limit: f64,
        at: Datetime,
        at_text: String,
        absent: Option<bool>,
        names: BTreeMap<u16, String>,
    }
    let app: App = extract(
        "stores = ['Memory', { Disk = { path = 'p' } }, { Pair = [1, 2] }, { Size = 9 }]\n\
         port = 80\nrange = [1, 2]\naddress = '::1'\nlimit = inf\n\
         at = 2024-01-02T03:04:05Z\nat_text = 2024-01-02\nnames = { 1 = 'a' }",
    )
    .unwrap();
    let expected = App {
        stores: vec![
            Store::Memory,
            Store::Disk { path: "p".into() },
            Store::Pair(1, 2),
            Store::Size(9),
        ],
        port: Port(80),
        range: (1, 2.0),
        address: "::1".parse().unwrap(),
        limit: f64::INFINITY,
        at: "2024-01-02T03:04:05Z".parse().unwrap(),
        at_text: "2024-01-02".into(),
        absent: None,
        names: BTreeMap::from([(1, "a".into())]),
    };
    assert_eq!(app, expected);
}

#[derive(Debug, Deserialize)]
struct App {
    server: Server,
}

#[derive(Debug, Deserialize)]
struct Server {
    port: u16,
    hosts: Vec<IpAddr>,
}

#[test]
fn mismatches_name_the_position_and_key() {
    let app: App = extract("[server]\nport = 1\nhosts = ['::1']").unwrap();
    assert_eq!((app.server.port, app.server.hosts.len()), (1, 1));
    for (config, expected) in [
        (
            "[server]\nport = 'hunter2'",
            "2:8: `server.port`: expected u16, found a string",
        ),
        (
            "[server]\nport = 70000",
            "2:8: `server.port`: expected u16, found an integer that does not fit",
        ),
        (
            "server = { port = '${x}' }\nx = 'hunter2'",
            "2:5: `server.port`: expected u16, found a string",
        ),
        (
            "[server]\nport = 80.6",
            "2:8: `server.port`: expected u16, found a float",
        ),
        (
            "[server]\nport = true",
            "2:8: `server.port`: expected u16, found a boolean",
        ),
        (
            "[server]\nport = [1]",
            "2:8: `server.port`: expected u16, found an array",
        ),
        (
            "[server]\nport = {}",
            "2:8: `server.port`: expected u16, found a table",
        ),
        (
            "[server]\nport = 2024-01-02",
            "2:8: `server.port`: expected u16, found a date or time",
        ),
        (
            "server = 2024-01-02",
            "1:10: `server`: expected struct Server, found a date or time",
        ),
        (
            "[server]\nport = 1\nhosts = ['::1', 'x']",
            "3:17: `server.hosts.1`: invalid IP address syntax",
        ),
        ("[server]\nport = 1", "1:1: `server`: missing field `hosts`"),
        ("x = 1", "1:1: missing field `server`"),
    ] {
        assert_eq!(
            message(extract::<App>(config)),
            format!("default.toml:{expected}")
        );
    }
}

#[test]
fn a_type_can_explain_an_error() {
    fn port<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
        u16::deserialize(deserializer).map_err(|error| D::Error::custom(format!("a port: {error}")))
    }
    #[derive(Debug, Deserialize)]
    struct App {
        #[serde(deserialize_with = "port")]
        #[allow(dead_code)]
        port: u16,
    }
    assert_eq!(
        message(extract::<App>("port = 'hunter2'")),
        "default.toml:1:8: `port`: a port: expected u16, found a string"
    );
}

#[test]
fn a_type_can_name_what_it_found() {
    let config = load("day = 2024-01-02T03:04:05").unwrap();
    let day = config.extract_at::<Date>("day");
    assert_eq!(
        message(day),
        "default.toml:1:7: `day`: expected local date, found local datetime"
    );
}

#[test]
fn a_variant_needs_one_key_and_a_tuple_its_own_length() {
    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "lowercase")]
    #[allow(dead_code)]
    enum Store {
        Disk { path: String },
        S3(String, String),
    }
    let store = |config: &str| {
        let config = load(config).unwrap();
        message(config.extract_at::<Store>("store"))
    };
    for (config, expected) in [
        (
            "[store.disk]\npath = 'p'\n[store.s3]",
            "1:2: `store`: expected a table with one key, one of `disk`, `s3`, found `disk`, `s3`",
        ),
        (
            "store = {}",
            "1:9: `store`: expected a table with one key, one of `disk`, `s3`, found none",
        ),
        (
            "store = { s3 = ['a', 'b', 'c'] }",
            "1:16: `store.s3`: expected tuple variant Store::S3, found an array of length 3",
        ),
    ] {
        assert_eq!(store(config), format!("default.toml:{expected}"));
    }
}

#[test]
fn a_later_layer_can_switch_a_tagged_variant() {
    #[derive(Debug, Deserialize, PartialEq)]
    enum Named {
        Disk { path: String },
        Cloud { bucket: String },
    }
    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(tag = "type")]
    enum Tagged {
        Disk { path: String },
        Cloud { bucket: String },
    }
    let files = files(&[
        (
            "default.toml",
            "named = { Disk = { path = 'p' } }\ntagged = { type = 'Disk', path = 'p' }",
        ),
        (
            "local.toml",
            "named = { Cloud = { bucket = 'b' } }\ntagged = { type = 'Cloud', bucket = 'b' }",
        ),
    ]);
    let config = files.loader().load().unwrap();
    // Both tables have all of their keys, because tables combine.
    config.extract_at::<Named>("named").unwrap_err();
    assert_eq!(
        config.extract_at::<Tagged>("tagged").unwrap(),
        Tagged::Cloud { bucket: "b".into() }
    );
}

#[test]
fn a_float_never_becomes_infinite() {
    for (number, fits) in [("3e38", true), ("inf", true), ("1e39", false)] {
        let files = files(&[("default.toml", &format!("a = {number}"))]);
        let config = files.loader().set("b", number, "flag -b").load().unwrap();
        for key in ["a", "b"] {
            let float = config.extract_at::<f32>(key);
            assert_eq!(float.is_ok(), fits, "{number} at {key}");
            if let Err(error) = float {
                let error = error.to_string();
                assert!(error.ends_with("expected f32, found a number that does not fit"));
            }
            config.extract_at::<f64>(key).unwrap();
        }
    }
}

#[test]
fn two_names_for_one_field_are_reported_at_the_second() {
    #[derive(Debug, Deserialize)]
    struct App {
        #[serde(alias = "old")]
        #[allow(dead_code)]
        new: u8,
    }
    let files = files(&[("default.toml", "new = 1"), ("local.toml", "\nold = 2")]);
    assert_eq!(
        message(files.loader().load().unwrap().extract::<App>()),
        "local.toml:2:7: `old`: duplicate field `new`"
    );
}

/// Checks that `result` names the origin and key in `expected` as unused.
#[track_caller]
fn assert_unused(result: Result<(), Error>, expected: &str) {
    assert_eq!(
        message(result),
        format!("{expected} is set, but nothing reads it")
    );
}

#[test]
fn unused_keys_are_reported() {
    #[derive(Deserialize)]
    struct App {
        #[allow(dead_code)]
        url: String,
    }
    #[derive(Deserialize)]
    struct Plugin {
        #[allow(dead_code)]
        port: u16,
    }
    let default = "url = 'https://${vars.domain}/'\n[vars]\ndomain = 'example.com'\n\
                   [plugin]\nport = '${ports.web}'\n[ports]\nweb = 80\n";
    let unused = |local: &str, variables: &[(&str, &str)]| {
        let files = files(&[
            ("default.toml", default),
            ("prod.toml", ""),
            ("local.toml", local),
        ]);
        let config = files
            .loader()
            .run_mode("prod")
            .env_prefix("APP")
            .env(variables.iter().copied())
            .load()
            .unwrap();
        config.extract::<App>().unwrap();
        config.extract_at::<Plugin>("plugin").unwrap();
        config.deny_unused()
    };
    unused("", &[]).unwrap();
    unused("[plugin]\nport = 1", &[("APP_URL", "x")]).unwrap();
    unused("url = 'x'\nvars = 'text'", &[]).unwrap_err();
    for (local, expected) in [
        ("[plugin]\nprot = 1", "local.toml:2:8: `plugin.prot`"),
        ("[plugni]\nport = 1", "local.toml:1:1: `plugni`"),
        ("extra = [1]", "local.toml:1:9: `extra`"),
        (
            "[plugin]\nhosts = [{ port = 1 }]",
            "local.toml:2:9: `plugin.hosts`",
        ),
    ] {
        assert_unused(unused(local, &[]), expected);
    }
    let config = load("[[servers]]\nport = 1\nprot = 2").unwrap();
    config.extract_at::<Vec<Plugin>>("servers").unwrap();
    assert_unused(config.deny_unused(), "default.toml:3:8: `servers.0.prot`");
    assert_unused(
        unused("", &[("APP_PLUGIN_PORT", "1")]),
        "environment variable APP_PLUGIN_PORT: `plugin_port`",
    );
}

#[test]
fn unused_keys_are_found_behind_references() {
    const COPIES: &str = "a = '${t}'\nb = '${t}'\n[t]\nx = 1\ny = 2";
    for (default, local, read, expected) in [
        (COPIES, "", vec!["a", "b"], ""),
        // Together they read all of the table.
        (COPIES, "", vec!["a.x", "b.y"], ""),
        (COPIES, "", vec!["a.x", "b.x"], "default.toml:5:5: `t.y`"),
        (COPIES, "a = 1", vec!["a", "b.x"], ""),
        // What only an unread key refers to is not the mistake.
        (COPIES, "", vec!["a"], "default.toml:2:5: `b`"),
        (
            "[t]\nx = 1\n[z]\nc = '${t}'",
            "",
            vec![],
            "default.toml:3:1: `z`",
        ),
        (
            "host = 'h'\nurl = '${host}'\nzone = '${url}'",
            "",
            vec!["host", "url"],
            "default.toml:3:8: `zone`",
        ),
        (
            "port = 1",
            "prot = '${port}'",
            vec!["port"],
            "local.toml:1:8: `prot`",
        ),
        ("a = '${b.x}'\nb = '${t}'\n[t]\nx = 1", "", vec!["a"], ""),
        // Reading a copy reads the original.
        ("a = 1\nb = '${a}'", "", vec!["b"], ""),
        // So does referring to it, also by a path that leads into another copy.
        (
            "a = '${z}'\nb = '${a}'\nz = 1",
            "",
            vec![],
            "default.toml:2:5: `b`",
        ),
        (
            "r = '${t}'\nw = '${r.x}'\nz = 1\n[t]\nx = '${z}'",
            "",
            vec![],
            "default.toml:2:5: `w`",
        ),
        // Of several mistakes, the first is reported.
        ("a = 1\nb = 2", "", vec![], "default.toml:1:5: `a`"),
        (
            "a = 1\nb = '${a}'\nc = '${a}'",
            "",
            vec![],
            "default.toml:2:5: `b`",
        ),
    ] {
        let files = files(&[("default.toml", default), ("local.toml", local)]);
        let config = files.loader().load().unwrap();
        for key in read {
            config.extract_at::<Value>(key).unwrap();
        }
        match expected {
            "" => config.deny_unused().unwrap(),
            expected => assert_unused(config.deny_unused(), expected),
        }
    }
}

#[test]
fn unused_keys_are_found_inside_variables() {
    let unused = |keys: &[&str]| {
        let config = load_with("", [("APP_SERVER", "{ port = 1, prot = 2 }")]).unwrap();
        for key in keys {
            config.extract_at::<String>(key).ok();
        }
        config.deny_unused()
    };
    let server = "environment variable APP_SERVER: `server`";
    assert_unused(unused(&[]), server);
    // A key that is not there has not been read.
    assert_unused(unused(&["server.host"]), server);
    assert_unused(
        unused(&["server.port"]),
        "environment variable APP_SERVER: `server.prot`",
    );
    // The whole text has been read.
    unused(&["server"]).unwrap();
}

#[test]
fn parts_can_be_read_separately() {
    let config = load("[server]\nport = 1\n[other]\nname = 'n'").unwrap();
    assert_eq!(
        config
            .extract_at::<BTreeMap<String, u16>>("server")
            .unwrap()["port"],
        1
    );
    assert_eq!(config.extract_at::<String>("other.name").unwrap(), "n");
    assert_eq!(
        config
            .extract_at::<String>("other.nmae")
            .unwrap_err()
            .to_string(),
        "`other.nmae` is not defined"
    );
    assert!(matches!(
        config.extract_at::<String>("other."),
        Err(Error::InvalidKey { .. })
    ));
    let files = files(&[("default.toml", "")]);
    let config = files.loader().set("hosts", "a,b", "flag --hosts").load();
    assert_eq!(
        config
            .unwrap()
            .extract_at::<String>("hosts.0")
            .unwrap_err()
            .to_string(),
        format!("flag --hosts: `hosts`: {NOT_TOML}")
    );
}

#[test]
fn debug_output_has_no_values() {
    let files = files(&[(
        "default.toml",
        "[db]\npassword = 'hunter2'\ncopy = '${db.password}'",
    )]);
    let loader = files
        .loader()
        .env_prefix("APP")
        .env_var("PASS", "pass")
        .env([("APP_TOKEN", "hunter2"), ("PASS", "hunter2")])
        .set("pin", "hunter2", "flag --pin");
    let config = loader.load().unwrap();
    for (text, shown) in [
        (format!("{loader:?}"), vec!["\"APP\"", "\"PASS\""]),
        (
            format!("{config:?}"),
            vec![
                "default.toml:2:12",
                "\"db.copy\"",
                "default.toml:3:8",
                "\"token\": \"environment variable APP_TOKEN\"",
                "\"pin\": \"flag --pin\"",
            ],
        ),
    ] {
        assert!(!text.contains("hunter2"), "{text}");
        for part in shown {
            assert!(text.contains(part), "{part} is not in {text}");
        }
    }
}

#[test]
fn debug_output_lists_a_copy_as_one_entry() {
    let config = load("a = { x = [1, 2] }\nb = '${a}'\nc = ['${a.x}']").unwrap();
    let text = format!("{config:?}");
    let keys: Vec<_> = text.split('"').skip(1).step_by(4).collect();
    assert_eq!(keys, ["a.x.0", "a.x.1", "b", "c.0"], "{text}");
}

#[test]
fn threads_can_share_everything() {
    const fn check<T: Send + Sync + 'static>() {}
    check::<Loader>();
    check::<Config>();
    check::<Error>();
}

#[test]
fn clones_share_what_was_read() {
    let config = load("a = { n = [1] }\nb = '${a}'\nc = '${b.n}'\nd = 2").unwrap();
    config.deny_unused().unwrap_err();
    thread::scope(|scope| {
        for key in ["a", "b", "c", "d"] {
            let clone = config.clone();
            scope.spawn(move || clone.extract_at::<Value>(key).unwrap());
        }
    });
    config.deny_unused().unwrap();
}
