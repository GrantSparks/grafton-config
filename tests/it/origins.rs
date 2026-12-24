//! Where values come from.

use grafton_config::{Config, Origin};
use toml::Value;

use crate::support::{files, load, load_with, message, short};

/// Where the key and the value come from, with the temporary directory removed.
fn origins(config: &Config, key: &str) -> [String; 2] {
    let provenance = config.origin_at(key).unwrap();
    [provenance.key_origin(), provenance.value_origin()].map(|origin| short(&origin.to_string()))
}

#[test]
fn each_layer_is_an_origin() {
    let files = files(&[
        (
            "default.toml",
            "a = 1\nb = 1\nc = 1\nd = 1\ne = 1\n[t]\nx = 1",
        ),
        ("prod.toml", "b = 2\nc = 2\n[t]\ny = 2"),
        ("local.toml", "\n  c = 3"),
    ]);
    let loader = files.loader().run_mode("prod").env_prefix("APP");
    let loader = loader.env([("APP_D", "4"), ("APP_NEW__KEY", "4"), ("PORT", "4")]);
    let loader = loader.env_var("PORT", "t.port").set("e", "5", "flag --e");
    let config = loader.load().unwrap();
    for (key, expected) in [
        ("a", "default.toml:1:5"),
        ("b", "prod.toml:1:5"),
        ("c", "local.toml:2:7"),
        ("d", "environment variable APP_D"),
        ("e", "flag --e"),
        ("run_mode", "Loader::run_mode"),
        // Several layers write this table. A variable makes the other one.
        ("t", "default.toml:6:1"),
        ("t.x", "default.toml:7:5"),
        ("t.y", "prod.toml:4:5"),
        ("t.port", "environment variable PORT"),
        ("new", "environment variable APP_NEW__KEY"),
    ] {
        assert_eq!(origins(&config, key), [expected, expected], "{key}");
    }
    let origin = config.origin_at("c").unwrap().value_origin().clone();
    let path = files.path().join("local.toml").into();
    assert_eq!(
        origin,
        Origin::File {
            path,
            line: 2,
            column: 7
        }
    );
}

#[test]
fn a_copy_has_two_origins() {
    let config = load(
        "port = 1
         alias = '${port}'
         again = '${alias}'
         text = 'ö ${port}'
         list = ['ö', 1, '${port}']
         'a.b' = { 'c d' = 1 }
         copy = '${table}'
         item = '${list.2}'
         [table]
         x = 1
         port = '${port}'
         inner = '${a.b}'
         [a]
         b = { y = 1 }",
    )
    .unwrap();
    for (key, key_origin, value_origin) in [
        ("port", "1:8", "1:8"),
        ("alias", "2:18", "1:8"),
        // The value is at the end of the chain.
        ("again", "3:18", "1:8"),
        // Nothing says where the parts of a text come from.
        ("text", "4:17", "4:17"),
        ("list", "5:17", "5:17"),
        // Columns count characters, and not bytes.
        ("list.1", "5:23", "5:23"),
        ("list.2", "5:26", "1:8"),
        ("'a.b'.\"c d\"", "6:28", "6:28"),
        ("copy", "7:17", "9:10"),
        // These keys are not written anywhere. They exist because of the reference.
        ("copy.x", "7:17", "10:14"),
        ("copy.port", "7:17", "1:8"),
        ("copy.inner", "7:17", "14:14"),
        ("copy.inner.y", "7:17", "14:20"),
        ("table.inner", "12:18", "14:14"),
        ("table.inner.y", "12:18", "14:20"),
        ("item", "8:17", "1:8"),
    ] {
        let expected = [key_origin, value_origin].map(|place| format!("default.toml:{place}"));
        assert_eq!(origins(&config, key), expected, "{key}");
    }
}

#[test]
fn asking_for_an_origin_fails_as_reading_does() {
    let default = "port = 1\nlist = [1]\n[server]\nhost = 'h'";
    let config = load_with(default, [("APP_SERVER__NAME", "hunter2")]).unwrap();
    for key in [
        "",
        "a..b",
        "nothing",
        "port.x",
        "list.1",
        "list.x",
        "list.00",
        "server.nothing",
        "server.host.x",
        "server.name.x",
    ] {
        let error = config.origin_at(key).unwrap_err();
        let expected = config.extract_at::<Value>(key).unwrap_err();
        assert_eq!(format!("{error:?}"), format!("{expected:?}"), "{key}");
        assert_eq!(error.to_string(), expected.to_string(), "{key}");
    }
}

#[test]
fn asking_for_an_origin_is_not_reading() {
    let config = load("a = '${t}'\nb = '${t}'\n[t]\nx = [1]\ny = 2").unwrap();
    // Each time, something else is the first value that nothing has read.
    for (key, expected) in [
        ("a.y", "default.toml:1:5: `a` is set, but nothing reads it"),
        ("b.y", "default.toml:2:5: `b` is set, but nothing reads it"),
        (
            "t.x",
            "default.toml:4:5: `t.x` is set, but nothing reads it",
        ),
    ] {
        for config in [&config, &config.clone()] {
            assert_eq!(message(config.deny_unused()), expected);
            for key in ["a", "a.x", "a.x.0", "b", "b.y", "t", "t.x.0", "t.y"] {
                config.origin_at(key).unwrap();
            }
            for key in ["", "nothing", "t.nothing", "t.x.1", "a.y.z"] {
                config.origin_at(key).unwrap_err();
            }
            assert_eq!(message(config.deny_unused()), expected);
        }
        config.extract_at::<Value>(key).unwrap();
    }
    config.deny_unused().unwrap();
}

#[test]
fn an_origin_has_no_values() {
    let files = files(&[(
        "default.toml",
        "file = 'hunter2'\nurl = 'u:${file}@h'\ncopy = '${file}'",
    )]);
    let loader = files
        .loader()
        .env_prefix("APP")
        .env([("APP_VARIABLE", "hunter2")]);
    let config = loader.set("flag", "hunter2", "flag --flag").load().unwrap();
    for key in ["file", "url", "copy", "variable", "flag"] {
        let provenance = config.origin_at(key).unwrap();
        for origin in [provenance.key_origin(), provenance.value_origin()] {
            let text = format!("{provenance:?} {origin:?} {origin}");
            assert!(!text.contains("hunter2"), "{text}");
        }
    }
}
