//! The cases in `tests/cases.toml`, which the Python package has to pass too. Here each of them runs
//! with derived types, and once more with a schema that is only known when the program runs.

use std::{collections::BTreeMap, path::MAIN_SEPARATOR};

use grafton_config::{Config, Error};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use toml::Value;

use crate::{
    schema::{Field, Schema},
    support::files,
};

/// What the crate says where the cases have something in `<>`.
const NAMES: &[(&str, &str)] = &[
    ("<bool>", "a boolean"),
    ("<int>", "i64"),
    ("<float>", "f64"),
    ("<str>", "a string"),
    ("<list>", "a sequence"),
    ("<run_mode>", "Loader::run_mode"),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    files: BTreeMap<String, String>,
    run_mode: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    env_vars: Vec<(String, String)>,
    #[serde(default)]
    set: Vec<(String, String, String)>,
    error: Option<Failure>,
    #[serde(default)]
    steps: Vec<Step>,
}

/// The name of the variant and the message of an [`Error`].
type Failure = BTreeMap<String, String>;

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Step {
    Read {
        read: String,
        at: Option<String>,
        value: Option<Value>,
        error: Option<Failure>,
    },
    Origin {
        origin: String,
        is: [String; 2],
    },
    Unused {
        unused: String,
    },
}

#[derive(Deserialize, Serialize)]
struct App {
    server: Server,
    clients: Option<Vec<Client>>,
}

#[derive(Deserialize, Serialize)]
struct Server {
    host: String,
    port: i64,
    secure: Option<bool>,
}

#[derive(Deserialize, Serialize)]
struct Client {
    name: String,
    weight: Option<f64>,
    tags: Option<Vec<String>>,
    #[serde(rename = "max.size")]
    max_size: Option<i64>,
}

/// Reads the value at a key, or everything, as the type that the cases call `name`.
type Read = fn(config: &Config, key: Option<&str>, name: &str) -> Result<Value, Error>;

fn derived(config: &Config, key: Option<&str>, name: &str) -> Result<Value, Error> {
    fn read<T: DeserializeOwned + Serialize>(
        config: &Config,
        key: Option<&str>,
    ) -> Result<Value, Error> {
        let value: T = key.map_or_else(|| config.extract(), |key| config.extract_at(key))?;
        Ok(Value::try_from(value).unwrap())
    }
    match name {
        "bool" => read::<bool>(config, key),
        "int" => read::<i64>(config, key),
        "float" => read::<f64>(config, key),
        "str" => read::<String>(config, key),
        "App" => read::<App>(config, key),
        "Server" => read::<Server>(config, key),
        "Client" => read::<Client>(config, key),
        _ => panic!("no type is called {name}"),
    }
}

fn seeded(config: &Config, key: Option<&str>, name: &str) -> Result<Value, Error> {
    let schema = schema(name);
    key.map_or_else(
        || config.extract_seed(&schema),
        |key| config.extract_at_seed(key, &schema),
    )
}

/// Describes the type that the cases call `name`. A list has `[]` after the name of its items, and an
/// optional field `?` after its own.
fn schema(name: &str) -> Schema {
    let table = |fields: &[(&str, &str)]| {
        let fields = fields.iter().map(|(name, item)| Field {
            name: name.trim_end_matches('?').to_owned(),
            schema: schema(item),
            required: !name.ends_with('?'),
        });
        Schema::Table(fields.collect())
    };
    match name {
        "bool" => Schema::Boolean,
        "int" => Schema::Integer,
        "float" => Schema::Float,
        "str" => Schema::Text,
        "App" => table(&[("server", "Server"), ("clients?", "Client[]")]),
        "Server" => table(&[("host", "str"), ("port", "int"), ("secure?", "bool")]),
        "Client" => table(&[
            ("name", "str"),
            ("weight?", "float"),
            ("tags?", "str[]"),
            ("max.size?", "int"),
        ]),
        _ => Schema::List(Box::new(schema(name.strip_suffix("[]").unwrap()))),
    }
}

impl Case {
    fn check(&self, name: &str, read: Read) {
        let texts = self.files.iter().map(|(name, text)| (&**name, &**text));
        let files = files(&texts.collect::<Vec<_>>());
        let directory = format!("{}{MAIN_SEPARATOR}", files.path().display());
        let short = |text: String| text.replace(&directory, "");
        let failure = |error: Error| {
            let debug = format!("{error:?}");
            let variant = debug.split_whitespace().next().unwrap().to_owned();
            Failure::from([(variant, short(error.to_string()))])
        };

        let mut loader = files.loader().env_prefix("APP").env(&self.env);
        if let Some(mode) = &self.run_mode {
            loader = loader.run_mode(mode);
        }
        for (name, key) in &self.env_vars {
            loader = loader.env_var(name, key);
        }
        for (key, text, source) in &self.set {
            loader = loader.set(key, text, source);
        }
        let config = match loader.load() {
            Ok(config) => config,
            Err(error) => return assert_eq!(Some(failure(error)), self.error, "{name}"),
        };
        assert_eq!(None, self.error, "{name}");
        for step in &self.steps {
            match step {
                Step::Read {
                    read: item,
                    at,
                    value,
                    error,
                } => {
                    let (read, failed) = match read(&config, at.as_deref(), item) {
                        Ok(value) => (Some(value), None),
                        Err(error) => (None, Some(failure(error))),
                    };
                    assert_eq!((&read, &failed), (value, error), "{name}: {item} at {at:?}");
                }
                Step::Origin { origin, is } => {
                    let found = config.origin_at(origin).unwrap();
                    let found = [found.key_origin(), found.value_origin()];
                    let found = found.map(|origin| short(origin.to_string()));
                    assert_eq!(&found, is, "{name}: {origin}");
                }
                Step::Unused { unused } => {
                    let found = config
                        .deny_unused()
                        .map_err(|error| short(error.to_string()));
                    let expected = match &**unused {
                        "" => Ok(()),
                        unused => Err(format!("{unused} is set, but nothing reads it")),
                    };
                    assert_eq!(found, expected, "{name}");
                }
            }
        }
    }
}

#[test]
fn every_case_holds() {
    let mut text = include_str!("../cases.toml").to_owned();
    for (name, ours) in NAMES {
        text = text.replace(name, ours);
    }
    let cases: BTreeMap<String, Vec<Case>> = toml::from_str(&text).unwrap();
    for (name, cases) in &cases {
        for case in cases {
            case.check(name, derived);
            case.check(name, seeded);
        }
    }
}
