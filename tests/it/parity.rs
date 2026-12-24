//! The deserializer is our own, so its results are compared with those of `toml`.

use std::{any::type_name, collections::BTreeMap, fmt::Debug, net::IpAddr, time::Duration};

use grafton_config::Config;
use serde::{Deserialize, de::DeserializeOwned};
use toml::{
    Table, Value,
    value::{Date, Datetime},
};

use crate::support::files;

const DATES: &[&str] = &["2024-01-02", "03:04:05", "2024-01-02T03:04:05Z"];

/// The texts in [`REPLACED`] that are not strings in a file.
const TEXTS: &[&str] = &["false", "200", "2.5", "{ a = 2 }", "[2, 3]", "{ Size = 8 }"];

#[rustfmt::skip]
const VALUES: &[&str] = &[
    "true", "0", "-1", "255", "256", "0xff", "1_000", "9223372036854775807",
    "9223372036854775808", "18446744073709551615", "1.0", "-1.5", "1e39", "1e400", "inf", "nan",
    "''", "'a'", "'5'", "'::1'", "'Memory'", "[]", "[1]", "[1, 2]", "[1, 2, 3]", "[1, 'a']",
    "[[1], []]", "[{ a = 1 }]", "{}", "{ a = 1 }", "{ a = 'x', b = 2024-01-02 }", "{ 1 = 'x' }",
    "{ 2024-01-02 = 'x' }",
    "{ secs = 1, nanos = 2 }", "{ Memory = {} }", "{ Disk = { path = 'p' } }",
    "{ Pair = [1, 2] }", "{ Pair = [1] }", "{ Size = 9 }", "{ Size = 9, Memory = {} }",
    "{ type = 'Disk', path = 'p' }", "{ type = 'Memory' }", "{ t = 'Size', c = 3 }",
];

/// A value in a file, the text of a variable that replaces it, and the same value in a file.
const REPLACED: &[(&str, &str, &str)] = &[
    ("true", "false", "false"),
    ("1", "200", "200"),
    ("1.5", "2.5", "2.5"),
    ("2024-01-02", "04:05:06", "04:05:06"),
    ("[1]", "[2, 3]", "[2, 3]"),
    ("{}", "{ a = 2 }", "{ a = 2 }"),
    ("{}", "{ Size = 8 }", "{ Size = 8 }"),
    ("'x'", "Memory", "'Memory'"),
];

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
enum External {
    Memory,
    Disk { path: String },
    Pair(u8, u8),
    Size(u64),
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
#[allow(dead_code)]
enum Internal {
    Memory,
    Disk { path: String },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "t", content = "c")]
#[allow(dead_code)]
enum Adjacent {
    Memory,
    Size(u64),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
#[allow(dead_code)]
enum Untagged {
    Small(u8),
    At(Datetime),
    Text(String),
    Many(Vec<u8>),
    Map(BTreeMap<String, Value>),
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
#[allow(dead_code)]
struct Defaults {
    a: u8,
    b: Option<Datetime>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct Strict {
    a: Value,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct Direct<T> {
    v: T,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct Flat<T> {
    #[serde(flatten)]
    direct: Direct<T>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct MaybeFlat<T> {
    #[serde(flatten)]
    direct: Option<Direct<T>>,
}

struct Cases {
    /// The value, the file that holds it, and that file loaded.
    files: Vec<(&'static str, String, Option<Config>)>,
    /// The text of a variable, the configuration it gives, and the one it should equal.
    variables: Vec<(&'static str, Config, Config)>,
}

fn load(value: &str, variables: &[(&str, &str)]) -> Option<Config> {
    let files = files(&[("default.toml", &format!("v = {value}"))]);
    let loader = files.loader().env_prefix("APP");
    loader.env(variables.iter().copied()).load().ok()
}

/// Reads every case as `T`. The ones in `differ` are read differently on purpose.
///
/// The cases are loaded for each type, because each has to start with nothing read.
fn check<T: Debug + DeserializeOwned>(differ: &[&str]) {
    let cases = Cases::new();
    cases.compare::<Direct<T>>(differ);
    cases.compare::<Flat<T>>(&[]);
    cases.compare::<MaybeFlat<T>>(&[]);
}

impl Cases {
    fn new() -> Self {
        Self {
            files: [VALUES, DATES]
                .concat()
                .into_iter()
                .map(|value| (value, format!("v = {value}"), load(value, &[])))
                .collect(),
            variables: REPLACED
                .iter()
                .map(|(old, text, new)| {
                    let replaced = load(old, &[("APP_V", text)]).unwrap();
                    (*text, replaced, load(new, &[]).unwrap())
                })
                .collect(),
        }
    }

    fn compare<T: Debug + DeserializeOwned>(&self, differ: &[&str]) {
        fn show<T: Debug, E>(result: Result<T, E>) -> String {
            result.map_or_else(|_| "an error".into(), |value| format!("{value:?}"))
        }
        let ours = |config: &Config| show(config.extract::<T>());
        // If `T` can be read, whether that read everything.
        let reads_all = |config: &Config| {
            let read = config.extract::<T>().is_ok();
            read.then(|| config.deny_unused().is_ok())
        };
        for (value, text, config) in &self.files {
            // Only a part of an array or a table can be left out.
            if let Some(config) = config
                && !value.contains(['[', '{'])
            {
                assert_ne!(
                    reads_all(config),
                    Some(false),
                    "{value} as {}",
                    type_name::<T>()
                );
            }
            let ours = config.as_ref().map_or_else(|| "an error".into(), ours);
            let theirs = show(toml::from_str::<T>(text));
            assert_eq!(
                ours != theirs,
                differ.contains(value),
                "{value} as {}: ours is {ours}, theirs is {theirs}",
                type_name::<T>()
            );
        }
        for (text, replaced, expected) in &self.variables {
            assert_eq!(
                ours(replaced) != ours(expected),
                differ.contains(text),
                "the variable {text} as {}",
                type_name::<T>()
            );
            if let (Some(ours), Some(expected)) = (reads_all(replaced), reads_all(expected)) {
                assert_eq!(
                    ours,
                    expected,
                    "reading the variable {text} as {}",
                    type_name::<T>()
                );
            }
        }
    }
}

#[test]
fn types_read_as_they_do_with_toml() {
    check::<bool>(&[]);
    check::<u8>(&[]);
    check::<i64>(&[]);
    check::<u64>(&[]);
    // A number does not become infinite.
    check::<f32>(&["1e39"]);
    check::<f64>(&[]);
    check::<char>(&[]);
    check::<IpAddr>(&[]);
    check::<Duration>(&[]);
    check::<Datetime>(&[]);
    check::<Date>(&[]);
    check::<Option<u16>>(&[]);
    check::<Vec<u8>>(&[]);
    check::<Vec<Value>>(&[]);
    check::<BTreeMap<u8, String>>(&[]);
    check::<BTreeMap<Datetime, String>>(&[]);
    check::<Value>(&[]);
    check::<External>(&[]);
    check::<Internal>(&[]);
    check::<Adjacent>(&[]);
    check::<Untagged>(&[]);
    check::<Strict>(&[]);
    // A date or time can be read as a string, and so can the text of any variable.
    check::<String>(&[DATES, TEXTS].concat());
    // A date or time cannot be read as a table.
    check::<Table>(DATES);
    check::<BTreeMap<String, Value>>(DATES);
    check::<Defaults>(DATES);
    // `toml` drops the items that a tuple has no room for.
    check::<(u8, u8)>(&["[1, 2, 3]"]);
    check::<[u8; 1]>(&["[1, 2]", "[1, 2, 3]", "[1, 'a']"]);
    // A variant without data can be an empty table, so `()` can be one too.
    check::<()>(&["{}"]);
}
