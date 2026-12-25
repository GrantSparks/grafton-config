"""Where keys and values are written."""

from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True, slots=True)
class Origin:
    """Where something is written. Its text is what messages say."""

    name: str
    """The path of the file, the name of the variable, or the source given to `Loader.set`."""

    def __str__(self) -> str:
        return self.name


@dataclass(frozen=True, slots=True)
class FileOrigin(Origin):
    """A position in a TOML file. Lines and columns start at 1, and a column is a character."""

    line: int
    column: int

    def __str__(self) -> str:
        return f"{self.name}:{self.line}:{self.column}"

    @property
    def path(self) -> Path:
        """The file."""
        return Path(self.name)


@dataclass(frozen=True, slots=True)
class VariableOrigin(Origin):
    """An environment variable."""

    def __str__(self) -> str:
        return f"environment variable {self.name}"


@dataclass(frozen=True, slots=True)
class ProgramOrigin(Origin):
    """The program itself, under the name given to `Loader.set`."""


@dataclass(frozen=True, slots=True)
class Provenance:
    """Where a key and its value come from, according to `Config.origin_at`."""

    key_origin: Origin
    """Where the key is set. For a key inside a copy, this is the reference that made the copy."""

    value_origin: Origin
    """Where the value is written. For a copy, this is the original."""
