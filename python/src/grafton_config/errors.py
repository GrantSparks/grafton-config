"""What can be wrong with a configuration.

Messages name keys, positions and the run mode. They never show any other value from the
configuration, because it may be secret, and neither do the fields of an error or its cause.

A class that cannot be read is not one of these, but a `TypeError`. Neither is an exception from the
constructor of a class. It is not changed, so it can show a value.
"""

from dataclasses import dataclass
from pathlib import Path
from typing import TypeAlias

from grafton_config.origins import Origin

Key: TypeAlias = tuple[str, ...]
"""The table keys and array indexes that lead to a value, outermost first."""


@dataclass(eq=False)
class ConfigError(Exception):
    """Why a configuration could not be loaded or read."""

    message: str

    def __str__(self) -> str:
        return self.message


@dataclass(eq=False)
class ReadError(ConfigError):
    """A file exists but could not be read. The cause of this error says why."""

    path: Path


@dataclass(eq=False)
class MissingDefaultError(ConfigError):
    """`default.toml` does not exist."""

    path: Path


@dataclass(eq=False)
class MissingRunModeError(ConfigError):
    """The selected run mode has no file."""

    mode: str
    origin: Origin
    """What selected it."""
    path: Path
    """Where the file should be."""


@dataclass(eq=False)
class InvalidRunModeError(ConfigError):
    """The run mode cannot name a file."""

    origin: Origin


@dataclass(eq=False)
class MisplacedRunModeError(ConfigError):
    """`local.toml` or the file of a run mode sets `run_mode`."""

    origin: Origin


@dataclass(eq=False)
class ConfigSyntaxError(ConfigError):
    """A file or the name of an environment variable is malformed."""

    origin: Origin


@dataclass(eq=False)
class InvalidOverrideError(ConfigError):
    """A value from an environment variable or the program cannot be set."""

    key: Key
    origin: Origin


@dataclass(eq=False)
class UndefinedReferenceError(ConfigError):
    """A reference points at nothing."""

    key: Key
    """The value holding the reference."""
    target: Key
    """What it refers to."""
    origin: Origin


@dataclass(eq=False)
class ReferenceCycleError(ConfigError):
    """References form a loop."""

    chain: tuple[Key, ...]
    """The keys in the loop. It starts with a reference, and ends with the same one again."""
    origin: Origin
    """Where the first key is written."""


@dataclass(eq=False)
class TooDeepError(ConfigError):
    """More than 100 tables, arrays and references lead to a value."""

    key: Key
    origin: Origin


@dataclass(eq=False)
class NotTextError(ConfigError):
    """A table or an array is used inside text."""

    key: Key
    """The value holding the reference."""
    target: Key
    """What it refers to."""
    origin: Origin


@dataclass(eq=False)
class MismatchError(ConfigError):
    """A value is not what a type hint asks for."""

    key: Key
    """The value. This is empty for the whole configuration."""
    origin: Origin
    missing_key: str | None = None
    """The key that the table lacks, if that is what is wrong. A dot in it has no meaning."""


@dataclass(eq=False)
class UnusedError(ConfigError):
    """Nothing has read a value, so its key may be misspelled."""

    key: Key
    origin: Origin


@dataclass(eq=False)
class MissingKeyError(ConfigError):
    """The key that the program asked for is not defined."""

    key: Key


@dataclass(eq=False)
class InvalidKeyError(ConfigError):
    """The program named a key that is not written like one."""

    text: str
