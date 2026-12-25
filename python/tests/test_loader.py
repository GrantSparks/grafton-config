"""What is special about loading and reading in Python."""

import os
import subprocess
import sys
import threading
from collections import UserDict
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import pytest
from conftest import Load

from grafton_config import Loader, errors


def test_a_directory_can_be_a_path_or_text(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    (tmp_path / "default.toml").write_text("a = 1")
    monkeypatch.chdir(tmp_path.parent)
    directories: list[str | Path] = [tmp_path, str(tmp_path), Path(tmp_path.name)]
    for directory in directories:
        assert Loader(directory, env={}).load().read("a", int) == 1


def test_the_environment_is_only_read(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    (tmp_path / "default.toml").write_text("port = 1")
    loader = Loader(tmp_path, env_prefix="GRAFTON_CONFIG_TEST")
    without = Loader(tmp_path, env_prefix="GRAFTON_CONFIG_TEST", env={})
    # It counts as it is when the files are loaded.
    monkeypatch.setenv("GRAFTON_CONFIG_TEST_PORT", "2")
    before = dict(os.environ)
    assert loader.load().read("port", int) == 2
    assert dict(os.environ) == before
    # An empty environment is not the same as none.
    assert without.load().read("port", int) == 1


class Environment(UserDict[str, str]):
    """The variables of a process, one of which another thread has just removed."""

    def __iter__(self) -> Iterator[str]:
        return iter(["GONE", *self.data])


def test_other_threads_can_change_the_environment(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (tmp_path / "default.toml").write_text("port = 1")
    loader = Loader(tmp_path, env_vars={"PORT": "port"})
    with monkeypatch.context() as patch:
        patch.setattr(os, "environ", Environment(PORT="2"))
        assert loader.load().read("port", int) == 2


def test_no_prefix_lets_no_variable_in(tmp_path: Path) -> None:
    (tmp_path / "default.toml").write_text("port = 1")
    assert Loader(tmp_path, env={"APP_PORT": "2", "_PORT": "2"}).load().read("port", int) == 1


def test_a_loader_keeps_what_it_was_given(tmp_path: Path) -> None:
    (tmp_path / "default.toml").write_text("port = 1")
    env, env_vars = {"PORT": "2"}, {"PORT": "port"}
    loader = Loader(tmp_path, env=env, env_vars=env_vars)
    env["PORT"] = "3"
    env_vars.clear()
    assert loader.load().read("port", int) == 2
    # It can be used again, and with more values.
    loader.set("port", "4", "the test")
    assert loader.load().read("port", int) == 4


def test_the_run_mode_argument_beats_everything_before_it(tmp_path: Path) -> None:
    (tmp_path / "default.toml").write_text("run_mode = 'dev'")
    (tmp_path / "prod.toml").write_text("")
    loader = Loader(tmp_path, run_mode="prod", env={"RUN_MODE": "test"})
    assert loader.load().read("run_mode", str) == "prod"


def test_a_value_can_be_a_path(tmp_path: Path) -> None:
    (tmp_path / "default.toml").write_text("file = '${dir}/x'")
    loader = Loader(tmp_path, env={})
    loader.set("dir", tmp_path, "the test")
    assert loader.load().read("file", str) == f"{tmp_path}/x"


@pytest.mark.skipif(os.name == "nt", reason="variables and flags are Unicode on Windows")
def test_only_our_texts_must_be_utf8(load: Load, tmp_path: Path) -> None:
    bad = os.fsdecode(b"\xff")
    load("", {bad: bad})
    with pytest.raises(errors.InvalidOverrideError):
        load("", {"APP_PASSWORD": bad})
    loader = Loader(tmp_path, env={})
    loader.set("password", bad, "flag --password")
    with pytest.raises(errors.InvalidOverrideError) as raised:
        loader.load()
    assert str(raised.value) == "flag --password: `password` is not valid UTF-8"


JÖRG = """
import sys
from grafton_config import Loader
loader = Loader(sys.argv[1], env={})
loader.set("name", "J\\xf6rg", "the test")
assert loader.load().read("name", str) == "J\\xf6rg"
"""


def test_text_from_the_program_does_not_depend_on_the_locale(tmp_path: Path) -> None:
    (tmp_path / "default.toml").write_text("")
    ascii_only = {"LC_ALL": "C", "PYTHONCOERCECLOCALE": "0", "PYTHONUTF8": "0"}
    command = [sys.executable, "-c", JÖRG, str(tmp_path)]
    subprocess.run(command, env=os.environ | ascii_only, check=True)


@pytest.mark.skipif(not hasattr(os, "mkfifo"), reason="needs a named pipe")
@pytest.mark.usefixtures("deadline")
def test_other_threads_run_while_a_file_is_read(tmp_path: Path) -> None:
    pipe = tmp_path / "default.toml"
    os.mkfifo(pipe)
    # Reading ends when this thread has written. If it cannot run, that takes forever.
    writer = threading.Thread(target=pipe.write_text, args=["a = 1"])
    writer.start()
    assert Loader(tmp_path, env={}).load().read("a", int) == 1
    writer.join()


def test_integers_have_the_range_of_the_crate(load: Load) -> None:
    for number in [2**64 - 1, 2**63, -(2**63)]:
        config = load(f"a = {number}", {"APP_B": str(number)})
        assert config.read("a", int) == config.read("b", int) == number
    for number in [2**64, -(2**63) - 1]:
        with pytest.raises(errors.ConfigSyntaxError, match="number is out of range"):
            load(f"a = {number}")
        with pytest.raises(errors.MismatchError, match="expected int, found a number that does"):
            load("", {"APP_B": str(number)}).read("b", int)


@dataclass
class Login:
    password: str


def test_only_scalars_can_be_read_without_a_model(load: Load) -> None:
    config = load("a = 1")
    hints: list[Any] = [bytes, list[int], int | None, None, "int", [int], Login("hunter2")]
    for hint in hints:
        with pytest.raises(TypeError, match="is not str, bool, int or float") as raised:
            config.read("a", hint)
        assert "hunter2" not in str(raised.value)
    with pytest.raises(errors.UnusedError):
        config.deny_unused()


def test_repr_has_no_values(load: Load, tmp_path: Path) -> None:
    env = {"APP_TOKEN": "hunter2", "PASS": "hunter2"}
    config = load("password = 'hunter2'", env, env_vars={"PASS": "pass"})
    assert "hunter2" not in repr(config)
    for shown in ["password", "default.toml:1:12", "environment variable APP_TOKEN"]:
        assert shown in repr(config)

    loader = Loader(tmp_path, run_mode="hunter2", env_prefix="APP", env=env, env_vars={"P": "p"})
    loader.set("pin", "hunter2", "flag --pin")
    assert (
        repr(loader) == f"Loader({str(tmp_path)!r}, env_prefix='APP', env_vars={{'P': 'p'}}, ...)"
    )
