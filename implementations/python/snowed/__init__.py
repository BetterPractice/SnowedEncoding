"""
Snowed binary serialization format — Python implementation.

Quick start::

    import snowed

    data = snowed.dumps({"key": "value", "count": 42})
    obj  = snowed.loads(data)   # {"key": "value", "count": 42}

See README.md for the full API reference.
"""
from __future__ import annotations

import io
from typing import Any, TypeVar

from ._decoder import decode_dataclass, decode_root, decode_value_root
from ._encoder import encode
from ._reader import SnowedReader, SnowedStreamReader
from ._types import (
    Map,
    SnowedDateTime,
    SnowedDecimal,
    SnowedDecodeError,
    SnowedEncodeError,
    SnowedUInt64,
    SnowedUUID,
    SnowedValue,
    Target,
    _coerce_target,
    uint64,
)
from ._writer import SnowedWriter

__all__ = [
    # Main API
    "dumps",
    "loads",
    "loads_value",
    "dump",
    "load",
    "loads_dataclass",
    "header_revision",
    # Encoding target
    "Target",
    # Special types
    "Map",
    "SnowedUInt64",
    "SnowedDecimal",
    "SnowedUUID",
    "SnowedDateTime",
    "SnowedValue",
    # Annotation marker
    "uint64",
    # Exceptions
    "SnowedEncodeError",
    "SnowedDecodeError",
]

T = TypeVar("T")


# ── Encoding ──────────────────────────────────────────────────────────────────

def dumps(
    obj: Any,
    *,
    max_depth: int = 64,
    target: Target | str = Target.V0_4,
    header: bool = True,
) -> bytes:
    """
    Encode *obj* to Snowed wire bytes.

    *target* (spec §7.4) is :class:`Target` ``V0_4`` (``"0.4"``, the default)
    or ``V0_3`` (``"0.3"``); anything else raises :exc:`SnowedEncodeError`.
    For target 0.4 the output starts with a Document Header, ``FE 01``
    (spec §7.3), unless *header* is ``False``. Target 0.3 never writes one.

    Binary-family types below are written as 0x90–0x93 with a varuint
    length for target 0.4, and as 0x10–0x13 with a fixed 8-byte length for
    target 0.3.

    Supported types and their wire encodings:

    - ``None``                → Null (0x00)
    - ``bool``                → Bool (0x02/0x03)
    - ``int``                 → Int64 (0x04)
    - :class:`SnowedUInt64`   → UInt64 (0x05)
    - ``float``               → Float64 (0x08)
    - ``datetime.datetime``   → DateTime (0x09) — must be timezone-aware
    - ``bytes``/``bytearray`` → Binary (0x90)
    - ``str``                 → String (0x91)
    - ``decimal.Decimal``     → Decimal (0x92)
    - ``uuid.UUID``           → UUID (0x93)
    - ``list``/``tuple``      → Array (0x40)
    - ``dict`` with only ``str`` keys (exactly ``str``, not subclasses such
      as ``StrEnum``; includes ``{}``) → Object (0x80)
    - any other ``dict``      → Key-Value Array (0x41), keys encoded as values
    - :class:`Map`            → Key-Value Array (0x41), whatever its keys
    - ``@dataclass`` instance → Object (0x80); fields annotated as a mapping
      (``dict[...]``, ``Mapping[...]``, ``snowed.Map``) → Key-Value Array
    - :class:`SnowedValue`    → dispatched to the appropriate wire type

    :raises SnowedEncodeError: if *obj* cannot be encoded.
    """
    writer = SnowedWriter(_coerce_target(target))
    if header and writer.target is Target.V0_4:
        # The only place a header is written: once, before the root value.
        # Nested values go through encode(), which never writes one.
        writer.write_header()
    encode(obj, writer, max_depth=max_depth)
    return writer.to_bytes()


def dump(
    obj: Any,
    fp: io.IOBase,
    *,
    max_depth: int = 64,
    target: Target | str = Target.V0_4,
    header: bool = True,
) -> None:
    """
    Encode *obj* as one document and write the wire bytes to the file-like
    object *fp*. Options are as for :func:`dumps`.

    Each call writes a complete document, with its own Document Header, so
    several values written in turn to one stream can be read back with
    repeated :func:`load` calls.

    *fp* must support ``write(bytes)``.
    """
    fp.write(  # type: ignore[arg-type]
        dumps(obj, max_depth=max_depth, target=target, header=header)
    )


# ── Decoding ──────────────────────────────────────────────────────────────────

def loads(
    data: bytes | bytearray | memoryview,
    *,
    max_depth: int = 64,
) -> Any:
    """
    Decode Snowed wire bytes to native Python types.

    *data* may start with a Document Header (spec §7.3), whatever revision
    it names; use :func:`header_revision` to read it. Both Binary-family
    forms (0x10–0x13 and 0x90–0x93) are accepted, in any mix.

    Returns:

    - Null     → ``None``
    - Bool     → ``bool``
    - Int64    → ``int``
    - UInt64   → :class:`SnowedUInt64` (preserves wire type for re-encoding)
    - Float64  → ``float``
    - DateTime → ``datetime.datetime`` (UTC, timezone-aware)
    - Binary   → ``bytes``
    - String   → ``str``
    - Decimal  → ``decimal.Decimal``
    - UUID     → ``uuid.UUID``
    - Array    → ``list``
    - Key-Value Array → :class:`Map` (a ``dict`` subclass)
    - Object   → ``dict[str, ...]``

    :raises SnowedDecodeError: if *data* is not valid Snowed, including a
        Key-Value Array with duplicate keys, or with keys that aren't
        hashable in Python (lists, dicts) or collide as Python dict keys
        (e.g. Int64 ``1`` and Bool ``True``) — use :func:`loads_value`.
    :raises SnowedDecodeError: if there are trailing bytes after the root value.
    """
    reader = SnowedReader(bytes(data), max_depth=max_depth)
    _revision, value = decode_root(reader)
    if not reader.is_exhausted():
        raise SnowedDecodeError(
            f"Trailing bytes after root value ({reader.remaining} byte(s) remaining)"
        )
    return value


def loads_value(
    data: bytes | bytearray | memoryview,
    *,
    max_depth: int = 64,
) -> SnowedValue:
    """
    Decode Snowed wire bytes to a type-preserving :class:`SnowedValue` tree.

    Unlike :func:`loads`, this preserves all wire-type distinctions — for
    example, Int64 vs UInt64, String vs Decimal vs UUID.

    :raises SnowedDecodeError: if *data* is not valid Snowed.
    """
    reader = SnowedReader(bytes(data), max_depth=max_depth)
    _revision, value = decode_value_root(reader)
    if not reader.is_exhausted():
        raise SnowedDecodeError(
            f"Trailing bytes after root value ({reader.remaining} byte(s) remaining)"
        )
    return value


def loads_dataclass(
    data: bytes | bytearray | memoryview,
    cls: type[T],
    *,
    max_depth: int = 64,
) -> T:
    """
    Decode Snowed wire bytes directly into an instance of the ``@dataclass`` *cls*.

    The root may be an Object or a Key-Value Array whose keys are all
    Strings (normalized to NFC and matched to field names).

    - Fields present in the wire data are assigned to the dataclass.
    - Fields absent in the wire data use their dataclass default values.
    - Unknown keys in the wire data are ignored.
    - ``Annotated[int, snowed.uint64]`` fields are decoded from UInt64 wire
      values and returned as plain ``int``.

    :raises SnowedDecodeError: if *data* is not valid Snowed or the dataclass
        cannot be constructed from the decoded fields.
    """
    reader = SnowedReader(bytes(data), max_depth=max_depth)
    value = decode_dataclass(reader, cls)
    if not reader.is_exhausted():
        raise SnowedDecodeError(
            f"Trailing bytes after root value ({reader.remaining} byte(s) remaining)"
        )
    return value


def load(fp: io.IOBase, *, max_depth: int = 64) -> Any:
    """
    Read one Snowed document from the binary file-like object *fp* and
    decode it to native Python types, as :func:`loads` does.

    Reads exactly the bytes of the optional Document Header and the root
    value, and nothing after them (spec §7.1), so a stream that carries
    several documents is read with one call per document. Bytes after the
    root value are left in the stream, not reported as an error.

    *fp* must support ``read(n) -> bytes``.

    :raises SnowedDecodeError: if the stream ends inside the value, or the
        bytes are not valid Snowed.
    """
    reader = SnowedStreamReader(fp, max_depth=max_depth)
    _revision, value = decode_root(reader)
    return value


def header_revision(data: bytes | bytearray | memoryview) -> int | None:
    """
    Return the revision named by the Document Header at the start of *data*
    (spec §7.3), or ``None`` if *data* doesn't start with one.

    Only the header is read; the rest of *data* is not validated. Documents
    this implementation writes for target 0.4 have revision ``1``.

    :raises SnowedDecodeError: if the revision isn't a well-formed minimal
        varuint.
    """
    reader = SnowedReader(bytes(data))
    if reader.is_exhausted() or reader.peek_byte() != 0xFE:
        return None
    reader.read_byte()
    return reader.read_varuint()
