#!/usr/bin/env bash
# Tests the package as a program gets it: installed from a wheel, and away from this checkout.
#
#   python/test.sh          Builds a wheel for development. Checks types and formatting too.
#   python/test.sh FOLDER   Takes the wheel for this platform from the folder. Needs no Rust.
#
# It needs uv. `UV_PYTHON=3.11 python/test.sh` selects another version of Python.
set -euo pipefail

wheels=${1:+$(cd "$1" && pwd)}
package=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export VIRTUAL_ENV=$work/venv UV_PROJECT_ENVIRONMENT=$work/venv
# On Windows, programs are in the second of these.
export PATH=$VIRTUAL_ENV/bin:$VIRTUAL_ENV/Scripts:$PATH

cd "$package"
if [ $# -eq 0 ]; then
  uv sync --locked --only-group dev
  ruff check
  ruff format --check
  wheels=$work/wheels
  maturin build --locked --out "$wheels"
else
  uv sync --locked --only-group test
fi
uv pip install --no-deps --no-index --only-binary :all: --find-links "$wheels" grafton-config

(cd "$work" && pytest "$package/tests")
if [ $# -eq 0 ]; then
  mypy tests examples
  mypy --package grafton_config
  stubtest grafton_config._native
fi
