# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
