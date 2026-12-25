"""The part that is written in Rust, in `python/rust`."""

from typing import ClassVar, Final, final

from grafton_config.origins import Origin

__all__ = ["BUILD", "VERSION", "Config", "Schema", "load"]

VERSION: Final[str]
BUILD: Final[str]

def load(
    directory: str,
    env_prefix: str | None,
    env_vars: list[tuple[str, str]],
    env: list[tuple[str, str]],
    overrides: list[tuple[str, str, str]],
) -> Config: ...

@final
class Config:
    def read(self, key: str | None, schema: Schema) -> object: ...
    def origin_at(self, key: str) -> tuple[Origin, Origin]: ...
    def deny_unused(self) -> None: ...

@final
class Schema:
    BOOL: ClassVar[Schema]
    INT: ClassVar[Schema]
    FLOAT: ClassVar[Schema]
    STR: ClassVar[Schema]
    @staticmethod
    def list_of(item: Schema) -> Schema: ...
    @staticmethod
    def dict_of(value: Schema) -> Schema: ...
    @staticmethod
    def table(name: str, fields: list[tuple[str, Schema, bool]]) -> Schema: ...
