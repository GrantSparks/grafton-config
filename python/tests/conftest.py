import faulthandler
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any, TypeAlias

import pytest

from grafton_config import Config, Loader

Load: TypeAlias = Callable[..., Config]


@pytest.fixture
def deadline() -> Iterator[None]:
    """Ends the whole run if a mistake makes the test take forever."""
    faulthandler.dump_traceback_later(20, exit=True)
    yield
    faulthandler.cancel_dump_traceback_later()


@pytest.fixture
def load(tmp_path: Path) -> Load:
    """Loads one file, and variables with the prefix `APP`, which `env` has to list."""

    def load(default: str, env: dict[str, str] | None = None, **options: Any) -> Config:
        (tmp_path / "default.toml").write_text(default, encoding="utf-8")
        return Loader(tmp_path, env_prefix="APP", env=env or {}, **options).load()

    return load
