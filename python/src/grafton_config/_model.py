"""Turns type hints into what Rust has to read, and what it has read into objects."""

import builtins
import dataclasses
import sys
import types
import typing
from collections.abc import Callable
from dataclasses import MISSING
from typing import Any, Final

from grafton_config._native import Schema

KEY: Final = "grafton_config.key"
"""The entry in the metadata of a field that names its key, if that is not the name of the field."""

SCALARS: Final[dict[object, Schema]] = {
    str: Schema.STR,
    bool: Schema.BOOL,
    int: Schema.INT,
    float: Schema.FLOAT,
}

Scope = tuple[dict[str, Any], dict[str, Any]]
"""The names of a class, and those of its module."""


@dataclasses.dataclass(frozen=True, slots=True)
class Model:
    schema: Schema
    build: Callable[[Any], Any]
    """Makes the object from what was read with the schema."""


def model(hint: object) -> Model:
    """Describes what `hint` asks for."""
    return _model(hint, "", {})


def shown(hint: object) -> str:
    """What messages call `hint`. An object in place of its class can have secrets in it."""
    if dataclasses.is_dataclass(hint) and not isinstance(hint, type):
        return f"an object of the class {type(hint).__name__}"
    return repr(hint)


def _model(hint: Any, path: str, classes: dict[type, Model | None]) -> Model:
    """`path` says where the hint is written, such as `App.server`.

    `classes` has the model of each class that is described already, and `None` for the classes that
    the hint is inside.
    """
    if isinstance(hint, type) and hint in SCALARS:
        return Model(SCALARS[hint], lambda value: value)
    if isinstance(hint, type) and dataclasses.is_dataclass(hint):
        return _table(hint, path or hint.__name__, classes)
    match typing.get_origin(hint), typing.get_args(hint):
        case builtins.list, (item,):
            items = _model(item, path, classes)
            schema = Schema.list_of(items.schema)
            return Model(schema, lambda read: [items.build(value) for value in read])
        case builtins.dict, (builtins.str, item):
            items = _model(item, path, classes)
            schema = Schema.dict_of(items.schema)
            return Model(schema, lambda read: {key: items.build(read[key]) for key in read})
        case typing.Union | types.UnionType, (item, types.NoneType) | (types.NoneType, item):
            # TOML has no null, so what is there is never `None`.
            return _model(item, path, classes)
    place = f"{path}: " if path else ""
    raise TypeError(
        f"{place}{shown(hint)} is not supported; it has to be str, bool, int, float, a dataclass,"
        " list[...] or dict[str, ...], or one of them or None"
    )


def _table(cls: type, path: str, classes: dict[type, Model | None]) -> Model:
    if cls in classes:
        known = classes[cls]
        if known is None:
            raise TypeError(f"{path}: {cls.__name__} contains itself")
        return known
    classes[cls] = None
    fields: dict[str, tuple[str, Model]] = {}
    schemas = []
    nullable = []
    scopes = _scopes(cls)
    for field in dataclasses.fields(cls):
        if not field.init:
            continue
        place = f"{path}.{field.name}"
        key = field.metadata.get(KEY, field.name)
        if not isinstance(key, str):
            raise TypeError(f"{place}: the key in its metadata is not a string")
        if key in fields:
            raise TypeError(f"{place}: {fields[key][0]} has the key {key!r} too")
        hint = _hint(field, scopes[field], place)
        inner = _model(hint, place, classes)
        fields[key] = field.name, inner
        required = field.default is MISSING and field.default_factory is MISSING
        if required and types.NoneType in typing.get_args(hint):
            nullable.append(field.name)
            required = False
        schemas.append((key, inner.schema, required))

    def build(read: dict[str, Any]) -> Any:
        arguments = dict.fromkeys(nullable)
        for key, (name, inner) in fields.items():
            if key in read:
                arguments[name] = inner.build(read[key])
        return cls(**arguments)

    table = Model(Schema.table(cls.__name__, schemas), build)
    classes[cls] = table
    return table


def _scopes(cls: type) -> dict[dataclasses.Field[Any], Scope]:
    """What the names in the annotation of each field can mean.

    That depends on the class that the annotation is written in. To look for it field by field would
    go through all of the fields each time.
    """
    scopes: dict[dataclasses.Field[Any], Scope] = {}
    for base in reversed(cls.__mro__):
        if dataclasses.is_dataclass(base):
            module = getattr(sys.modules.get(base.__module__), "__dict__", {})
            scope = dict(vars(base)), module
            for field in dataclasses.fields(base):
                # A class also has the fields of its bases, which came first.
                scopes.setdefault(field, scope)
    return scopes


def _hint(field: dataclasses.Field[Any], scope: Scope, path: str) -> Any:
    """Resolves the annotation of one field.

    Resolving all of them at once would also need those that are not read, which can have names that
    exist only for type checkers. An error would not say which one it is about, either.
    """
    annotated = types.SimpleNamespace(__annotations__={field.name: field.type})
    try:
        # As in `get_type_hints` for a class, a name of the module hides one of the class.
        return typing.get_type_hints(annotated, *scope)[field.name]
    except Exception as error:
        raise TypeError(f"{path}: {error}") from error
