//! `${key.path}` references.

use std::fmt::Write as _;

use serde::Deserialize;
use toml::{Value, value::Datetime};

use crate::support::{chain, extract, files, in_time, load, message};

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
fn keys_missing_from_the_type_can_be_referenced() {
    #[derive(Deserialize)]
    struct App {
        url: String,
    }
    let app: App =
        extract("url = 'https://${vars.domain}/'\n[vars]\ndomain = 'example.com'").unwrap();
    assert_eq!(app.url, "https://example.com/");
}

/// What is said about a value when too much leads to it.
const TOO_DEEP: &str = "is in a chain of more than 100 tables, arrays and references";

#[test]
fn references_count_towards_the_nesting_limit() {
    let path = vec!["a"; 70].join(".");
    let mut config = String::from("[k12]\n");
    for i in 0..12 {
        writeln!(config, "[k{i}.{path}]\nnext = '${{k{}}}'", i + 1).unwrap();
    }
    assert_eq!(
        message(load(&config)),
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
    let text: String = load(&config).unwrap().extract_at("k000").unwrap();
    assert_eq!(text.len(), 1 << 20);
}
