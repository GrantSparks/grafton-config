# grafton-config

Typed, layered TOML configuration whose values can refer to each other.

Write a derived value once. When a later layer changes something it is built from, it follows:

```toml
# examples/config/default.toml
[server]
host = "localhost"
port = 5432
url = "postgresql://${server.host}:${server.port}/mydb"
```

```toml
# examples/config/prod.toml
[server]
host = "db.example.com"
```

```rust
use grafton_config::Loader;

#[derive(serde::Deserialize)]
struct App {
    server: Server,
}

#[derive(serde::Deserialize)]
struct Server {
    url: String,
}

let config = Loader::new("examples/config").run_mode("prod").load()?;
let app: App = config.extract()?;
assert_eq!(app.server.url, "postgresql://db.example.com:5432/mydb");
# Ok::<(), grafton_config::Error>(())
```

Add it with `cargo add grafton-config`. To try the example, run `cargo run --example basic` in this
repository.

## Layers

Each layer overrides the ones before it. Tables combine key by key. Everything else is replaced.

1. `default.toml` must exist.
2. `{run_mode}.toml` is loaded when a run mode is selected, and must then exist.
3. `local.toml` is loaded if it exists. It is for one machine, so keep it out of version control.
4. Environment variables apply when `Loader::env_prefix` or `Loader::env_var` lets them in.
5. Values that the program passes to `Loader::set`, such as command-line flags, come last.

Because tables combine, a later layer cannot turn `[store.disk]` into `[store.s3]`. Both keys stay,
and an enum needs exactly one. With `#[serde(tag = "type")]` it works, because the later layer
replaces `type`.

### The run mode

The run mode is the value of the key `run_mode`. `default.toml` can set it, the variable `RUN_MODE`
overrides that, and `Loader::run_mode` overrides both. Any other variable or flag for this key counts
too, such as `APP_RUN_MODE` with the prefix `APP`. `{run_mode}.toml` and `local.toml` cannot set it,
because they are read after it is known.

A run mode has only ASCII letters, digits, `-` and `_`, and is not `default` or `local`. Loading
fails if it is anything else, such as blank, or if it has no file. It also fails if a variable or a
flag is for a key inside `run_mode`, such as `APP_RUN_MODE__NAME`. A root struct with
`#[serde(deny_unknown_fields)]` needs a field for the run mode.

Every program reads `RUN_MODE`. To read another variable instead, tie that one to the key:
`.env_var("APP_MODE", "run_mode")`.

## Environment variables

With the prefix `APP`, `APP_SERVER__PORT=8080` sets `server.port`. `APP_HOSTS__0=a` replaces the
first item of `hosts`, if a file has a list there. Keys are in lower case.

The type of the field decides how the text is read:

| Type | Text |
| --- | --- |
| String | Any text, exactly as it is. A password of `12345` stays text |
| Number | `8080`, `-1` or `0.5`, but not `1_000` or `0x10` |
| Boolean | `true` or `false` |
| Array or table | TOML, such as `["a", "b"]` or `{ port = 1 }`. A table combines with the one it overrides |
| Enum | The name of a variant, or a table such as `{ size = 9 }` for one with data |

- Commas do not separate items. A field that has to accept `a,b` can split it in its own
  `deserialize_with` function, where `deserialize_string` gives the exact text.
- A blank variable is an empty text, so for a number it is an error. The documentation of
  `Loader::env` shows how to treat blank variables as unset.
- `${` has no meaning in a variable.
- Two variables that set the same value are an error, because the environment has no order.

## Other names, and flags

A program can keep the names it already has. `Loader::env_var` ties a variable to a key by its exact
name, and `Loader::set` takes a value from the program itself:

```rust
# use grafton_config::Loader;
# struct Flags { db_port: Option<u16> }
# let flags = Flags { db_port: Some(6432) };
let mut loader = Loader::new("examples/config")
    .env([("DB_HOST", "10.0.0.5")])
    .env_var("DB_HOST", "server.host");
if let Some(port) = flags.db_port {
    loader = loader.set("server.port", port.to_string(), "flag --db-port");
}
let url: String = loader.load()?.extract_at("server.url")?;
assert_eq!(url, "postgresql://10.0.0.5:6432/mydb");
# Ok::<(), grafton_config::Error>(())
```

Several names can be tied to one key. The first of them that is set counts.

Declare such a flag without a default, here as an `Option`. A default would count as typed, and
override every file. It belongs in `default.toml`.

## References

- `"${server.port}"` alone takes the value and type of its target, including tables and arrays.
- `"http://${server.host}/"` inserts a single value as text. The text of a variable stays unchanged.
- `${hosts.0}` is an array element, and `${clients.'example.com'.id}` quotes a key.
- `$${` is a literal `${`.

A reference that is undefined, malformed or circular is an error, and so is one in a key. A
reference to a table needs everything in that table, so a value inside the table cannot refer back
through it.

At most 100 tables, arrays and references can lead to a value, and the configuration itself is the
first of them. So up to 99 references can follow each other.

Overrides replace a reference like any other value. With `client = "${defaults}"`, a later
`[client]` table does not combine with `defaults`, and a variable cannot set `client.name`.

## Mistakes

An error names the key, and the file position, variable or flag that the value comes from. An error
in the syntax of a file has only the position. The value itself is never shown, but a type can do
that in its own error, as `url::Url` does.

`Config::deny_unused` fails if a layer sets a key that nothing reads, which catches misspelled names.
Call it after the last `extract`. Reading a variable such as `{ port = 1 }` as a string reads every
key in that text, but not the other keys that the table has from the files.

`Config::origin_at` says where any key comes from. It does not show the value or count it as read,
so a program can list the origin of each setting and still use `deny_unused`. A key that a reference
like `"${defaults}"` made has two origins: that of the reference, and that of the value.

## Types that hide what they want

Serde reads a type with `#[serde(flatten)]`, `#[serde(tag = "...")]` or `#[serde(untagged)]` in one
piece, and only then looks at its fields. Inside such a type, and inside a `toml::Value`:

- An error names the whole value, not the key.
- `deny_unused` counts every key as read.
- The text of a variable or a flag becomes an array or a table if it is written as one. Any other
  text becomes the kind of value that it replaces in a file, and stays text if there is none. So
  give each number, boolean and date in such a type a value in `default.toml`.

Instead of `flatten`, extract each struct on its own.

## Fields that are only known at run time

A program that loads plugins, or a binding for another language, learns only when it runs what to
read. It does not need a `toml::Value` for that. It can pass its own `serde::de::DeserializeSeed` to
`Config::extract_seed` or `Config::extract_at_seed`, and ask for each value as the type that it
wants. Then everything works as it does with a struct. To see such a seed at work, run
`cargo run --example fields host:text port:integer` in this repository.

## Python

The package [`grafton-config` for Python](https://github.com/GrantSparks/grafton-config/tree/main/python)
reads the same files by the same rules, into single values and dataclasses. This crate does the work
in it.

## Background

[Configuration Management for Rust Applications](https://blog.grafton.ai/configuration-management-for-rust-applications-15b2a0346b80)
is about configuration in general. It was written for version 0.2 of this crate.

## Contributing

Contributions are welcome! Please feel free to submit a Pull Request.

## License

`grafton-config` is dual-licensed under the Apache License 2.0 (for open-source use) and a commercial license.

### Open Source License

Unless explicitly stated otherwise, all files in this repository are licensed under the Apache License 2.0. The full text of the license can be found in the LICENSE file.

#### Key Features of the Apache License 2.0

- **Permissive License**: Enables free commercial and non-commercial use, distribution, and modification of the software without requiring source code access.
- **Explicit Patent License**: Grants an express patent license from all contributors to users.
- **Patent Retaliation Provision**: Protects users and contributors from patent infringement claims.

### Commercial License

For those wishing to integrate `grafton-config` into closed-source applications or who need more flexibility than the Apache License 2.0 allows, a commercial license is available. For commercial licensing inquiries, please contact <grant@grafton.ai>
