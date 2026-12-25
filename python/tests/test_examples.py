"""The code that people start from."""

import os
import re
import runpy
import subprocess
import sys
from pathlib import Path

import pytest

PACKAGE = Path(__file__).parents[1]
CONFIG = PACKAGE.parent / "examples" / "config"


def example(**variables: str) -> subprocess.CompletedProcess[str]:
    env = {name: text for name, text in os.environ.items() if name != "RUN_MODE"}
    command = [sys.executable, str(PACKAGE / "examples" / "parts.py")]
    env |= variables
    return subprocess.run(command, env=env, capture_output=True, text=True, check=False)


def test_the_example_reads_two_models() -> None:
    result = example()
    assert result.stdout.splitlines() == [
        "Address(host='localhost', port=5432)",
        "Database(url='postgresql://localhost:5432/mydb', connections=5)",
        f"The port comes from {CONFIG / 'default.toml'}:3:8",
    ]
    result = example(RUN_MODE="prod", APP_SERVER__PORT="007")
    assert result.stdout.splitlines() == [
        "Address(host='db.example.com', port=7)",
        "Database(url='postgresql://db.example.com:007/mydb', connections=5)",
        "The port comes from environment variable APP_SERVER__PORT",
    ]


def test_the_example_finds_a_misspelled_variable() -> None:
    result = example(APP_SERVER__PROT="1")
    assert (result.returncode, result.stdout) == (1, "")
    unused = "environment variable APP_SERVER__PROT: `server.prot` is set, but nothing reads it"
    assert result.stderr.strip() == unused


def test_the_code_in_the_readme_works(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    readme = (PACKAGE / "README.md").read_text(encoding="utf-8")
    blocks = re.findall(r"```(\w+)\n(.*?)```", readme, re.DOTALL)
    # The README shows the file that its code reads here.
    default = (CONFIG / "default.toml").read_text(encoding="utf-8")
    assert ("toml", f"# config/default.toml\n{default}") in blocks
    program = tmp_path / "readme.py"
    code = [text for language, text in blocks if language == "python"]
    program.write_text("\n".join(code), encoding="utf-8")
    monkeypatch.chdir(CONFIG.parent)
    monkeypatch.delenv("RUN_MODE", raising=False)
    runpy.run_path(str(program), run_name="__main__")
