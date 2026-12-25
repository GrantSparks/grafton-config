"""Every error of the crate is an exception with the same fields. The shared cases check messages."""

import copy
import dataclasses
import pickle
import traceback
from pathlib import Path
from typing import Any

import pytest

from grafton_config import ConfigError, FileOrigin, Loader, ProgramOrigin, VariableOrigin, errors

DEFAULT = Path("config", "default.toml")
FLAG = ProgramOrigin("flag --key")


def at(line: int, column: int, path: Path = DEFAULT) -> FileOrigin:
    return FileOrigin(str(path), line, column)


def files(default: str, **others: str) -> dict[str, str]:
    return {"default.toml": default, **{f"{name}.toml": text for name, text in others.items()}}


CHAIN = "".join(f'k{i:03} = "${{k{i + 1:03}}}"\n' for i in range(100)) + "k100 = 1"

# The files, a value that the program sets, the error, and its fields without the message.
ERRORS: list[tuple[dict[str, str], tuple[str, str] | None, type[ConfigError], dict[str, Any]]] = [
    ({}, None, errors.MissingDefaultError, {"path": DEFAULT}),
    (
        files(""),
        ("run_mode", "prdo"),
        errors.MissingRunModeError,
        {"mode": "prdo", "origin": FLAG, "path": Path("config", "prdo.toml")},
    ),
    (files("run_mode = 1"), None, errors.InvalidRunModeError, {"origin": at(1, 12)}),
    (
        files("", local="run_mode = 'x'"),
        None,
        errors.MisplacedRunModeError,
        {"origin": at(1, 12, Path("config", "local.toml"))},
    ),
    (files("a = = 1"), None, errors.ConfigSyntaxError, {"origin": at(1, 5)}),
    (
        files("a = 'hunter2'"),
        ("a.b", "hunter2"),
        errors.InvalidOverrideError,
        {"key": ("a", "b"), "origin": FLAG},
    ),
    (
        files("url = 'hunter2${server.hsot}'"),
        None,
        errors.UndefinedReferenceError,
        {"key": ("url",), "target": ("server", "hsot"), "origin": at(1, 7)},
    ),
    (
        files("'a.b' = { c = 'hunter2${d}' }\nd = \"${'a.b'.c}\""),
        None,
        errors.ReferenceCycleError,
        {"chain": (("a.b", "c"), ("d",), ("a.b", "c")), "origin": at(1, 15)},
    ),
    (files(CHAIN), None, errors.TooDeepError, {"key": ("k100",), "origin": at(101, 8)}),
    (
        files("a = 'hunter2${b}'\nb = ['hunter2']"),
        None,
        errors.NotTextError,
        {"key": ("a",), "target": ("b",), "origin": at(1, 5)},
    ),
    (
        files("a = [{ b = 'hunter2' }]"),
        None,
        errors.MismatchError,
        {"key": ("a", "0", "b"), "origin": at(1, 12), "missing_key": None},
    ),
    (
        files("a = 1\n[b]\n'c.d' = 'hunter2'"),
        None,
        errors.UnusedError,
        {"key": ("b",), "origin": at(2, 1)},
    ),
    (files("b = 1"), None, errors.MissingKeyError, {"key": ("a", "0", "b")}),
    (files(""), ("a..b", "hunter2"), errors.InvalidKeyError, {"text": "a..b"}),
]


@pytest.mark.parametrize(("texts", "override", "kind", "fields"), ERRORS)
def test_an_error_has_the_fields_of_the_crate(
    texts: dict[str, str],
    override: tuple[str, str] | None,
    kind: type[ConfigError],
    fields: dict[str, Any],
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.chdir(tmp_path)
    Path("config").mkdir()
    for name, text in texts.items():
        Path("config", name).write_text(text)
    loader = Loader("config", env={"PASSWORD": "hunter2"})
    if override:
        loader.set(*override, FLAG.name)
    with pytest.raises(ConfigError) as raised:
        config = loader.load()
        if kind is errors.UnusedError:
            config.read("a", int)
            config.deny_unused()
        config.read("a.0.b", int)

    error = raised.value
    assert type(error) is kind
    names = [field.name for field in dataclasses.fields(error)]
    assert {name: getattr(error, name) for name in names} == {"message": str(error), **fields}
    assert "hunter2" not in repr((error, error.args))
    assert (error.__cause__, error.__context__) == (None, None)
    # Tools that report errors can show the variables of every function.
    stack = traceback.TracebackException.from_exception(error, capture_locals=True).stack
    assert "hunter2" not in str([frame.locals for frame in stack if frame.filename != __file__])
    # A process pool passes errors on like this.
    for other in [pickle.loads(pickle.dumps(error)), copy.copy(error)]:
        assert (type(other), repr(other)) == (kind, repr(error))


def test_a_file_that_cannot_be_read_says_why(tmp_path: Path) -> None:
    path = tmp_path / "default.toml"
    path.mkdir()
    with pytest.raises(errors.ReadError) as raised:
        Loader(tmp_path).load()
    assert raised.value.path == path
    assert isinstance(raised.value.__cause__, OSError)


def test_every_error_is_tested() -> None:
    tested = {kind for _, _, kind, _ in ERRORS} | {errors.ReadError}
    assert tested == set(ConfigError.__subclasses__())


def test_origins_read_like_messages() -> None:
    origin = at(3, 8)
    assert (str(origin), origin.path) == (f"{DEFAULT}:3:8", DEFAULT)
    assert str(VariableOrigin("APP_PORT")) == "environment variable APP_PORT"
    assert str(FLAG) == "flag --key"
    # The same name can be that of a variable and of something in the program.
    assert len({VariableOrigin("x"), ProgramOrigin("x")}) == 2
