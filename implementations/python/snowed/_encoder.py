"""
Snowed encoder: Python values → wire bytes.
"""
from __future__ import annotations

import dataclasses
import datetime
import decimal
import collections.abc
import types
import typing
import uuid
from typing import Annotated, get_args, get_origin, get_type_hints

from ._types import (
    Map,
    SnowedDateTime,
    SnowedDecimal,
    SnowedEncodeError,
    SnowedUInt64,
    SnowedUUID,
    SnowedValue,
    _UInt64Marker,
)
from ._writer import SnowedWriter, _check_depth


def encode(obj: object, writer: SnowedWriter, *, depth: int = 0, max_depth: int = 64) -> None:
    """Encode *obj* into *writer*, raising :exc:`SnowedEncodeError` on failure.

    *depth* is the number of containers (Arrays, Key-Value Arrays, pair
    Objects and Objects) enclosing *obj*.
    Per spec §7.2 the root container is depth 1 and scalars don't count, so
    a container is rejected when ``depth >= max_depth`` (the same rule the
    decoder uses).
    """
    # None
    if obj is None:
        writer.write_null()

    # bool MUST come before int — bool is a subclass of int in Python
    elif isinstance(obj, bool):
        writer.write_bool(obj)

    # Explicit UInt64 wrapper
    elif isinstance(obj, SnowedUInt64):
        writer.write_uint64(obj.value)

    # Plain int → Int64 by default
    elif isinstance(obj, int):
        writer.write_int64(obj)

    elif isinstance(obj, float):
        writer.write_float64(obj)

    # Special Snowed wrappers
    elif isinstance(obj, SnowedDateTime):
        writer.write_datetime(obj.millis)

    elif isinstance(obj, SnowedDecimal):
        writer.write_decimal(obj.value)

    elif isinstance(obj, SnowedUUID):
        writer.write_uuid(obj.bytes_)

    # Type-preserving SnowedValue tree
    elif isinstance(obj, SnowedValue):
        writer.write_value(obj, depth=depth, max_depth=max_depth)

    # Standard library types with natural Snowed mappings
    elif isinstance(obj, datetime.datetime):
        _encode_datetime(obj, writer)

    elif isinstance(obj, decimal.Decimal):
        writer.write_decimal(_canonical_decimal(obj))

    elif isinstance(obj, uuid.UUID):
        # uuid.UUID.bytes is already in RFC 4122 (big-endian) byte order
        writer.write_uuid(obj.bytes)

    elif isinstance(obj, (bytes, bytearray, memoryview)):
        writer.write_binary(bytes(obj))

    elif isinstance(obj, str):
        writer.write_string(obj)

    elif isinstance(obj, (list, tuple)):
        _check_depth(depth, max_depth)
        writer.write_array_begin()
        for item in obj:
            encode(item, writer, depth=depth + 1, max_depth=max_depth)
        writer.write_array_end()

    elif isinstance(obj, dict):
        # A dict is a record (Object) when every key is exactly ``str``,
        # otherwise a map (Key-Value Array). ``Map`` is always a map.
        # See spec/platform-limitations.md "Maps and records".
        if not isinstance(obj, Map) and all(type(k) is str for k in obj):
            _check_depth(depth, max_depth)
            writer.write_object_begin()
            seen: set[str] = set()
            for k, v in obj.items():
                writer.write_key(k, seen)
                encode(v, writer, depth=depth + 1, max_depth=max_depth)
            writer.write_object_end()
        else:
            _encode_map(obj, writer, depth=depth, max_depth=max_depth)

    elif dataclasses.is_dataclass(obj) and not isinstance(obj, type):
        _encode_dataclass(obj, writer, depth=depth, max_depth=max_depth)

    else:
        raise SnowedEncodeError(
            f"Cannot encode value of type {type(obj).__name__!r}"
        )


# ── Helpers ───────────────────────────────────────────────────────────────────

def _encode_map(
    obj: dict, writer: SnowedWriter, *, depth: int, max_depth: int  # type: ignore[type-arg]
) -> None:
    """Write *obj* as a Key-Value Array (spec §5.11.1). Keys are encoded as
    ordinary values: not converted to strings, not normalized, no length
    limit. The Key-Value Array and each pair Object count toward the depth."""
    _check_depth(depth, max_depth)
    writer.write_kvarray_begin()
    for k, v in obj.items():
        _check_depth(depth + 1, max_depth)
        writer.write_pair_key()
        encode(k, writer, depth=depth + 2, max_depth=max_depth)
        writer.write_pair_value()
        encode(v, writer, depth=depth + 2, max_depth=max_depth)
        writer.write_pair_end()
    writer.write_kvarray_end()


def _is_map_hint(hint: object) -> bool:
    """Return True if a field annotation names a mapping type
    (``dict``, ``dict[...]``, ``Mapping[...]``, ``snowed.Map``, ...),
    looking through ``Annotated`` and ``Optional``/unions."""
    if hint is None:
        return False
    origin = get_origin(hint)
    if origin is Annotated:
        return _is_map_hint(get_args(hint)[0])
    if origin is typing.Union or origin is types.UnionType:
        return any(_is_map_hint(a) for a in get_args(hint))
    cls = origin if origin is not None else hint
    return isinstance(cls, type) and issubclass(cls, collections.abc.Mapping)


def _encode_datetime(dt: datetime.datetime, writer: SnowedWriter) -> None:
    if dt.tzinfo is None:
        raise SnowedEncodeError(
            "Cannot encode a naive datetime as Snowed DateTime. "
            "Attach timezone info (e.g. datetime.timezone.utc) or use SnowedDateTime."
        )
    utc = dt.astimezone(datetime.timezone.utc)
    millis = utc.timestamp() * 1000.0
    writer.write_datetime(millis)


def _encode_dataclass(
    obj: object, writer: SnowedWriter, *, depth: int, max_depth: int
) -> None:
    try:
        hints = get_type_hints(type(obj), include_extras=True)
    except Exception:
        hints = {}

    _check_depth(depth, max_depth)
    writer.write_object_begin()
    seen: set[str] = set()
    for f in dataclasses.fields(obj):  # type: ignore[arg-type]
        value = getattr(obj, f.name)
        hint = hints.get(f.name)
        writer.write_key(f.name, seen)
        if _is_uint64_annotated(hint):
            if not isinstance(value, int) or isinstance(value, bool):
                raise SnowedEncodeError(
                    f"Field {f.name!r} is annotated as uint64 but holds {type(value).__name__!r}"
                )
            writer.write_uint64(value)
        elif isinstance(value, dict) and _is_map_hint(hint):
            _encode_map(value, writer, depth=depth + 1, max_depth=max_depth)
        else:
            encode(value, writer, depth=depth + 1, max_depth=max_depth)
    writer.write_object_end()


def _is_uint64_annotated(hint: object) -> bool:
    """Return True if *hint* is ``Annotated[int, snowed.uint64]``."""
    if get_origin(hint) is Annotated:
        return any(isinstance(a, _UInt64Marker) for a in get_args(hint)[1:])
    return False


def _canonical_decimal(value: decimal.Decimal) -> str:
    """
    Convert a ``decimal.Decimal`` to a canonical Snowed Decimal string per §5.9:
    plain notation, no exponent, no trailing zeros, negative zero → "0".
    """
    # is_nan() covers both quiet NaN and signalling NaN (sNaN).
    if value.is_nan() or value.is_infinite():
        raise SnowedEncodeError(
            f"Cannot encode {value} as Snowed Decimal (NaN and Infinity are not supported)"
        )
    if value.is_zero():
        return "0"

    # Strip trailing zeros from the coefficient by hand. Decimal.normalize()
    # would round to the context precision (28 digits by default), silently
    # changing values with more significant digits.
    sign, digits, exp = value.as_tuple()
    digit_str = "".join(str(d) for d in digits).lstrip("0")
    stripped = digit_str.rstrip("0")
    exp += len(digit_str) - len(stripped)
    digit_str = stripped

    if exp >= 0:
        # e.g. digits=(1,2,3), exp=2  → "12300"
        result = digit_str + "0" * exp
    else:
        abs_exp = -exp
        if abs_exp >= len(digit_str):
            # e.g. digits=(1,), exp=-3  → "0.001"
            result = "0." + "0" * (abs_exp - len(digit_str)) + digit_str
        else:
            # e.g. digits=(3,1,4), exp=-2  → "3.14"
            result = digit_str[:-abs_exp] + "." + digit_str[-abs_exp:]

    return ("-" + result) if sign else result
