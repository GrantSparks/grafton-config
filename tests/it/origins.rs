//! Where values come from.

use grafton_config::Origin;
use toml::Value;

use crate::support::{files, load, load_with, message};

#[test]
fn an_origin_has_the_path_of_its_file() {
    let files = files(&[("default.toml", ""), ("local.toml", "\n  a = 1")]);
    let config = files.loader().load().unwrap();
    let origin = Origin::File {
        path: files.path().join("local.toml").into(),
        line: 2,
        column: 7,
    };
    assert_eq!(config.origin_at("a").unwrap().value_origin(), &origin);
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
