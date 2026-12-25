"""Reading dataclasses. The shared cases compare them with structs in Rust."""

import copy
import pickle
from dataclasses import KW_ONLY, InitVar, dataclass, field, make_dataclass
from typing import TYPE_CHECKING, Annotated, Any, ClassVar, Optional

import pytest
from conftest import Load

from grafton_config import errors

if TYPE_CHECKING:
    from collections.abc import Callable


@dataclass(frozen=True, slots=True)
class Server:
    host: str
    port: int
    tags: list[str] = field(default_factory=list)


@dataclass
class Everything:
    name: str
    _: KW_ONLY
    servers: dict[str, "Server"]
    matrix: list[list[float]]
    limits: "Later"
    soft_limits: "Later | None"
    size: Annotated[int, "in bytes"] = field(metadata={"grafton_config.key": "max.size"})
    note: Optional[str]  # noqa: UP045
    count: int | None = 3
    label: str = field(init=False, default="made by the class")
    source: InitVar[str] = "the class"
    seen: list[str] = field(init=False)

    def __post_init__(self, source: str) -> None:
        self.seen = [self.name, source]


@dataclass
class Later:
    """The annotation of a field above names this class, which did not exist yet."""

    low: int
    high: int


def test_the_constructor_makes_the_object(load: Load) -> None:
    config = load(
        """
        name = "n"
        matrix = [[1, 2.5], []]
        "max.size" = 18446744073709551615
        label = "from the file"
        [servers.'example.com']
        host = "h"
        port = 1
        [limits]
        low = -9223372036854775808
        high = 18446744073709551615
        """
    )
    everything = config.extract(Everything)
    assert everything == Everything(
        "n",
        servers={"example.com": Server("h", 1, [])},
        matrix=[[1.0, 2.5], []],
        limits=Later(-(2**63), 2**64 - 1),
        soft_limits=None,
        size=2**64 - 1,
        note=None,
    )
    assert everything.seen == ["n", "the class"]
    # The constructor does not take this field, so it is not read.
    assert everything.label == "made by the class"
    with pytest.raises(errors.UnusedError, match="`label`"):
        config.deny_unused()


def test_text_is_read_as_the_field_says(load: Load) -> None:
    @dataclass
    class Number:
        port: int

    @dataclass
    class Text:
        port: str

    config = load("[server]\nport = 1\nhost = 'h'", {"APP_SERVER__PORT": "007"})
    assert config.extract(Number, key="server") == Number(7)
    assert config.extract(Text, key="server") == Text("007")
    with pytest.raises(errors.UnusedError) as raised:
        config.deny_unused()
    assert raised.value.key == ("server", "host")


def test_any_supported_type_can_be_extracted(load: Load) -> None:
    config = load("servers = [{ host = 'h', port = 1 }]\nlimits = { a = 1 }\nempty = {}")
    assert config.extract(list[Server], key="servers") == [Server("h", 1)]
    assert config.extract(dict[str, int], key="limits") == {"a": 1}
    assert config.extract(dict[str, Server], key="empty") == {}
    assert config.extract(int, key="limits.a") == 1
    config.deny_unused()


def test_a_default_is_for_a_key_that_is_not_set(load: Load) -> None:
    @dataclass
    class Model:
        nullable: int | None
        default: int | None = 3
        tags: list[str] = field(default_factory=lambda: ["new"])

    config = load("")
    one, other = config.extract(Model), config.extract(Model)
    assert one == other == Model(None, 3, ["new"])
    assert one.tags is not other.tags
    assert load("nullable = 1\ndefault = 2\ntags = []").extract(Model) == Model(1, 2, [])
    # A wrong value is an error, whatever the default is.
    for default in ["nullable = 'x'", "default = 'x'", "tags = ['x', 1]", "tags = 'x'"]:
        with pytest.raises(errors.MismatchError):
            load(default).extract(Model)


@dataclass
class Hooked:
    """Only type checkers know the names in the annotations that are not read."""

    name: str
    hook: "Callable[[], None] | None" = field(init=False, default=None)
    hooks: ClassVar["list[Callable[[], None]]"] = []
    on_error: "InitVar[Callable[[], None] | None]" = None


def test_annotations_that_are_not_read_do_not_matter(load: Load) -> None:
    assert load("name = 'n'").extract(Hooked) == Hooked("n")


@dataclass
class Base:
    @dataclass
    class Size:
        width: int

    size: "Size"


@dataclass
class Derived(Base):
    """The name in the annotation of `size` exists only in the class above."""

    name: str


@dataclass
class Shadow:
    """In here, `Later` is the default of the first field too."""

    Later: "Later | None" = None
    other: "Later | None" = None  # type: ignore[valid-type]


def test_names_in_annotations_mean_what_python_says(load: Load) -> None:
    config = load("name = 'n'\nsize = { width = 1 }\nother = { low = 1, high = 2 }")
    assert config.extract(Derived) == Derived(Base.Size(1), "n")
    assert config.extract(Shadow) == Shadow(None, Later(1, 2))


@pytest.mark.usefixtures("deadline")
def test_each_class_is_inspected_once(load: Load) -> None:
    cls: type[Any] = Server
    for level in range(64):
        cls = make_dataclass(f"Level{level}", [("one", cls | None), ("other", cls | None)])
    assert load("").extract(cls) == cls(None, None)


def test_errors_say_which_part_is_wrong(load: Load) -> None:
    @dataclass
    class Model:
        servers: list[Server]

    config = load("servers = [{ host = 'h', port = 1 }, { host = 'h', prot = 1 }, 5]")
    with pytest.raises(errors.MismatchError, match="missing field `port`") as raised:
        config.extract(Model)
    assert (raised.value.key, raised.value.missing_key) == (("servers", "1"), "port")
    with pytest.raises(errors.MismatchError, match="expected Server, found an integer") as raised:
        config.extract(Server, key="servers.2")
    assert (raised.value.key, raised.value.missing_key) == (("servers", "2"), None)
    with pytest.raises(errors.MismatchError, match="expected dict, found an array"):
        config.extract(dict[str, int], key="servers")
    # The misspelled key is still there to be found.
    assert config.extract(Server, key="servers.0") == Server("h", 1)
    with pytest.raises(errors.UnusedError) as unused:
        config.deny_unused()
    assert str(unused.value.origin).endswith("default.toml:1:59")
    assert unused.value.key == ("servers", "1", "prot")


def test_a_missing_key_is_named_as_it_is_in_the_table(load: Load) -> None:
    @dataclass
    class Client:
        port: int = field(metadata={"grafton_config.key": "http.port"})

    config = load("clients = [{ 'http.port' = 1 }, { http = { port = 1 } }]")
    with pytest.raises(errors.MismatchError, match="missing field `http.port`") as raised:
        config.extract(list[Client], key="clients")
    error = raised.value
    assert (error.key, error.missing_key) == (("clients", "1"), "http.port")
    # Nothing is written for the key itself, so this is where the table starts.
    assert str(error.origin).endswith("default.toml:1:33")
    for other in [pickle.loads(pickle.dumps(error)), copy.copy(error)]:
        assert other.missing_key == "http.port"


def test_a_key_with_a_default_is_not_the_missing_key(load: Load) -> None:
    @dataclass
    class Client:
        port: int = 80

    config = load("clients = [{}, { port = 'x' }]")
    with pytest.raises(errors.MismatchError, match="expected int, found a string") as raised:
        config.extract(list[Client], key="clients")
    assert (raised.value.key, raised.value.missing_key) == (("clients", "1", "port"), None)


def test_an_exception_of_the_constructor_is_not_changed(load: Load) -> None:
    problem = ValueError("the port is too low")

    @dataclass
    class Model:
        port: int

        def __post_init__(self) -> None:
            raise problem

    with pytest.raises(ValueError) as raised:
        load("servers = [{ port = 1 }]").extract(list[Model], key="servers")
    assert raised.value is problem


@dataclass
class Node:
    name: str
    children: list["Node"]


@dataclass
class Tree:
    root: Node


@dataclass
class Ping:
    pong: "Pong | None"


@dataclass
class Pong:
    ping: dict[str, Ping]


@dataclass
class Unresolved:
    name: "Annotated[str, 'Nowhere']"
    child: "list[Nowhere]"  # type: ignore[name-defined]  # noqa: F821


@dataclass
class UnresolvedAttribute:
    child: "pytest.Nowhere"  # type: ignore[name-defined]


@dataclass
class Quoted:
    child: "'Later' | None"


@dataclass
class Inner:
    good: int
    bad: int | str


@dataclass
class Outer:
    inner: dict[str, list[Inner]]


@dataclass
class Twice:
    name: str
    label: str = field(metadata={"grafton_config.key": "name"})


@dataclass
class WrongKey:
    name: str = field(metadata={"grafton_config.key": 1})


@pytest.mark.parametrize(
    ("hint", "message"),
    [
        (Node, "Node.children: Node contains itself"),
        (Tree, "Tree.root.children: Node contains itself"),
        (Ping, "Ping.pong.ping: Ping contains itself"),
        (Unresolved, "Unresolved.child: name 'Nowhere' is not defined"),
        (UnresolvedAttribute, "UnresolvedAttribute.child: module 'pytest' has no attribute"),
        (Quoted, "Quoted.child: unsupported operand type(s) for |: 'str' and 'NoneType'"),
        (Outer, "Outer.inner.bad: int | str is not supported; it has to be str, bool, int, float,"),
        (Twice, "Twice.label: name has the key 'name' too"),
        (WrongKey, "WrongKey.name: the key in its metadata is not a string"),
        (list, "<class 'list'> is not supported"),
        (dict[int, int], "dict[int, int] is not supported"),
        (tuple[int, int], "tuple[int, int] is not supported"),
        (Any, "typing.Any is not supported"),
        (None, "None is not supported"),
        ("Server", "'Server' is not supported"),
        (Server("h", 1), "an object of the class Server is not supported"),
    ],
)
def test_a_wrong_model_is_rejected_before_anything_is_read(
    load: Load, hint: Any, message: str
) -> None:
    config = load("name = 'n'")
    with pytest.raises(TypeError) as raised:
        config.extract(hint)
    assert str(raised.value).startswith(message)
    with pytest.raises(errors.UnusedError):
        config.deny_unused()
