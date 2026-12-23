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

#[rustfmt::skip]
const VALUES: &[&str] = &[
    "true", "0", "-1", "255", "256", "0xff", "1_000", "9223372036854775807",
    "9223372036854775808", "18446744073709551615", "1.0", "-1.5", "1e400", "inf", "nan",
    "''", "'a'", "'5'", "'::1'", "'Memory'", "[]", "[1]", "[1, 2]", "[1, 2, 3]", "[1, 'a']",
    "[[1], []]", "[{ a = 1 }]", "{}", "{ a = 1 }", "{ a = 'x', b = 2024-01-02 }", "{ 1 = 'x' }",
    "{ secs = 1, nanos = 2 }", "{ Memory = {} }", "{ Disk = { path = 'p' } }",
    "{ Pair = [1, 2] }", "{ Pair = [1] }", "{ Size = 9 }", "{ Size = 9, Memory = {} }",
    "{ type = 'Disk', path = 'p' }", "{ type = 'Memory' }", "{ t = 'Size', c = 3 }",
];

/// A value in a file, the text of a variable that replaces it, and the same value in a file.
const REPLACED: &[(&str, &str, &str)] = &[
    ("true", "false", "false"),
    ("1", "200", "200"),
    ("1.5", "2.5", "2.5"),
    ("2024-01-02", "03:04:05", "03:04:05"),
    ("[1]", "[1, 2]", "[1, 2]"),
    ("{}", "{ a = 1 }", "{ a = 1 }"),
    ("{}", "{ Size = 9 }", "{ Size = 9 }"),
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

    /// Reads every case as `T`. The values in `differ` are the ones that `toml` reads differently.
    fn check<T: Debug + DeserializeOwned>(&self, differ: &[&str]) {
        self.compare::<Direct<T>>(differ);
        self.compare::<Flat<T>>(&[]);
        self.compare::<MaybeFlat<T>>(&[]);
    }

    fn compare<T: Debug + DeserializeOwned>(&self, differ: &[&str]) {
        fn show<T: Debug, E>(result: Result<T, E>) -> String {
            result.map_or_else(|_| "an error".into(), |value| format!("{value:?}"))
        }
        let ours = |config: &Config| show(config.extract::<T>());
        for (value, text, config) in &self.files {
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
                ours(replaced),
                ours(expected),
                "the variable {text} as {}",
                type_name::<T>()
            );
        }
    }
}

#[test]
fn types_read_as_they_do_with_toml() {
    let cases = Cases::new();
    cases.check::<bool>(&[]);
    cases.check::<u8>(&[]);
    cases.check::<i64>(&[]);
    cases.check::<u64>(&[]);
    cases.check::<f32>(&[]);
    cases.check::<f64>(&[]);
    cases.check::<char>(&[]);
    cases.check::<IpAddr>(&[]);
    cases.check::<Duration>(&[]);
    cases.check::<Datetime>(&[]);
    cases.check::<Date>(&[]);
    cases.check::<Option<u16>>(&[]);
    cases.check::<Vec<u8>>(&[]);
    cases.check::<Vec<Value>>(&[]);
    cases.check::<BTreeMap<u8, String>>(&[]);
    cases.check::<Value>(&[]);
    cases.check::<External>(&[]);
    cases.check::<Internal>(&[]);
    cases.check::<Adjacent>(&[]);
    cases.check::<Untagged>(&[]);
    cases.check::<Strict>(&[]);
    // A date or time can be read as a string, but not as a table.
    cases.check::<String>(DATES);
    cases.check::<Table>(DATES);
    cases.check::<BTreeMap<String, Value>>(DATES);
    cases.check::<Defaults>(DATES);
    // `toml` drops the items that a tuple has no room for.
    cases.check::<(u8, u8)>(&["[1, 2, 3]"]);
    cases.check::<[u8; 1]>(&["[1, 2]", "[1, 2, 3]", "[1, 'a']"]);
    // A variant without data can be an empty table, so `()` can be one too.
    cases.check::<()>(&["{}"]);
}
