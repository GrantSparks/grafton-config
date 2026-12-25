"""What a type checker sees. Mypy has to accept this file, and to see a mistake where one is marked."""

from dataclasses import dataclass
from typing import assert_type

import pytest
from conftest import Load

from grafton_config import FileOrigin


@dataclass
class Server:
    port: int


def test_a_read_has_the_type_that_was_asked_for(load: Load) -> None:
    config = load("s = 'x'\nb = true\ni = 1\nf = 1.5")
    assert_type(config.read("s", str), str)
    assert_type(config.read("b", bool), bool)
    assert_type(config.read("i", int), int)
    assert_type(config.read("f", float), float)
    with pytest.raises(TypeError):
        config.read("i", bytes)  # type: ignore[arg-type]


def test_a_model_has_its_own_type(load: Load) -> None:
    config = load("server = { port = 1 }\nservers = [{ port = 1 }]")
    assert_type(config.extract(Server, key="server"), Server)
    assert_type(config.extract(list[Server], key="servers"), list[Server])
    with pytest.raises(TypeError):
        config.extract(Server, "server")  # type: ignore[call-arg]


def test_an_origin_can_be_told_apart(load: Load) -> None:
    origin = load("a = 1").origin_at("a").value_origin
    assert isinstance(origin, FileOrigin)
    assert_type(origin.line, int)
