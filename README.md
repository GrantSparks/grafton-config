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

The run mode is `Loader::run_mode`, or else the `RUN_MODE` variable, or else the `run_mode` key in
`default.toml`. The active mode is always at the key `run_mode`, so a root struct with
`#[serde(deny_unknown_fields)]` needs a field for it.

## Environment variables

With the prefix `APP`, `APP_SERVER__PORT=8080` sets `server.port`, and `APP_HOSTS__0=a` sets the
first item of `hosts`. Keys are in lower case.

- The text takes the type of the value it replaces. If it replaces nothing, it takes the type of
  its field, so a password of `12345` stays text.
- An array or a table is written as TOML: `APP_HOSTS='["a", "b"]'`. A table combines with the one
  it overrides.
- `${` has no meaning in a variable.
- A blank variable is an empty value. The documentation of `Loader::env` shows how to count blank
  as unset.
- Two variables that set the same value are an error, because the environment has no order.

## Other names, and flags

A program can keep the names it already has. `Loader::env_var` ties a variable to a key by its exact
name, and `Loader::set` takes a value from the program itself:

```rust
# use grafton_config::Loader;
let config = Loader::new("examples/config")
    .env([("DB_HOST", "10.0.0.5")])
    .env_var("DB_HOST", "server.host")
    .set("server.port", "6432", "flag --db-port")
    .load()?;
let url: String = config.extract_at("server.url")?;
assert_eq!(url, "postgresql://10.0.0.5:6432/mydb");
# Ok::<(), grafton_config::Error>(())
```

When several variables are for one key, the first that is set counts.

## References

- `"${server.port}"` alone takes the value and type of its target, including tables and arrays.
- `"http://${server.host}/"` inserts a single value as text.
- `${hosts.0}` is an array element, and `${clients.'example.com'.id}` quotes a key.
- `$${` is a literal `${`.

A reference that is undefined, malformed or circular is an error, and so is one in a key. A
reference to a table needs everything in that table, so a value inside the table cannot refer back
through it.

## Mistakes

An error about a value names its key, and its file position, variable or flag. The value itself is
never shown, but a type can do that in its own error, as `url::Url` does.

`Config::deny_unused` fails if a layer sets a key that nothing reads, which catches misspelled names.
Call it after the last `extract`.

Avoid `#[serde(flatten)]`. Serde then hides which key is wrong, and `deny_unused` sees every key as
used. Extract each struct on its own instead.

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
