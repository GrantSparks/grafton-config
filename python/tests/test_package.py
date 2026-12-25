"""The package as it is installed."""

import re
import sys
import tomllib
from importlib.metadata import distribution
from pathlib import Path

import grafton_config

REPOSITORY = Path(__file__).resolve().parents[2]
INSTALLED = Path(grafton_config.__file__).resolve().parent


def test_these_tests_use_the_installed_package() -> None:
    assert INSTALLED.is_relative_to(Path(sys.prefix).resolve())
    assert not INSTALLED.is_relative_to(REPOSITORY)


def test_the_version_is_that_of_the_crate() -> None:
    crate = tomllib.loads((REPOSITORY / "Cargo.toml").read_text(encoding="utf-8"))
    assert grafton_config.__version__ == crate["package"]["version"]
    assert distribution("grafton-config").version == crate["package"]["version"]


def test_a_wheel_says_what_built_it() -> None:
    assert re.fullmatch(r"rustc \d+\.\d+\.\d+.* for \S+", grafton_config.__build__)


def test_a_wheel_has_its_types_and_its_licence() -> None:
    assert (INSTALLED / "py.typed").is_file()
    licence = distribution("grafton-config").read_text("licenses/LICENSE")
    assert licence == (REPOSITORY / "LICENSE").read_text(encoding="utf-8")
