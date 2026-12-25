# grafton-config for Python

Typed, layered TOML configuration whose values can refer to each other.

The Rust crate [grafton-config](https://github.com/GrantSparks/grafton-config) does the work. So a
Python program and a Rust service that share a configuration directory get the same values, the same
positions in error messages, and the same complaints about unused keys.

```toml
# config/default.toml
[server]
host = "localhost"
port = 5432
url = "postgresql://${server.host}:${server.port}/mydb"
```

```python
from pathlib import Path
from grafton_config import Loader

cfg = Loader(Path("config"), env_prefix="APP", env={"APP_SERVER__PORT": "007"}).load()
assert cfg.read("server.port", int) == 7
assert cfg.read("server.port", str) == "007"
assert cfg.origin_at("server.port").value_origin.name == "APP_SERVER__PORT"
assert cfg.read("server.url", str) == "postgresql://localhost:007/mydb"
cfg.deny_unused()
```

Install it with `pip install grafton-config`. That needs CPython 3.11 or later, and no compiler on
[these systems](#compatibility).

## Loading

The README of the crate describes [the layers](https://github.com/GrantSparks/grafton-config#layers),
[the run mode](https://github.com/GrantSparks/grafton-config#the-run-mode),
[environment variables](https://github.com/GrantSparks/grafton-config#environment-variables) and
[references](https://github.com/GrantSparks/grafton-config#references). All of it is true in Python
too, but for enums and what is written as `#[serde(...)]`, which only Rust has. This is how a
`Loader` is told what to do:

| Argument | What it does |
| --- | --- |
| `"config"` | Names the directory with `default.toml` |
| `run_mode="prod"` | Selects `prod.toml`, whatever `RUN_MODE` says |
| `env_prefix="APP"` | Lets `APP_SERVER__PORT` set `server.port` |
| `env_vars={"PORT": "server.port"}` | Lets a variable with another name set a key. Of several names for one key, the first that is set counts |
| `env={"PORT": "80"}` | Takes the place of `os.environ`, for tests. `{}` is an environment without variables |

Command-line flags come last, and override everything else:

```python
loader = Loader("config", env={})
loader.set("server.port", "6432", "flag --port")
assert loader.load().read("server.url", str) == "postgresql://localhost:6432/mydb"
```

Text from `env` and `set` counts as it is. The variables of the process are UTF-8, as they are for
the crate, even if the locale of the system says something else. Text that is not valid Unicode is
an error if it sets a value, and does not matter in any other variable.

Other threads can run while `load` reads files and resolves references. It never changes
`os.environ`.

## Dataclasses

`read` is for single values. `extract` makes an object, and the class is the schema:

```python
from dataclasses import dataclass, field


@dataclass(frozen=True, slots=True)
class Server:
    host: str
    port: int
    url: str
    tags: list[str] = field(default_factory=list)


server = cfg.extract(Server, key="server")
assert isinstance(server, Server)
cfg.deny_unused()
```

Without a `key`, it reads the whole configuration. Each part of a program can have its own class with
only the keys that it needs, as in
[this example](https://github.com/GrantSparks/grafton-config/blob/main/python/examples/parts.py).

| Type | What it reads |
| --- | --- |
| `str` | Text, or a date or time as text. The text of a variable or a flag, exactly as it is |
| `bool` | `true` or `false` |
| `int` | An integer from `-2**63` to `2**64 - 1` |
| `float` | Any number |
| `list[T]` | An array |
| `dict[str, T]` | A table with any keys. They are sorted, and not in the order of the file |
| A dataclass | A table with a key for each field |
| `T \| None` | The same as `T`. This is for a field whose key can be missing |

- A key that is not set gives the default of its field. If there is none, a field that can be `None`
  is `None`, and any other is an error.
- Only fields can be missing. If nothing is at the `key` that `extract` gets, that is an error.
- A value that is set but wrong is always an error, and never replaced by the default.
- `field(metadata={"grafton_config.key": "max-size"})` reads a field from another key than its name.
  This is a single key, so a dot in it has no meaning.
- The constructor of the class makes the object, with `__post_init__` and everything else that it has.
  A field with `init=False` is not read, and neither is an `InitVar`, so that needs a default.
- An annotation that is written as text is evaluated, which can run code just as the constructor
  does. So read only into classes that you trust.

## Mistakes

A mistake in the configuration is a `ConfigError`. It names the key, and the file position, variable
or flag that the value comes from:

```python
from grafton_config import ConfigError, errors

try:
    cfg.read("server.host", int)
except ConfigError as error:
    assert isinstance(error, errors.MismatchError)
    assert error.key == ("server", "host")
    assert str(error.origin).endswith("default.toml:2:8")
    assert str(error).endswith("`server.host`: expected int, found a string")
```

`grafton_config.errors` has a class for each kind, with fields for what the message names: keys,
positions and the run mode. No other value from the configuration is ever in such an error, or in the
`repr` of a `Loader` or a `Config`, because it may be secret.

If a table lacks the key of a field that needs one, the `missing_key` of the `MismatchError` is that
key, such as `"port"`, and its `key` leads to the table.

Two other exceptions from `extract` are about the class, and not a `ConfigError`:

- A class that cannot be read is a `TypeError`, which names the field. Examples are other types, a
  class that contains itself, two fields with the same key, and an annotation with an undefined name.
- An exception from the constructor of a class is not changed. It can show the values that the
  constructor got, and so can a tool that adds local variables to its traceback.

`deny_unused` raises an `UnusedError` for a key that nothing has read, which catches misspelled names.
Call it after the last `read` and `extract`. `origin_at` says where a key comes from, and does not
count as reading it.

## Coming from dictionaries

| With `tomllib` and `os.environ` | With this package |
| --- | --- |
| `cfg["server"]["port"]` | `cfg.read("server.port", int)` |
| `cfg["clients"]["example.com"]["id"]` | `cfg.read("clients.'example.com'.id", str)` |
| `cfg["servers"][0]["host"]` | `cfg.read("servers.0.host", str)` |
| `cfg["server"].get("port", 5432)` | The same `read`, with 5432 in `default.toml`. Or a dataclass with a default |
| `int(os.environ.get("PORT", 5432))` | The same `read`, with `env_vars={"PORT": "server.port"}` |
| `Server(**cfg["server"])` | `cfg.extract(Server, key="server")` |
| `for name, client in cfg["clients"].items()` | `cfg.extract(dict[str, Client], key="clients").items()` |
| `f"http://{cfg['host']}/"` | `url = "http://${host}/"` in the file |
| `KeyError` and `ValueError` | `ConfigError` |

There is no way to get all of the configuration as a dictionary. It would count every key as read, and
the text of a variable has no type until something asks for one.

## Compatibility

There are wheels for CPython 3.11 and every later version, on:

- Linux with glibc 2.17 or later, on x86-64 and ARM
- macOS on Apple silicon
- Windows on x86-64

They use the stable ABI of Python, so one wheel is for all of these versions. The free-threaded build
does not have this ABI. Elsewhere, `pip` builds the package from source, which needs a recent Rust.

The version of the package is that of the crate inside it. `grafton_config.__build__` says which Rust
compiler built the wheel, and for what. That belongs in a bug report.

## Working on this package

`python/test.sh` builds a wheel, installs it outside of the checkout, and tests it with the oldest and
the newest supported Python. It needs Rust and [uv](https://docs.astral.sh/uv/). When a new Python
comes out, update the version in the script.

`tests/cases.toml` in the repository has the cases that this package and the crate both have to pass.
The tests in here are for what only exists in Python.

A tag such as `v0.4.0` releases the crate and the package. Each has its own workflow, which does not
wait for the other, so let both pass on `main` first. Before anything reaches PyPI, `python.yml`:

1. Builds a source distribution, and optimized wheels for every system above.
2. Checks that each wheel uses nothing outside of the stable ABI.
3. Tests each wheel on a fresh machine, with the same two versions of Python.
4. Checks that the tag is the version of these files, and publishes them unchanged.

Started by hand on a branch, it does the first three steps without a release.

If a workflow fails for a reason outside of the sources, repeat only its failed jobs, with
`gh run rerun <run> --failed`. If a source has to change, the crate and the package both get a new
version, because neither registry takes the same one twice.
