//! Reads fields of `[server]` that it only learns about when it runs, and says where they come from.
//! A program that loads plugins needs this, and so does a binding for another language.
//!
//! Run with `cargo run --example fields host:text port:integer`. A name that ends in `?` is
//! optional, and `text[]` is a list.

mod schema;

use std::{env, process::ExitCode};

use grafton_config::{Error, Loader};
use schema::{Field, Schema};

fn field(text: &str) -> Option<Field> {
    let (name, kind) = text.split_once(':')?;
    let optional = name.strip_suffix('?');
    Some(Field {
        name: optional.unwrap_or(name).to_owned(),
        schema: schema(kind)?,
        required: optional.is_none(),
    })
}

fn schema(kind: &str) -> Option<Schema> {
    if let Some(kind) = kind.strip_suffix("[]") {
        return Some(Schema::List(Box::new(schema(kind)?)));
    }
    match kind {
        "boolean" => Some(Schema::Boolean),
        "integer" => Some(Schema::Integer),
        "float" => Some(Schema::Float),
        "text" => Some(Schema::Text),
        _ => None,
    }
}

fn show(fields: Vec<Field>) -> Result<(), Error> {
    let config = Loader::new("examples/config").env_prefix("APP").load()?;
    let server = config.extract_at_seed("server", &Schema::Table(fields))?;
    for (name, value) in server.as_table().into_iter().flatten() {
        let origin = config.origin_at(&format!("server.{name}"))?;
        println!("{name}: {value:?} from {}", origin.value_origin());
    }
    config.deny_unused()
}

fn main() -> ExitCode {
    let Some(fields) = env::args().skip(1).map(|text| field(&text)).collect() else {
        eprintln!("each argument is a field such as host:text or tags?:text[]");
        return ExitCode::FAILURE;
    };
    if let Err(error) = show(fields) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
