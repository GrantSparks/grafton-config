//! Reading with a schema that is only known when the program runs.

use grafton_config::Error;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use toml::Value;

use crate::{
    schema::{Field, Schema},
    support::{chain, files, in_time, load, load_with, message},
};

fn field(name: &str, schema: Schema) -> Field {
    Field {
        name: name.to_owned(),
        schema,
        required: true,
    }
}

fn optional(name: &str, schema: Schema) -> Field {
    Field {
        required: false,
        ..field(name, schema)
    }
}

fn list(schema: Schema) -> Schema {
    Schema::List(Box::new(schema))
}

#[derive(Deserialize, Serialize)]
struct Root {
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
}

/// The same as [`Root`].
fn root() -> Schema {
    Schema::Table(vec![
        field(
            "server",
            Schema::Table(vec![
                field("host", Schema::Text),
                field("port", Schema::Integer),
                optional("secure", Schema::Boolean),
            ]),
        ),
        optional("clients", list(client())),
    ])
}

/// The same as [`Client`].
fn client() -> Schema {
    Schema::Table(vec![
        field("name", Schema::Text),
        optional("weight", Schema::Float),
        optional("tags", list(Schema::Text)),
    ])
}

/// Reads the value at `key`, or everything if that is empty, as `T` and with a `schema` that says
/// the same. Fails if a program can tell the results apart, and returns the value or the error, and
/// what `deny_unused` says.
fn same<T: DeserializeOwned + Serialize>(
    key: &str,
    schema: &Schema,
    default: &str,
    variables: &[(&str, &str)],
) -> (Result<Value, Error>, Result<(), Error>) {
    let to_value = |value: T| Value::try_from(value).unwrap();
    let files = files(&[("default.toml", default)]);
    let loader = files.loader().env_prefix("APP");
    let loader = loader.env(variables.iter().copied());
    let (typed, seeded) = (loader.load().unwrap(), loader.load().unwrap());
    let (expected, value) = if key.is_empty() {
        (typed.extract(), seeded.extract_seed(schema))
    } else {
        (typed.extract_at(key), seeded.extract_at_seed(key, schema))
    };
    let expected = (expected.map(to_value), typed.deny_unused());
    let result = (value, seeded.deny_unused());
    // This also shows the key and the origin of an error.
    assert_eq!(format!("{result:?}"), format!("{expected:?}"));
    result
}

const SERVER: &str = "server = { host = 'h', port = 1 }\n";

#[test]
fn a_schema_reads_what_a_struct_does() {
    let clients = format!(
        "{SERVER}[[clients]]\nname = 'a'\nweight = 2\n[[clients]]\nname = 'b'\ntags = ['x', 'ö']"
    );
    for (default, variables, expected) in [
        (SERVER, vec![], SERVER),
        (
            SERVER,
            vec![("APP_SERVER__PORT", "007"), ("APP_SERVER__SECURE", "true")],
            "server = { host = 'h', port = 7, secure = true }",
        ),
        (
            &clients,
            vec![("APP_SERVER__HOST", "007")],
            "server = { host = '007', port = 1 }
             clients = [{ name = 'a', weight = 2.0 }, { name = 'b', tags = ['x', 'ö'] }]",
        ),
        (
            &clients,
            vec![("APP_CLIENTS", "[]"), ("APP_SERVER", "{}")],
            "server = { host = 'h', port = 1 }\nclients = []",
        ),
        (
            "server = '${defaults}'
             clients = ['${client}', '${client}']
             client = { name = 'c', tags = [] }
             defaults = { host = 'h', port = '${port}' }
             port = 3",
            vec![],
            "server = { host = 'h', port = 3 }
             clients = [{ name = 'c', tags = [] }, { name = 'c', tags = [] }]",
        ),
    ] {
        let (value, unused) = same::<Root>("", &root(), default, &variables);
        assert_eq!(value.unwrap(), toml::from_str(expected).unwrap());
        unused.unwrap();
    }
}

#[test]
fn a_schema_decides_how_text_is_read() {
    let config = load_with(SERVER, [("APP_SERVER__PORT", "007")]).unwrap();
    for (schema, expected) in [
        (Schema::Integer, "port = 7"),
        (Schema::Float, "port = 7.0"),
        (Schema::Text, "port = '007'"),
    ] {
        let schema = Schema::Table(vec![field("port", schema)]);
        let value = config.extract_at_seed("server", &schema).unwrap();
        assert_eq!(value, toml::from_str(expected).unwrap());
    }
}

#[test]
fn a_schema_fails_as_a_struct_does() {
    for (default, variables, expected) in [
        ("a = 1", vec![], "default.toml:1:1: missing field `server`"),
        (
            "[server]\nhost = 'h'",
            vec![],
            "default.toml:1:1: `server`: missing field `port`",
        ),
        (
            "[server]\nhost = 'h'\nport = 'x'",
            vec![],
            "default.toml:3:8: `server.port`: expected i64, found a string",
        ),
        (
            SERVER,
            vec![("APP_SERVER__SECURE", "yes")],
            "environment variable APP_SERVER__SECURE: `server.secure`: expected a boolean, found a string",
        ),
        (
            "server = { host = 'h', port = 1 }\nclients = [{ name = 'a' }, '${c}']\n[c]\ntags = 1",
            vec![],
            "default.toml:4:8: `clients.1.tags`: expected a sequence, found an integer",
        ),
    ] {
        let (value, _) = same::<Root>("", &root(), default, &variables);
        assert_eq!(message(value), expected);
    }
}

#[test]
fn a_schema_can_start_at_a_key() {
    let default = "[clients.'example.com']\nname = 'e'\n[clients.other]\nname = 'o'";
    let (value, unused) = same::<Client>("clients.'example.com'", &client(), default, &[]);
    assert_eq!(value.unwrap(), toml::from_str("name = 'e'").unwrap());
    let expected = "default.toml:3:1: `clients.other` is set, but nothing reads it";
    assert_eq!(message(unused), expected);

    let (value, _) = same::<Client>("clients.nobody", &client(), default, &[]);
    assert_eq!(message(value), "`clients.nobody` is not defined");
}

#[test]
fn what_a_schema_skips_stays_unread() {
    let config = load("[[clients]]\nname = 'a'\nwieght = 1").unwrap();
    config.extract_at_seed("clients", &list(client())).unwrap();
    let expected = "default.toml:3:10: `clients.0.wieght` is set, but nothing reads it";
    assert_eq!(message(config.deny_unused()), expected);

    let clone = config.clone();
    clone
        .extract_at_seed("clients.0.wieght", &Schema::Integer)
        .unwrap();
    config.deny_unused().unwrap();
}

#[test]
fn a_schema_reads_no_more_than_it_needs() {
    in_time(|| {
        // Written out, this has 2^45 values.
        let config = load(&chain("{ a = '${NEXT}', b = '${NEXT}' }", 45, "1", false)).unwrap();
        let schema = (0..45).fold(Schema::Integer, |schema, _| {
            Schema::Table(vec![field("a", schema)])
        });
        let value = config.extract_at_seed("k000", &schema).unwrap();
        let last = (0..45).fold(&value, |value, _| &value["a"]);
        assert_eq!(last, &Value::Integer(1));
        let expected = "default.toml:2:29: `k000.b` is set, but nothing reads it";
        assert_eq!(message(config.deny_unused()), expected);
    });
}
