# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Before 1.0, a version such as 0.5.0 can need changes in a program or in its configuration. One such
as 0.5.1 does not, but it can report a mistake in a configuration that went unnoticed before.

## [0.4.1] - 2026-12-25

**A program can now fail when it starts, with a configuration that 0.4.0 loaded.** The first two
fixes report mistakes that went unnoticed. The rules behind them are not new.

### Added

- In the Python package, a `MismatchError` for a table that lacks a key has that key as its
  `missing_key`. Until now, only the message named it.

### Changed

- The Python package reads dataclasses with many fields faster. For 100 fields, it takes less than a
  third of the time. Until now, the time grew with the square of the number of fields.

### Fixed

- A variable or a flag for a key inside `run_mode`, such as `APP_RUN_MODE__NAME`, is an error. Until
  now it selected no run mode, and the program ran with the defaults.
- `Config::deny_unused` finds a misspelled key in a file when a variable or a flag overrides the
  table around it, and the program reads that table as a string. Until now, reading the text of the
  override counted for the whole table.
- The Python package takes any text in `env`, whatever the locale. Until now, text outside of ASCII
  was an error in the `C` locale, even in a variable that sets nothing. In a locale with an encoding
  other than UTF-8 and ASCII, a copy of `os.environ` now counts as the text that Python shows.
  Without `env`, the variables of the process are UTF-8 as before.
- In the Python package, text that is not valid Unicode is an `InvalidOverrideError` if it sets a
  value, and is ignored otherwise. Until now, some of it was a `UnicodeEncodeError`. That has all of
  the text in it, so a secret could end up in a log.

## [0.4.0] - 2026-12-25

### Added

- `Config::origin_at`, which says where a key and its value come from. It does not show the value or
  count it as read.
- `Config::extract_seed` and `Config::extract_at_seed`, for programs that learn only when they run
  what to read.
- A [package for Python](https://github.com/GrantSparks/grafton-config/tree/main/python), with typed
  reads, dataclasses, origins, and an exception for every kind of error.

### Changed

- At most 100 tables, arrays and references can lead to a value. Until now references did not count,
  so a chain of them could have any length. If one leads past the limit, the error is the new
  `Error::TooDeep`.
- The error for a loop also names the tables and arrays that it goes through: `s.x` -> `s` -> `s.x`
  and not `s.x` -> `s.x`.
- When a configuration has several mistakes, a different one can be reported first.
- The `Debug` output of a `Config` lists a copied table or array as one entry.
- A reference to a table or an array shares its contents instead of copying them, and so does a
  clone of a `Config`.

### Fixed

- A file of 2 KB could overflow the stack, which ends the process, and one of 520 bytes could take
  2 GiB of memory. Both had references to tables or arrays that refer to others in turn.

## [0.3.0] - 2026-12-24

A rewrite. It merges every layer first, then resolves references, and fills in Rust types last.
Version 0.2 filled in the types first, so a reference could only reach a key that the type had, and
only produce text.

### Upgrading from 0.2

| 0.2 | 0.3 |
| --- | --- |
| `load_config_from_dir::<T>(dir)` | `Loader::new(dir).load()?.extract::<T>()` |
| `impl TokenExpandingConfig for T {}` | Nothing. `T` needs only `Deserialize` |
| `GraftonConfig` and `GraftonConfigProvider` | A `run_mode` field in `T`, if the program needs it |
| `run_mode` in `{run_mode}.toml` or `local.toml` | An error. Of the files, only `default.toml` can set it |
| `local.toml` loads before `{run_mode}.toml` | It loads after it, so one machine can override a mode |
| `\${name}` for a literal `${name}` | `$${name}`. A backslash is ordinary text |
| `${name}` stays as it is if `name` is undefined | It is an error |

Rust 1.88 or later is required.

### Added

- Environment variables as a layer, with `Loader::env_prefix` or by exact name with
  `Loader::env_var`.
- Values from the program as the last layer, such as command-line flags, with `Loader::set`.
- `Config::extract_at`, so that each part of a program can read its own struct.
- `Config::deny_unused`, which finds misspelled keys and variables.
- `run_mode` in `default.toml` selects a mode when nothing else does, and another variable than
  `RUN_MODE` can be tied to it.
- `"${key}"` alone keeps the type of its target, including tables and arrays.
- References to keys with a dot in them, such as `${clients.'example.com'.id}`.

### Changed

- Errors say where a value comes from: file, line and column, or the variable or flag. Except for
  errors in the syntax of a file, they also name the key. They never show the value.
- A missing `default.toml` is an error, and so is a selected mode without a file.

### Fixed

- Loading no longer changes the environment of the process.
