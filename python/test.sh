#!/usr/bin/env bash
# Tests the package as a program gets it: installed from a wheel, and away from this checkout.
#
#   python/test.sh          Builds a wheel for development. Checks types and formatting too.
#   python/test.sh FOLDER   Takes the wheel for this platform from the folder. Needs no Rust.
#
# It needs uv. `UV_PYTHON=3.12 python/test.sh` uses only that version of Python.
set -euo pipefail

# The oldest and the newest one that are supported.
versions=${UV_PYTHON:-3.11 3.15}

wheels=${1:+$(cd "$1" && pwd)}
package=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export VIRTUAL_ENV=$work/venv UV_PROJECT_ENVIRONMENT=$work/venv
# On Windows, programs are in the second of these.
export PATH=$VIRTUAL_ENV/bin:$VIRTUAL_ENV/Scripts:$PATH

install_wheel() {
  uv pip install --no-deps --no-index --only-binary :all: --find-links "$wheels" grafton-config
}

cd "$package"
if [ $# -eq 0 ]; then
  export UV_PYTHON=${versions%% *}
  uv sync --locked --only-group dev
  ruff check
  ruff format --check
  wheels=$work/wheels
  maturin build --locked --out "$wheels"
  install_wheel
  mypy tests examples
  mypy --package grafton_config
  stubtest grafton_config._native
fi

# If the environment has another version of Python, uv replaces it.
for UV_PYTHON in $versions; do
  export UV_PYTHON
  uv sync --locked --only-group test
  install_wheel
  (cd "$work" && pytest "$package/tests")
done
