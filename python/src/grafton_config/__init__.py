"""Typed, layered TOML configuration whose values can refer to each other.

    config = Loader("config", env_prefix="APP").load()
    port = config.read("server.port", int)
    config.deny_unused()

Everything about it is at https://github.com/GrantSparks/grafton-config/tree/main/python.
"""

import os
from collections.abc import Mapping
from typing import Final, TypeVar, final, overload

from grafton_config import _model, _native
from grafton_config.errors import ConfigError
from grafton_config.origins import (
    FileOrigin,
    Origin,
    ProgramOrigin,
    Provenance,
    VariableOrigin,
)

__all__ = [
    "Config",
    "ConfigError",
    "FileOrigin",
    "Loader",
    "Origin",
    "ProgramOrigin",
    "Provenance",
    "VariableOrigin",
]

__version__: Final = _native.VERSION
__build__: Final = _native.BUILD
"""The Rust compiler and the platform of this build."""

_T = TypeVar("_T")


def _environment() -> list[tuple[str, str]]:
    """The variables of the process. Meanwhile, another thread can remove some of them."""
    texts = ((name, os.environ.get(name)) for name in list(os.environ))
    return [(_utf8(name), _utf8(text)) for name, text in texts if text is not None]


def _utf8(text: str) -> str:
    """Reads what the system has for `text` as UTF-8. Python has read it as the locale says."""
    if not os.supports_bytes_environ:
        return text
    try:
        return os.fsencode(text).decode("utf-8", "surrogateescape")
    except UnicodeEncodeError:
        # This is not from the system. The program has put something else in place of `os.environ`.
        return text


@final
class Loader:
    """Loads a directory of TOML files, and optionally environment variables, into a `Config`.

    Each layer overrides the ones before it: `default.toml`, the file of the run mode, `local.toml`,
    environment variables, and what `set` gives.
    """

    def __init__(
        self,
        directory: str | os.PathLike[str],
        *,
        run_mode: str | None = None,
        env_prefix: str | None = None,
        env_vars: Mapping[str, str] | None = None,
        env: Mapping[str, str] | None = None,
    ) -> None:
        """Nothing is read before `load`.

        `run_mode` selects a run mode, over any variable and `default.toml`.

        `env_prefix` lets environment variables override values. With the prefix `APP`, the variable
        `APP_SERVER__PORT` sets `server.port`.

        `env_vars` lets variables with other names override values, such as `{"PORT":
        "server.port"}`. Of several names for one key, the first that is set counts.

        `env` is used in place of the environment of the process. An empty mapping has no variables
        in it, and `None` stands for `os.environ` at the time of `load`. The texts in a mapping
        count as they are. Those of the process are UTF-8, even if the locale says something else.
        """
        self._directory = os.fspath(directory)
        self._env_prefix = env_prefix
        self._env_vars = dict(env_vars or {})
        self._env = None if env is None else dict(env)
        self._overrides: list[tuple[str, str, str]] = []
        if run_mode is not None:
            self.set("run_mode", run_mode, "the run_mode argument")

    def set(self, key: str, text: str | os.PathLike[str], source: str) -> None:
        """Sets the value at `key`, over every other layer and over earlier calls.

        This is how command-line flags take part. The text is read in the way a variable's is, so a
        list is written as a TOML array, and a boolean as `true` or `false`. Error messages say that
        it came from `source`, such as `flag --port`.
        """
        self._overrides.append((key, os.fspath(text), source))

    def load(self) -> "Config":
        """Reads and merges every layer, then resolves references.

        Raises one of the `grafton_config.errors` if a required file is missing, a layer is
        malformed, or a reference cannot be resolved. Other threads can run meanwhile.
        """
        # Tools that report errors can show local variables, so none of them has the environment.
        config = _native.load(
            self._directory,
            self._env_prefix,
            list(self._env_vars.items()),
            _environment() if self._env is None else list(self._env.items()),
            self._overrides,
        )
        return Config(config)

    def __repr__(self) -> str:
        """Leaves out the texts given as `env` and to `set`, because they may be secret."""
        return (
            f"Loader({self._directory!r}, env_prefix={self._env_prefix!r},"
            f" env_vars={self._env_vars!r}, ...)"
        )


@final
class Config:
    """A loaded configuration: every layer merged and every reference resolved.

    `Loader.load` makes it. Each part of a program can read only the keys that it needs.
    """

    def __init__(self, native: _native.Config) -> None:
        self._native = native

    @overload
    def read(self, key: str, hint: type[str]) -> str: ...
    @overload
    def read(self, key: str, hint: type[bool]) -> bool: ...
    @overload
    def read(self, key: str, hint: type[int]) -> int: ...
    @overload
    def read(self, key: str, hint: type[float]) -> float: ...
    def read(self, key: str, hint: type[object]) -> object:
        """Reads the value at `key`, such as `server.port`, as `str`, `bool`, `int` or `float`.

        The type decides how the text of a variable is read. `007` is `7` as an `int`, and stays
        `"007"` as a `str`. An `int` is at least `-2**63` and less than `2**64`. Text that is
        something else and a number that does not fit are errors.

        Raises `errors.MissingKeyError` if nothing is defined there, `errors.MismatchError` if the
        value is something else, `errors.InvalidKeyError` if `key` is not written like one, and
        `TypeError` for any other type.
        """
        schema = _model.SCALARS.get(hint) if isinstance(hint, type) else None
        if schema is None:
            raise TypeError(f"{_model.shown(hint)} is not str, bool, int or float")
        return self._native.read(key, schema)

    def extract(self, cls: type[_T], *, key: str | None = None) -> _T:
        """Reads the value at `key`, or the whole configuration, into a dataclass.

        A field has the type `str`, `bool`, `int`, `float`, another dataclass, or `list[...]` or
        `dict[str, ...]` of these, and `cls` can be any of them too. The name of a field is its key,
        unless it has another one in `field(metadata={"grafton_config.key": "max-size"})`.

        If a key is not set, its field gets its default. Without a default, a field that can be
        `None` is `None`, and any other is a `MismatchError`, which has the key as its
        `missing_key`. A `key` that is not set is an error too, and so is a value that is set but
        wrong.

        Raises the same errors as `read`, and `TypeError` for a class that cannot be read. An
        exception from the constructor of a class is not changed, so it can show a value.

        The constructor of a class runs, and so does each annotation that is written as text. So
        `cls` has to be a class that you trust.
        """
        model = _model.model(cls)
        value: _T = model.build(self._native.read(key, model.schema))
        return value

    def origin_at(self, key: str) -> Provenance:
        """Says where `key` and its value come from.

        It does not show the value, and does not count as reading it. The two origins differ only
        if a reference like `"${defaults}"` is involved, which copies its target.

        Raises `errors.MissingKeyError` if nothing is defined there, and `errors.InvalidKeyError` if
        `key` is not written like one.
        """
        return Provenance(*self._native.origin_at(key))

    def deny_unused(self) -> None:
        """Checks that every value has been read, either by the program or by a reference.

        Call it after the last `read` and `extract` to catch misspelled keys and variables. Raises
        `errors.UnusedError` for the first value that nothing has read.

        Reading a variable such as `{ port = 1 }` as a `str` reads every key in that text, but not
        the other keys that the table has from the files.
        """
        self._native.deny_unused()

    def __repr__(self) -> str:
        """Lists keys and where they are written. Values are left out, because they may be secret."""
        return f"Config({self._native!r})"
