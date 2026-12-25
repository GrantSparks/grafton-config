"""Two parts of a program each read what they need from one configuration.

Run it with `python examples/parts.py`, then again with `RUN_MODE=prod`, `APP_SERVER__PORT=1` or the
misspelled `APP_SERVER__PROT=1`. The Rust example `basic` reads the same files.
"""

import sys
from dataclasses import dataclass
from pathlib import Path

from grafton_config import ConfigError, Loader

DIRECTORY = Path(__file__).parents[2] / "examples" / "config"


@dataclass(frozen=True, slots=True)
class Address:
    """What the health check needs."""

    host: str
    port: int


@dataclass(frozen=True, slots=True)
class Database:
    """What the connection pool needs."""

    url: str
    connections: int = 5


def main() -> None:
    config = Loader(DIRECTORY, env_prefix="APP").load()
    address = config.extract(Address, key="server")
    database = config.extract(Database, key="server")
    # Every part has read its keys by now, so any other key is a mistake.
    config.deny_unused()
    print(address)
    print(database)
    print("The port comes from", config.origin_at("server.port").value_origin)


if __name__ == "__main__":
    try:
        main()
    except ConfigError as error:
        sys.exit(str(error))
