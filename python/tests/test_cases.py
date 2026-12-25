"""The cases in `tests/cases.toml` of the repository, which the crate has to pass too."""

import dataclasses
import json
import os
import tomllib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

import pytest

from grafton_config import Config, ConfigError, Loader, errors

NAMES = {
    "<bool>": "bool",
    "<int>": "int",
    "<float>": "float",
    "<str>": "str",
    "<list>": "list",
    "<run_mode>": "the run_mode argument",
}
"""What this package says where the cases have something in `<>`."""


@dataclass(frozen=True, slots=True)
class Server:
    host: str
    port: int
    secure: bool | None


@dataclass(frozen=True, slots=True)
class Client:
    name: str
    weight: float | None
    tags: list[str] | None
    max_size: int | None = field(metadata={"grafton_config.key": "max.size"})


@dataclass(frozen=True, slots=True)
class App:
    server: Server
    clients: list[Client] | None


SCALARS: dict[str, Any] = {"bool": bool, "int": int, "float": float, "str": str}
MODELS = {"App": App, "Server": Server, "Client": Client}


def cases() -> list[Any]:
    text = Path(__file__).parents[2].joinpath("tests", "cases.toml").read_text(encoding="utf-8")
    for name, ours in NAMES.items():
        text = text.replace(name, ours)
    groups = tomllib.loads(text).items()
    return [pytest.param(case, id=name) for name, cases in groups for case in cases]


def read(config: Config, name: str, key: str | None) -> object:
    if key is not None and name in SCALARS:
        return config.read(key, SCALARS[name])
    return table(config.extract(MODELS[name], key=key))


def table(value: Any) -> Any:
    """Writes an object as the cases do, which is without the keys that are not set."""
    if isinstance(value, list):
        return [table(item) for item in value]
    if not dataclasses.is_dataclass(value):
        return value
    fields = dataclasses.fields(value)
    entries = [
        (f.metadata.get("grafton_config.key", f.name), getattr(value, f.name)) for f in fields
    ]
    return {key: table(item) for key, item in entries if item is not None}


def exact(value: object) -> str:
    """Unlike the values themselves, `1`, `1.0` and `True` differ in this."""
    return json.dumps(value, sort_keys=True)


@pytest.mark.parametrize("case", cases())
def test_case(case: dict[str, Any], tmp_path: Path) -> None:
    def short(value: object) -> str:
        return str(value).replace(f"{tmp_path}{os.sep}", "")

    def failure(error: ConfigError) -> dict[str, str]:
        name = type(error).__name__.removeprefix("Config").removesuffix("Error")
        return {name: short(error)}

    for name, text in case["files"].items():
        (tmp_path / name).write_text(text, encoding="utf-8", newline="\n")
    loader = Loader(
        tmp_path,
        run_mode=case.get("run_mode"),
        env_prefix="APP",
        env_vars=dict(case.get("env_vars", [])),
        env=case.get("env", {}),
    )
    for key, text, source in case.get("set", []):
        loader.set(key, text, source)
    if "error" in case:
        with pytest.raises(ConfigError) as raised:
            loader.load()
        assert failure(raised.value) == case["error"]
        return

    config = loader.load()
    for step in case["steps"]:
        match step:
            case {"read": name, "error": expected}:
                with pytest.raises(ConfigError) as raised:
                    read(config, name, step.get("at"))
                assert failure(raised.value) == expected
            case {"read": name, "value": expected}:
                assert exact(read(config, name, step.get("at"))) == exact(expected)
            case {"origin": key, "is": expected}:
                found = config.origin_at(key)
                assert [short(found.key_origin), short(found.value_origin)] == expected
            case {"unused": ""}:
                config.deny_unused()
            case {"unused": expected}:
                with pytest.raises(errors.UnusedError) as unused:
                    config.deny_unused()
                assert short(unused.value) == f"{expected} is set, but nothing reads it"
            case _:
                pytest.fail(f"unknown step {step}")
